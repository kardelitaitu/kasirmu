//! Unit tests for the stock-transfer command bodies (Wave-C test relocation:
//! moved out of `apps/desktop-client/src/commands/stock_transfers_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `stock_transfers.rs` with `#[cfg(test)] #[path]`,
//! so `use super::*` resolves the DTOs and scoped operations directly. The
//! desktop file exercised the same behaviour through `AppState` + a Tauri
//! mock app; here the scoped calls go straight to the bridge fns over a
//! `TestBridge` context (the crate's `testing` harness) with sessions
//! seeded through its shared session map and store databases resolved through
//! the harness's per-instance store directory (no tempdir handle). Error
//! assertions are the 1:1 `AppError` -> `BridgeError` rename.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

// ── ReceivedLineInput ───────────────────────────────────────────────

#[test]
fn received_line_input_deserialize() {
    let json = r#"{"line_id":"l1","received_qty":5}"#;
    let args: ReceivedLineInput = serde_json::from_str(json).unwrap();
    assert_eq!(args.line_id, "l1");
    assert_eq!(args.received_qty, 5);
}

#[test]
fn received_line_input_debug() {
    let args = ReceivedLineInput {
        line_id: "l2".into(),
        received_qty: 10,
    };
    let d = format!("{args:?}");
    assert!(d.contains("l2"));
}

// ── TransferWithLines ───────────────────────────────────────────────

#[test]
fn transfer_with_lines_debug() {
    let transfer = StockTransfer {
        id: "t1".into(),
        transfer_number: "TRF-001".into(),
        source_location: Some("WH-A".into()),
        destination_location: Some("WH-B".into()),
        source_terminal_id: None,
        destination_terminal_id: None,
        status: "draft".into(),
        notes: String::new(),
        created_by: "admin".into(),
        received_by: None,
        sent_at: None,
        received_at: None,
        created_at: "2025-01-01T00:00:00.000Z".into(),
        updated_at: "2025-01-01T00:00:00.000Z".into(),
    };
    let twl = TransferWithLines {
        transfer,
        lines: vec![],
    };
    let d = format!("{twl:?}");
    assert!(d.contains("TRF-001"));
}

#[test]
fn transfer_with_lines_serialize() {
    let transfer = StockTransfer {
        id: "t2".into(),
        transfer_number: "TRF-002".into(),
        source_location: None,
        destination_location: None,
        source_terminal_id: None,
        destination_terminal_id: None,
        status: "in_transit".into(),
        notes: "Rush".into(),
        created_by: "user1".into(),
        received_by: None,
        sent_at: None,
        received_at: None,
        created_at: "2025-02-01T00:00:00.000Z".into(),
        updated_at: "2025-02-01T00:00:00.000Z".into(),
    };
    let twl = TransferWithLines {
        transfer,
        lines: vec![],
    };
    let json = serde_json::to_value(&twl).unwrap();
    assert_eq!(json["transfer"]["transfer_number"], "TRF-002");
    assert_eq!(json["transfer"]["status"], "in_transit");
}

fn seed_identity(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    // Custom fixture roles (role-lite) may not be presets — create them
    // first so the user insert's FK holds.
    conn.execute_batch(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                            created_at, updated_at)
         VALUES (?1, ?2, 'hash', ?2, ?3, 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, user_id, role_id],
    )
    .unwrap();
}

fn scoped_test_bridge() -> TestBridge {
    let global = crate::testing::temp_conn();
    seed_identity(&global, "transfer-owner", "role-owner");
    let bridge = TestBridge::new().with_conn(global);
    bridge.sessions().write().unwrap().insert(
        "transfer-token".into(),
        SessionContext::new(
            "transfer-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

#[tokio::test]
async fn scoped_create_derives_created_by_from_session() {
    let bridge = scoped_test_bridge();
    let transfer = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        None,
        None,
        None,
        None,
        "session actor test",
        &[],
    )
    .await
    .unwrap();

    assert_eq!(transfer.created_by, "transfer-owner");

    // Authentication is global; the store ledger must not manufacture a
    // local users row merely to satisfy the historical FK.
    let (_, conn) = bridge.ctx().resolve_scope("transfer-token").unwrap();
    let db = conn.lock().unwrap();
    let local_users: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id = 'transfer-owner'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        local_users, 0,
        "transfer writes must not clone global auth users"
    );
}

#[tokio::test]
async fn scoped_transfer_reads_are_isolated_between_store_sessions() {
    let global = crate::testing::temp_conn();
    seed_identity(&global, "transfer-owner", "role-owner");
    let bridge = TestBridge::new().with_conn(global);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "transfer-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    create_stock_transfer_scoped(
        &bridge.ctx(),
        "store-a-token",
        None,
        None,
        None,
        None,
        "store A only",
        &[],
    )
    .await
    .unwrap();

    let store_a = list_stock_transfers_scoped(&bridge.ctx(), "store-a-token")
        .await
        .unwrap();
    let store_b = list_stock_transfers_scoped(&bridge.ctx(), "store-b-token")
        .await
        .unwrap();
    assert_eq!(store_a.len(), 1);
    assert!(store_b.is_empty());
}

#[tokio::test]
async fn scoped_transfer_denies_user_without_transfer_permission() {
    let global = crate::testing::temp_conn();
    // Narrow custom role without inventory:transfer — the new role-staff
    // preset grants it (0048 retirement sweep).
    seed_identity(&global, "transfer-cashier", "role-lite");
    let bridge = TestBridge::new().with_conn(global);
    bridge.sessions().write().unwrap().insert(
        "cashier-transfer-token".into(),
        SessionContext::new(
            "transfer-cashier".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-cashier".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = list_stock_transfers_scoped(&bridge.ctx(), "cashier-transfer-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── Additional CRUD tests ────────────────────────────────────────

#[tokio::test]
async fn scoped_list_stock_transfers_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = TestBridge::new().with_conn(conn);

    let result = list_stock_transfers_scoped(&bridge.ctx(), "bad-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_stock_transfer_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = TestBridge::new().with_conn(conn);

    let result = get_stock_transfer_scoped(&bridge.ctx(), "bad-token", "any-id").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_list_stock_transfers_empty() {
    let bridge = scoped_test_bridge();
    let result = list_stock_transfers_scoped(&bridge.ctx(), "transfer-token")
        .await
        .unwrap();
    assert!(result.is_empty());
}

#[tokio::test]
async fn scoped_list_in_transit_transfers_empty() {
    let bridge = scoped_test_bridge();
    let result = list_in_transit_transfers_scoped(&bridge.ctx(), "transfer-token")
        .await
        .unwrap();
    assert!(result.is_empty());
}

#[tokio::test]
async fn scoped_get_stock_transfer_not_found() {
    let bridge = scoped_test_bridge();
    let result = get_stock_transfer_scoped(&bridge.ctx(), "transfer-token", "nonexistent")
        .await
        .unwrap();
    assert!(result.is_none());
}

// ── create_stock_transfer_scoped: store-local location + terminal ────

/// Seed one ACTIVE location and one ACTIVE terminal in the store DB the token
/// resolves to, so a test can name a real one and a fake one without guessing.
fn seed_active_location_and_terminal(bridge: &TestBridge, loc: &str, term: &str) {
    let (_, conn) = bridge.ctx().resolve_scope("transfer-token").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO inventory_locations (id, name, type, is_active) VALUES (?1, ?2, 'store', 1)",
        rusqlite::params![loc, format!("Main {loc}")],
    )
    .unwrap();
    db.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES (?1, 'Till 1', ?2, 1)",
        rusqlite::params![term, format!("dev-{term}")],
    )
    .unwrap();
}

/// WHY THESE EXIST. `validate_location` and `validate_terminal`
/// (`stock_transfers.rs:87` and `:112`) each guard TWO call sites, checking that a
/// client-supplied location/terminal is ACTIVE IN THIS STORE. Neither had a test:
/// MEASURED at the commit that wrote this note, against the population THEN: replacing
/// both bodies with `Ok(())` left all 12 tests in this file GREEN.
/// A transfer could then name a location or terminal belonging to another store, or an
/// inactive one, and the record would carry a reference the store's own inventory
/// ledger cannot resolve.
#[tokio::test]
async fn scoped_create_rejects_a_foreign_or_inactive_source_location() {
    let bridge = scoped_test_bridge();
    seed_active_location_and_terminal(&bridge, "loc-main", "term-1");

    // 1. A location id that was never seeded in THIS store.
    let err = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        Some("loc-other-store"),
        Some("loc-main"),
        None,
        None,
        "cross-store",
        &[],
    )
    .await
    .expect_err("a foreign source location must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg)
            if msg.contains("source") && msg.contains("loc-other-store")),
        "the refusal must name the FIELD and the id, so an operator can see which side of the transfer was wrong; got: {err:?}"
    );

    // 2. The SAME id, made inactive: the check is `is_active = 1`, not mere presence.
    {
        let (_, conn) = bridge.ctx().resolve_scope("transfer-token").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE inventory_locations SET is_active = 0 WHERE id = 'loc-main'",
            [],
        )
        .unwrap();
    }
    let err = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        Some("loc-main"),
        None,
        None,
        None,
        "inactive",
        &[],
    )
    .await
    .expect_err("an INACTIVE source location must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("source")),
        "an inactive location is not an absent one, but both must refuse; got: {err:?}"
    );
}

/// A well-formed request still succeeds once a real location and terminal exist.
///
/// The positive case is what proves the check is a LOOKUP rather than a blanket
/// refusal: every assertion above would pass under a validator that refused
/// everything.
#[tokio::test]
async fn scoped_create_accepts_an_active_location_and_terminal() {
    let bridge = scoped_test_bridge();
    seed_active_location_and_terminal(&bridge, "loc-main", "term-1");
    // TWO locations: 490b6bc56 refuses a transfer whose two ends are one location,
    // so the positive case must move stock somewhere else to prove the lookup.
    seed_active_location_and_terminal(&bridge, "loc-other", "term-2");

    let transfer = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        Some("loc-main"),
        Some("loc-other"),
        Some("term-1"),
        None,
        "valid",
        &[],
    )
    .await
    .expect("an active location and terminal must be accepted");

    assert_eq!(transfer.source_location.as_deref(), Some("loc-main"));
    assert_eq!(transfer.source_terminal_id.as_deref(), Some("term-1"));
}

/// A foreign or inactive TERMINAL is refused, on both sides.
#[tokio::test]
async fn scoped_create_rejects_a_foreign_or_inactive_terminal() {
    let bridge = scoped_test_bridge();
    seed_active_location_and_terminal(&bridge, "loc-main", "term-1");

    let err = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        None,
        None,
        None,
        Some("term-other-store"),
        "foreign terminal",
        &[],
    )
    .await
    .expect_err("a foreign destination terminal must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg)
            if msg.contains("destination") && msg.contains("term-other-store")),
        "the refusal must name the destination side and the id; got: {err:?}"
    );

    {
        let (_, conn) = bridge.ctx().resolve_scope("transfer-token").unwrap();
        let db = conn.lock().unwrap();
        db.execute("UPDATE terminals SET is_active = 0 WHERE id = 'term-1'", [])
            .unwrap();
    }
    let err = create_stock_transfer_scoped(
        &bridge.ctx(),
        "transfer-token",
        None,
        None,
        Some("term-1"),
        None,
        "inactive terminal",
        &[],
    )
    .await
    .expect_err("an INACTIVE source terminal must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("source")),
        "got: {err:?}"
    );
}

// ── stk15: transfer lifecycle, refusals and fault classification ─────

/// Seed the store-pin DB the `token_granting` session resolves to: two
/// active locations, one product, and 20 units at the source location.
/// Stock is seeded in the canonical per-location table because that is
/// what `send_transfer` deducts from; a legacy-aggregate-only seed would
/// bridge to the canonical default location, not to `loc-stk15-a`.
fn stk15_seed_store(tb: &TestBridge) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO inventory_locations (id, name, type, is_active) VALUES
            ('loc-stk15-a', 'Stk15 Source', 'store', 1),
            ('loc-stk15-b', 'Stk15 Destination', 'store', 1);
         INSERT INTO products (id, sku, name, price_minor, currency)
            VALUES ('p-stk15', 'SKU-STK15', 'Stk15 Widget', 1500, 'IDR');
         INSERT INTO inventory (product_id, qty, updated_at)
            VALUES ('p-stk15', 20, '2026-07-31T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
            VALUES ('p-stk15', 'loc-stk15-a', 20, '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    for (table, id) in [
        ("inventory_locations", "loc-stk15-a"),
        ("inventory_locations", "loc-stk15-b"),
        ("products", "p-stk15"),
    ] {
        let n: i64 = db
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE id = ?1"),
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "stk15 seed row {table}/{id} must exist");
    }
}

fn stk15_line(sku: &str, qty: i64) -> StockTransferLine {
    StockTransferLine {
        id: String::new(),
        transfer_id: String::new(),
        sku: sku.into(),
        product_name: "Stk15 Widget".into(),
        qty,
        received_qty: 0,
    }
}

/// Per-location quantity of the seeded product (0 when no row exists yet,
/// which is the destination's state before any receive credits it).
fn stk15_stock_at(tb: &TestBridge, location_id: &str) -> i64 {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT COALESCE((SELECT qty FROM stock_summary
                          WHERE item_id = 'p-stk15' AND location_id = ?1), 0)",
        [location_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn stk15_assert_core_kind<T: std::fmt::Debug>(
    result: Result<T, BridgeError>,
    kind: kasirmu_core::CoreErrorKind,
    what: &str,
) {
    assert!(
        matches!(&result, Err(BridgeError::Core { sub_kind, .. }) if std::mem::discriminant(sub_kind) == std::mem::discriminant(&kind)),
        "{what} must refuse as Core/{kind:?}, got: {result:?}"
    );
}

#[tokio::test]
async fn stk15_full_lifecycle_partial_then_full_receive() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();

    let transfer = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-stk15-b"),
        None,
        None,
        "stk15 lifecycle",
        &[stk15_line("SKU-STK15", 6)],
    )
    .await
    .unwrap();
    assert_eq!(transfer.status, "draft");
    // Draft creation moves no stock on either side.
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 20);
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 0);

    // The single-transfer read carries its lines; the lines door agrees.
    let fetched = get_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap()
        .expect("created transfer must be readable");
    assert_eq!(fetched.transfer.id, transfer.id);
    assert_eq!(fetched.lines.len(), 1);
    assert_eq!(fetched.lines[0].qty, 6);
    let line_id = fetched.lines[0].id.clone();
    assert_eq!(
        get_stock_transfer_lines_scoped(&ctx, &token, &transfer.id)
            .await
            .unwrap()
            .len(),
        1
    );

    // A draft line can be added and removed again before sending.
    let extra =
        add_stock_transfer_line_scoped(&ctx, &token, &transfer.id, "SKU-STK15", "Stk15 Widget", 4)
            .await
            .unwrap();
    assert_eq!(extra.qty, 4);
    assert_eq!(extra.received_qty, 0);
    remove_stock_transfer_line_scoped(&ctx, &token, &extra.id)
        .await
        .unwrap();
    assert_eq!(
        get_stock_transfer_lines_scoped(&ctx, &token, &transfer.id)
            .await
            .unwrap()
            .len(),
        1,
        "the removed draft line must be gone, the original kept"
    );

    // Send deducts the source exactly once; a second send refuses and
    // deducts nothing more.
    let sent = send_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap();
    assert_eq!(sent.status, "in_transit");
    assert!(sent.sent_at.is_some());
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 14);
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, &transfer.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "double send",
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 14);

    // Lines are frozen once in transit, on both the add and remove side.
    stk15_assert_core_kind(
        add_stock_transfer_line_scoped(&ctx, &token, &transfer.id, "SKU-STK15", "W", 1).await,
        kasirmu_core::CoreErrorKind::Validation,
        "add line to in-transit transfer",
    );
    stk15_assert_core_kind(
        remove_stock_transfer_line_scoped(&ctx, &token, &line_id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "remove line from in-transit transfer",
    );

    // The transit audit lists it with lines while it is in transit.
    let transit = list_in_transit_transfers_scoped(&ctx, &token)
        .await
        .unwrap();
    assert_eq!(transit.len(), 1);
    assert_eq!(transit[0].transfer.id, transfer.id);
    assert_eq!(transit[0].lines.len(), 1);

    // Partial receive credits only the newly received quantity and
    // attributes the receiver from the session, never the payload.
    let partial = receive_stock_transfer_scoped(
        &ctx,
        &token,
        &transfer.id,
        &[ReceivedLineInput {
            line_id: line_id.clone(),
            received_qty: 2,
        }],
    )
    .await
    .unwrap();
    assert_eq!(partial.status, "received_partial");
    assert!(
        partial
            .received_by
            .as_deref()
            .is_some_and(|u| u.starts_with("user-pin-")),
        "receiver must be the session user, got: {:?}",
        partial.received_by
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 2);

    // Decreasing, over-receiving and negative receives all refuse and
    // credit nothing.
    for bad_qty in [1, 7, -1] {
        stk15_assert_core_kind(
            receive_stock_transfer_scoped(
                &ctx,
                &token,
                &transfer.id,
                &[ReceivedLineInput {
                    line_id: line_id.clone(),
                    received_qty: bad_qty,
                }],
            )
            .await,
            kasirmu_core::CoreErrorKind::Validation,
            "impossible received_qty",
        );
        assert_eq!(
            stk15_stock_at(&tb, "loc-stk15-b"),
            2,
            "refused receive of {bad_qty} must not credit stock"
        );
    }

    // Completing the receive credits only the remaining delta (4), so
    // the destination ends with the full ordered 6, not 2 + 6.
    let received = receive_stock_transfer_scoped(
        &ctx,
        &token,
        &transfer.id,
        &[ReceivedLineInput {
            line_id: line_id.clone(),
            received_qty: 6,
        }],
    )
    .await
    .unwrap();
    assert_eq!(received.status, "received");
    assert!(received.received_at.is_some());
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 14);
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 6);

    // Terminal state: no further receive, no cancel, off the transit list.
    stk15_assert_core_kind(
        receive_stock_transfer_scoped(
            &ctx,
            &token,
            &transfer.id,
            &[ReceivedLineInput {
                line_id,
                received_qty: 6,
            }],
        )
        .await,
        kasirmu_core::CoreErrorKind::Validation,
        "receive after received",
    );
    stk15_assert_core_kind(
        cancel_stock_transfer_scoped(&ctx, &token, &transfer.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "cancel after received",
    );
    assert!(
        list_in_transit_transfers_scoped(&ctx, &token)
            .await
            .unwrap()
            .is_empty(),
        "a received transfer must leave the transit audit"
    );
}

#[tokio::test]
async fn stk15_create_refusals_write_nothing() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();

    // Same location on both ends: the bridge location lookup passes
    // (it is active), the core same-location guard refuses by name.
    stk15_assert_core_kind(
        create_stock_transfer_scoped(
            &ctx,
            &token,
            Some("loc-stk15-a"),
            Some("loc-stk15-a"),
            None,
            None,
            "nowhere",
            &[stk15_line("SKU-STK15", 1)],
        )
        .await,
        kasirmu_core::CoreErrorKind::Validation,
        "same-location transfer",
    );

    // Non-positive line quantities refuse at create, before any insert.
    for bad_qty in [0, -3, i64::MIN] {
        stk15_assert_core_kind(
            create_stock_transfer_scoped(
                &ctx,
                &token,
                Some("loc-stk15-a"),
                Some("loc-stk15-b"),
                None,
                None,
                "bad qty",
                &[stk15_line("SKU-STK15", bad_qty)],
            )
            .await,
            kasirmu_core::CoreErrorKind::Validation,
            "non-positive create line qty",
        );
    }

    // A foreign destination location names the destination side.
    let err = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-other-store"),
        None,
        None,
        "cross-store",
        &[],
    )
    .await
    .expect_err("foreign destination must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(msg)
            if msg.contains("destination") && msg.contains("loc-other-store")),
        "got: {err:?}"
    );

    assert!(
        list_stock_transfers_scoped(&ctx, &token)
            .await
            .unwrap()
            .is_empty(),
        "every refused create above must have written nothing"
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 20);
}

#[tokio::test]
async fn stk15_send_and_ghost_refusals_leave_state_untouched() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();
    let draft = |notes: &str, lines: Vec<StockTransferLine>| {
        let ctx = tb.ctx();
        let token = token.clone();
        let notes = notes.to_owned();
        async move {
            create_stock_transfer_scoped(
                &ctx,
                &token,
                Some("loc-stk15-a"),
                Some("loc-stk15-b"),
                None,
                None,
                &notes,
                &lines,
            )
            .await
            .unwrap()
        }
    };

    // Empty transfer cannot enter transit (it could otherwise be
    // "received" complete without anything moving).
    let empty = draft("empty", vec![]).await;
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, &empty.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "send empty transfer",
    );

    // Insufficient source stock: refused, still draft, stock intact.
    let greedy = draft("greedy", vec![stk15_line("SKU-STK15", 21)]).await;
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, &greedy.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "send beyond available stock",
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 20);

    // Exactly the available quantity is the boundary that must pass —
    // proven on a separate transfer that is then cancelled in transit
    // by the sibling test; here the greedy draft is cancelled as draft.
    let cancelled = cancel_stock_transfer_scoped(&ctx, &token, &greedy.id)
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    stk15_assert_core_kind(
        cancel_stock_transfer_scoped(&ctx, &token, &greedy.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "double cancel",
    );
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, &greedy.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "send cancelled transfer",
    );
    stk15_assert_core_kind(
        receive_stock_transfer_scoped(&ctx, &token, &empty.id, &[]).await,
        kasirmu_core::CoreErrorKind::Validation,
        "receive a draft",
    );

    // Unknown SKU line: the send names the missing product, deducts 0.
    let ghost_sku = draft("ghost sku", vec![stk15_line("SKU-GHOST", 1)]).await;
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, &ghost_sku.id).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "send unknown sku",
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 20);

    // Ghost ids across the lifecycle doors.
    stk15_assert_core_kind(
        send_stock_transfer_scoped(&ctx, &token, "trf-ghost").await,
        kasirmu_core::CoreErrorKind::NotFound,
        "send ghost",
    );
    stk15_assert_core_kind(
        cancel_stock_transfer_scoped(&ctx, &token, "trf-ghost").await,
        kasirmu_core::CoreErrorKind::NotFound,
        "cancel ghost",
    );
    stk15_assert_core_kind(
        receive_stock_transfer_scoped(&ctx, &token, "trf-ghost", &[]).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "receive ghost",
    );
    stk15_assert_core_kind(
        add_stock_transfer_line_scoped(&ctx, &token, "trf-ghost", "SKU-STK15", "W", 1).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "add line to ghost",
    );
    stk15_assert_core_kind(
        remove_stock_transfer_line_scoped(&ctx, &token, "line-ghost").await,
        kasirmu_core::CoreErrorKind::NotFound,
        "remove ghost line",
    );
    assert!(
        get_stock_transfer_lines_scoped(&ctx, &token, "trf-ghost")
            .await
            .unwrap()
            .is_empty(),
        "lines of a ghost transfer read empty, not an error"
    );

    // Non-positive add-line quantities refuse and store nothing.
    for bad_qty in [0, -2] {
        stk15_assert_core_kind(
            add_stock_transfer_line_scoped(&ctx, &token, &empty.id, "SKU-STK15", "W", bad_qty)
                .await,
            kasirmu_core::CoreErrorKind::Validation,
            "add non-positive line",
        );
    }
    assert!(
        get_stock_transfer_lines_scoped(&ctx, &token, &empty.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn stk15_cancel_in_transit_restores_source_stock() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();

    let transfer = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-stk15-b"),
        None,
        None,
        "cancel me",
        &[stk15_line("SKU-STK15", 20)],
    )
    .await
    .unwrap();
    // Boundary: sending exactly the available stock succeeds.
    send_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap();
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 0);

    let cancelled = cancel_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(
        stk15_stock_at(&tb, "loc-stk15-a"),
        20,
        "cancelling in transit must credit the source back in full"
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 0);
    stk15_assert_core_kind(
        receive_stock_transfer_scoped(&ctx, &token, &transfer.id, &[]).await,
        kasirmu_core::CoreErrorKind::Validation,
        "receive cancelled transfer",
    );
}

#[tokio::test]
async fn stk15_view_only_and_bad_session_refuse_every_door_without_writes() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let ctx = tb.ctx();
    let transfer = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-stk15-b"),
        None,
        None,
        "guarded",
        &[stk15_line("SKU-STK15", 3)],
    )
    .await
    .unwrap();
    let line_id = get_stock_transfer_lines_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap()[0]
        .id
        .clone();

    // inventory:view is not inventory:transfer — every door, reads
    // included, denies; an unknown token is InvalidSession everywhere.
    for (door_token, is_denied) in [(&view, true), (&"stk15-bad-token".to_owned(), false)] {
        let results: Vec<Result<(), BridgeError>> = vec![
            create_stock_transfer_scoped(&ctx, door_token, None, None, None, None, "x", &[])
                .await
                .map(|_| ()),
            get_stock_transfer_scoped(&ctx, door_token, &transfer.id)
                .await
                .map(|_| ()),
            list_stock_transfers_scoped(&ctx, door_token)
                .await
                .map(|_| ()),
            list_in_transit_transfers_scoped(&ctx, door_token)
                .await
                .map(|_| ()),
            get_stock_transfer_lines_scoped(&ctx, door_token, &transfer.id)
                .await
                .map(|_| ()),
            add_stock_transfer_line_scoped(&ctx, door_token, &transfer.id, "SKU-STK15", "W", 1)
                .await
                .map(|_| ()),
            remove_stock_transfer_line_scoped(&ctx, door_token, &line_id).await,
            send_stock_transfer_scoped(&ctx, door_token, &transfer.id)
                .await
                .map(|_| ()),
            receive_stock_transfer_scoped(&ctx, door_token, &transfer.id, &[])
                .await
                .map(|_| ()),
            cancel_stock_transfer_scoped(&ctx, door_token, &transfer.id)
                .await
                .map(|_| ()),
        ];
        for result in results {
            if is_denied {
                assert!(
                    matches!(result, Err(BridgeError::PermissionDenied(_))),
                    "view-only token must deny every transfer door: {result:?}"
                );
            } else {
                assert!(
                    matches!(result, Err(BridgeError::InvalidSession)),
                    "unknown token must be InvalidSession at every door: {result:?}"
                );
            }
        }
    }

    // Nothing above wrote: still one draft, one line, full stock.
    let after = get_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.transfer.status, "draft");
    assert_eq!(after.lines.len(), 1);
    assert_eq!(
        list_stock_transfers_scoped(&ctx, &token)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 20);
}

#[tokio::test]
async fn stk15_poisoned_store_lock_is_internal_for_every_door() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();
    let transfer = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-stk15-b"),
        None,
        None,
        "poison",
        &[stk15_line("SKU-STK15", 1)],
    )
    .await
    .unwrap();

    // Poison the store connection lock: a fault, not a denial and not a
    // panic — every door must classify it Internal with the lock text.
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let results: Vec<Result<(), BridgeError>> = vec![
        create_stock_transfer_scoped(&ctx, &token, None, None, None, None, "x", &[])
            .await
            .map(|_| ()),
        get_stock_transfer_scoped(&ctx, &token, &transfer.id)
            .await
            .map(|_| ()),
        list_stock_transfers_scoped(&ctx, &token).await.map(|_| ()),
        list_in_transit_transfers_scoped(&ctx, &token)
            .await
            .map(|_| ()),
        get_stock_transfer_lines_scoped(&ctx, &token, &transfer.id)
            .await
            .map(|_| ()),
        add_stock_transfer_line_scoped(&ctx, &token, &transfer.id, "SKU-STK15", "W", 1)
            .await
            .map(|_| ()),
        remove_stock_transfer_line_scoped(&ctx, &token, "line-1").await,
        send_stock_transfer_scoped(&ctx, &token, &transfer.id)
            .await
            .map(|_| ()),
        receive_stock_transfer_scoped(&ctx, &token, &transfer.id, &[])
            .await
            .map(|_| ()),
        cancel_stock_transfer_scoped(&ctx, &token, &transfer.id)
            .await
            .map(|_| ()),
    ];
    for result in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
            "poisoned store lock must refuse as Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn stk15_pending_status_and_duplicate_receive_lines() {
    let tb = TestBridge::new();
    stk15_seed_store(&tb);
    let token = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_TRANSFER)
        .await;
    let ctx = tb.ctx();
    // Two lines of the same SKU: send must deduct their sum.
    let transfer = create_stock_transfer_scoped(
        &ctx,
        &token,
        Some("loc-stk15-a"),
        Some("loc-stk15-b"),
        None,
        None,
        "pending",
        &[stk15_line("SKU-STK15", 3), stk15_line("SKU-STK15", 4)],
    )
    .await
    .unwrap();
    let lines = get_stock_transfer_lines_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 2);

    // `pending` is a sendable state but not a draft: lines stay frozen.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE stock_transfers SET status = 'pending' WHERE id = ?1",
            [&transfer.id],
        )
        .unwrap();
    }
    stk15_assert_core_kind(
        add_stock_transfer_line_scoped(&ctx, &token, &transfer.id, "SKU-STK15", "W", 1).await,
        kasirmu_core::CoreErrorKind::Validation,
        "add line to pending transfer",
    );
    let sent = send_stock_transfer_scoped(&ctx, &token, &transfer.id)
        .await
        .unwrap();
    assert_eq!(sent.status, "in_transit");
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-a"), 13);

    // An unknown received line id refuses and changes nothing. Shipped
    // classification is Core/Db (the raw no-rows error), pinned as-is;
    // a named NotFound would be the friendlier contract.
    stk15_assert_core_kind(
        receive_stock_transfer_scoped(
            &ctx,
            &token,
            &transfer.id,
            &[ReceivedLineInput {
                line_id: "line-ghost".into(),
                received_qty: 1,
            }],
        )
        .await,
        kasirmu_core::CoreErrorKind::Db,
        "receive unknown line",
    );
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 0);
    assert_eq!(
        get_stock_transfer_scoped(&ctx, &token, &transfer.id)
            .await
            .unwrap()
            .unwrap()
            .transfer
            .status,
        "in_transit"
    );

    // The same line listed twice in one receive credits once: the
    // second entry sees the first entry's received_qty and adds 0.
    let partial = receive_stock_transfer_scoped(
        &ctx,
        &token,
        &transfer.id,
        &[
            ReceivedLineInput {
                line_id: lines[0].id.clone(),
                received_qty: 3,
            },
            ReceivedLineInput {
                line_id: lines[0].id.clone(),
                received_qty: 3,
            },
        ],
    )
    .await
    .unwrap();
    assert_eq!(partial.status, "received_partial");
    assert_eq!(stk15_stock_at(&tb, "loc-stk15-b"), 3);
}

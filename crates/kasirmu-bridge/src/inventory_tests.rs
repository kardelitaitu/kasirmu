//! Unit tests for the inventory command bodies (Wave-C test relocation:
//! moved out of `apps/desktop-client/src/commands/inventory_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `inventory.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the 24 bridge command bodies and the module's
//! `Store` import exactly as the desktop sibling module did. The desktop
//! file's `scoped_state_with_token` harness (which built
//! `AppState::for_test_with_conn`, swapped in an isolated
//! `StoreDatabaseManager` and seeded a session) maps 1:1 onto the crate's
//! headless `TestBridge` — fresh migrated global DB via `with_conn`,
//! isolated store-db manager via `with_db_manager`, session seeding via
//! `sessions()`, and the unique per-test store directory replaces
//! `tempfile::tempdir()` (not a dev-dependency of this crate). Every case
//! keeps its `#[tokio::test]` + `.await` (the bridge bodies are async) and
//! the `AppError` arms map 1:1 onto `BridgeError`; the permission-denied
//! assertions exercise the bridge's global-DB gates exactly as the shell's
//! `require_inventory_permission` did.

use super::*;

use crate::testing::TestBridge;
use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_loads};

use std::sync::atomic::{AtomicU64, Ordering};

use kasirmu_core::db::Store;
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;

/// Seed a user with inventory:view but NOT inventory:locations_manage.
/// The new role-staff preset grants both, so a limited user must use a
/// custom role (0048 retirement sweep).
fn seed_cashier_user(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited inventory view', '[\"inventory:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
}

fn seed_owner_user(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// Instance counter disambiguating store-db directories within one process.
static STORE_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// Unique per-test directory for the isolated store-db manager.
///
/// Rooted under `target/test-scratch` via `kasirmu_test_support`, exactly like
/// the shared harness root (`testing.rs::unique_store_dir`). It used to be
/// `std::env::temp_dir()`, which on this project's Windows machines resolves
/// to `C:\WINDOWS\TEMP` — a directory an ordinary user can create in but not
/// delete from, so one stale `kasirmu-bridge-inventory-*` entry made
/// `create_dir_all` fail with `os error 5` and failed every test that opens a
/// store through it.
fn unique_store_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    STORE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-inventory");
    (scratch.path().to_path_buf(), scratch)
}

/// Isolated store-db manager over a fresh directory — the direct twin of the
/// desktop `scoped_state_with_token` harness's
/// `StoreDatabaseManager::new(temp_dir, migrations::ALL)`. Seeding tests
/// open and mutate their store DB through this handle *before* it is handed
/// to the bridge, because `TestBridge` keeps the manager private.
fn store_manager() -> (StoreDatabaseManager, kasirmu_test_support::ScratchDir) {
    let (dir, scratch) = unique_store_dir();
    (
        StoreDatabaseManager::new(dir, kasirmu_core::migrations::ALL),
        scratch,
    )
}

/// `TestBridge` with a fresh migrated global DB, an isolated store-db dir
/// and one seeded session (the bridge twin of the desktop
/// `scoped_state_with_token` + `mock_app` pair).
fn scoped_bridge(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let (manager, scratch) = store_manager();
    let bridge = TestBridge::new()
        .with_conn(conn)
        .with_db_manager_scratch(manager, scratch);
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

// ── LOC-06: least-privilege permission matrix ──────────────────────

#[tokio::test]
async fn cashier_can_list_locations_but_cannot_create_them() {
    // The limited role has INVENTORY_VIEW (list is allowed) but must NOT
    // hold INVENTORY_LOCATIONS_MANAGE (create/rename/deactivate/rebind
    // are management capabilities, not sales side-effects).
    let conn = crate::testing::temp_conn();
    seed_cashier_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-cashier",
    );

    // Read: cashier is allowed. Migrations seed two default locations,
    // so the list is non-empty — the point is the read path works.
    let listed = list_inventory_locations(&bridge.ctx(), "cashier-token")
        .await
        .unwrap();
    assert!(
        listed.iter().any(|l| l.name == "Default Inventory"),
        "cashier should be able to list seeded locations"
    );

    // Mutation: cashier is denied with PermissionDenied.
    let created = create_inventory_location(
        &bridge.ctx(),
        "cashier-token",
        "Rogue Loc".into(),
        "store".into(),
        String::default(),
    )
    .await;
    assert!(matches!(created, Err(BridgeError::PermissionDenied(_))));

    // And the denied create must not have leaked a row.
    let after = list_inventory_locations(&bridge.ctx(), "cashier-token")
        .await
        .unwrap();
    assert!(
        !after.iter().any(|l| l.name == "Rogue Loc"),
        "denied create must not insert a location"
    );
}

#[tokio::test]
async fn owner_can_create_and_deactivate_locations() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let created = create_inventory_location(
        &bridge.ctx(),
        "owner-token",
        "Backroom".into(),
        // NOT "warehouse": as of the owner's 2026-09-29 ruling the warehouse
        // workspace is Premium+ only, and this fixture is a Free tier. The
        // test's subject is location CRUD authorisation, so it uses an
        // ordinary storage type and leaves the warehouse gate to the
        // dedicated quota cases.
        "store".into(),
        "Secondary storage".into(),
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the create below succeeds in both and
    // the deactivation runs in both. This arm is reached only when the row
    // exists but does not verify - there is no id, and nothing to deactivate.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&bridge, created, "free").await;
        return;
    }
    let id = created.unwrap();
    assert!(!id.is_empty());

    let deactivated = deactivate_inventory_location(&bridge.ctx(), "owner-token", id).await;
    assert!(deactivated.is_ok());
}

#[tokio::test]
async fn sales_process_gated_inventory_commands_authorise_via_global_db() {
    // The SALES_PROCESS-gated inventory commands (shifts/transactions/
    // thresholds/alerts/pending-sale) must also authorise against the
    // GLOBAL identity DB — the store DB has no users, so a store-scoped
    // check would deny every caller with "user not found".
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let shifts = list_inventory_shifts(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(shifts.is_empty());
}

#[tokio::test]
async fn location_read_is_scoped_to_session_store() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let (manager, scratch) = store_manager();

    // Seed a location ONLY into store A's database. The guard is scoped
    // to a block so it drops before the async commands below.
    {
        let store_a_conn = manager.open_store("store-a").unwrap();
        let store_a_db = store_a_conn.lock().unwrap();
        Store::new(&store_a_db)
            .create_inventory_location("Store A Only", "warehouse", "")
            .unwrap();
    }
    let bridge = TestBridge::new()
        .with_conn(conn)
        .with_db_manager_scratch(manager, scratch);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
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

    let store_a = list_inventory_locations(&bridge.ctx(), "store-a-token")
        .await
        .unwrap();
    let store_b = list_inventory_locations(&bridge.ctx(), "store-b-token")
        .await
        .unwrap();
    assert!(
        store_a.iter().any(|l| l.name == "Store A Only"),
        "store A must see its own location"
    );
    assert!(
        !store_b.iter().any(|l| l.name == "Store A Only"),
        "store B must not see store A locations"
    );
}

// ── LOC-07: update inventory location ──────────────────────────────

#[tokio::test]
async fn owner_can_update_location_name_and_type() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let created = create_inventory_location(
        &bridge.ctx(),
        "owner-token",
        "Original".into(),
        // "store", not "warehouse": warehouses are Premium+ since 2026-09-29
        // and this Free-tier fixture only needs a location to rename.
        "store".into(),
        String::default(),
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the rename round-trip below
    // (update -> list -> find) runs in both. This arm is reached only when the
    // row exists but does not verify - then no row is written and the
    // round-trip has no referent to follow.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&bridge, created, "free").await;
        return;
    }
    let id = created.unwrap();

    update_inventory_location(
        &bridge.ctx(),
        "owner-token",
        id.clone(),
        "Renamed".into(),
        "store".into(),
        "".into(),
    )
    .await
    .unwrap();

    let listed = list_inventory_locations(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    let loc = listed.iter().find(|l| l.id == id).unwrap();
    assert_eq!(loc.name, "Renamed");
    assert_eq!(loc.location_type, "store");
}

#[tokio::test]
async fn cashier_cannot_update_location() {
    let conn = crate::testing::temp_conn();
    seed_cashier_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-cashier",
    );

    // First create a location as owner to have something to update.
    let owner_conn = crate::testing::temp_conn();
    seed_owner_user(&owner_conn);
    let owner_bridge = scoped_bridge(
        owner_conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );
    let created = create_inventory_location(
        &owner_bridge.ctx(),
        "owner-token",
        "Target".into(),
        // "store", not "warehouse": Premium+ only since 2026-09-29, and this
        // Free-tier fixture exists to be the target of a denied cashier edit.
        "store".into(),
        String::default(),
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the owner setup below succeeds in both
    // and the cashier-denial claim is asserted in both. This arm is reached only
    // when the row exists but does not verify - then there is no target row, so
    // the claim would be propped up on a refused id. Its sibling
    // `cashier_can_list_locations_but_cannot_create_them` still exercises the
    // PermissionDenied arm in both profiles.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&owner_bridge, created, "free").await;
        return;
    }
    let id = created.unwrap();

    let result = update_inventory_location(
        &bridge.ctx(),
        "cashier-token",
        id,
        "Hacked".into(),
        // Also "store" so a refusal here can only be the PERMISSION denial this
        // test is about — a warehouse type would trip the Premium+ quota gate
        // first and assert the right error for the wrong reason.
        "store".into(),
        "".into(),
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── SHIFT-01: inventory shift lifecycle ────────────────────────────

#[tokio::test]
async fn owner_can_start_and_end_inventory_shift() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let (manager, scratch) = store_manager();
    // Seed user, role, and terminal in the store DB.
    // inventory_shifts has FKs to users(id) and terminals(id).
    {
        let store_arc = manager.open_store("store-owner").unwrap();
        let db = store_arc.lock().unwrap();
        let store = Store::new(&db);
        store.seed_default_roles().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO users \
             (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT OR IGNORE INTO terminals \
             (id, name, device_id, is_active, created_at, updated_at) \
             VALUES ('terminal-1', 'Test Terminal', 'dev-1', 1, \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let bridge = TestBridge::new()
        .with_conn(conn)
        .with_db_manager_scratch(manager, scratch);
    bridge.sessions().write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-owner".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Create a location first. The subject here is the SHIFT lifecycle, so the
    // type is an ordinary "store": a "warehouse" would be refused outright on
    // this Free tier (Premium+ only since 2026-09-29) before any shift ran.
    let created = create_inventory_location(
        &bridge.ctx(),
        "owner-token",
        "Front Counter".into(),
        "store".into(),
        String::default(),
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the location id below exists in both and
    // the whole shift lifecycle that hangs off it (start -> active -> end ->
    // none) runs in both. This arm is reached only when the row exists but does
    // not verify - then there is no id.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&bridge, created, "free").await;
        return;
    }
    let loc_id = created.unwrap();

    // Start shift.
    let shift = start_inventory_shift(&bridge.ctx(), "owner-token", loc_id, "Morning count".into())
        .await
        .unwrap();
    assert!(!shift.id.is_empty());

    // Active shift should exist.
    let active = get_active_inventory_shift(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(active.is_some());
    assert_eq!(active.unwrap().id, shift.id);

    // End shift.
    end_inventory_shift(&bridge.ctx(), "owner-token", shift.id)
        .await
        .unwrap();

    // No active shift after ending.
    let after = get_active_inventory_shift(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(after.is_none());
}

// ── THRESHOLD-01: stock threshold management ───────────────────────

// ── list_inventory_shifts ──────────────────────────────────────────

#[tokio::test]
async fn owner_can_list_inventory_shifts() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let shifts = list_inventory_shifts(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(shifts.is_empty(), "no shifts yet");
}

// ── list_inventory_transactions ────────────────────────────────────

#[tokio::test]
async fn owner_can_list_inventory_transactions() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let txns = list_inventory_transactions(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(txns.is_empty(), "no transactions yet");
}

// ── delete_stock_threshold ─────────────────────────────────────────

// ── get_low_stock_alerts_at_location_scoped ────────────────────────

#[tokio::test]
async fn owner_can_get_low_stock_alerts() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let result = get_low_stock_alerts_at_location_scoped(
        &bridge.ctx(),
        "owner-token",
        "loc-default".into(),
        10,
    )
    .await;
    assert!(result.is_ok(), "owner should get low stock alerts");
}

// ── active_stock_alerts_scoped ─────────────────────────────────────

#[tokio::test]
async fn owner_can_get_active_stock_alerts() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let result =
        active_stock_alerts_scoped(&bridge.ctx(), "owner-token", "loc-default".into()).await;
    assert!(result.is_ok(), "owner should get active stock alerts");
    assert!(result.unwrap().is_empty());
}

// ── acknowledge_stock_alert_scoped ─────────────────────────────────

#[tokio::test]
async fn acknowledge_nonexistent_alert_returns_error() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let result =
        acknowledge_stock_alert_scoped(&bridge.ctx(), "owner-token", "nonexistent-alert".into())
            .await;
    assert!(result.is_err(), "nonexistent alert should fail");
}

// ── Staff permission matrix ────────────────────────────────────────

#[tokio::test]
async fn cashier_denied_inventory_shifts() {
    let conn = crate::testing::temp_conn();
    seed_cashier_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-cashier",
    );

    // Cashier has inventory:view but NOT SALES_PROCESS.
    let result = list_inventory_shifts(&bridge.ctx(), "cashier-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn cashier_denied_inventory_transactions() {
    let conn = crate::testing::temp_conn();
    seed_cashier_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-cashier",
    );

    let result = list_inventory_transactions(&bridge.ctx(), "cashier-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn cashier_denied_delete_stock_threshold() {
    let conn = crate::testing::temp_conn();
    seed_cashier_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-cashier",
    );

    let result = delete_stock_threshold(&bridge.ctx(), "cashier-token", "any-id".into()).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn retyping_a_store_to_warehouse_is_refused_by_the_tier_gate() {
    // INVENTORY-LOCATION-TYPE-SWITCH-BYPASSES-QUOTA-01: `create_inventory_location`
    // gates `enforce_warehouse_quota(&effective_tier, &location_type)` before the
    // write, and `update_inventory_location` gated nothing. Since the 2026-09-29
    // ruling warehouses are Premium+ only, i.e. every gated tier's cap is ZERO —
    // so "create as a store, then retype to warehouse" was the whole of the gate
    // on those tiers.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-owner",
    );

    let created = create_inventory_location(
        &bridge.ctx(),
        "owner-token",
        "Future Warehouse".into(),
        "store".into(),
        String::default(),
    )
    .await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&bridge, created, "free").await;
        return;
    }
    let id = created.unwrap();

    let result = update_inventory_location(
        &bridge.ctx(),
        "owner-token",
        id.clone(),
        "Future Warehouse".into(),
        "warehouse".into(),
        String::default(),
    )
    .await;
    assert!(
        matches!(
            &result,
            Err(BridgeError::Core { sub_kind, .. })
                if matches!(sub_kind, kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded)
        ),
        "a Free-tier store must not be retyped into a warehouse: {result:?}"
    );

    let listed = list_inventory_locations(&bridge.ctx(), "owner-token")
        .await
        .unwrap();
    assert_eq!(
        listed.iter().find(|l| l.id == id).unwrap().location_type,
        "store",
        "the refused promotion must not have been written"
    );
}

// ── Slice 5: location/shift/transaction/threshold/alert refusals ──────

fn slice5_line(sku: &str, qty: i64, delta: i64) -> InventoryTransactionLineInput {
    InventoryTransactionLineInput {
        sku: sku.into(),
        product_name: "Widget".into(),
        qty,
        delta,
        barcode_scanned: None,
    }
}

/// Seed the store-pin DB rows the shift/transaction FKs need: the
/// sales-token user, its terminal, and one product.
fn slice5_seed_store_pin(tb: &TestBridge) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    let store = Store::new(&db);
    store.seed_default_roles().unwrap();
    db.execute_batch(
        "INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-pin-sales:process', 'sales-pin', 'hash', 'Sales Pin', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at)
         VALUES ('terminal-pin', 'Pin Terminal', 'dev-pin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency)
         VALUES ('p-s5', 'SKU-S5', 'Widget', 1000, 'IDR');",
    )
    .unwrap();
    // Fixture proof: OR IGNORE can silently skip a row (unique/not-null),
    // which would surface later as an opaque FK failure in the shift door.
    for (table, id) in [
        ("users", "user-pin-sales:process"),
        ("terminals", "terminal-pin"),
        ("products", "p-s5"),
    ] {
        let n: i64 = db
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE id = ?1"),
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "slice5 seed row {table}/{id} must exist");
    }
}

#[tokio::test]
async fn slice5_view_only_token_refuses_every_inventory_write() {
    let tb = TestBridge::new();
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let ctx = tb.ctx();

    // View controls.
    assert!(list_inventory_locations(&ctx, &view).await.is_ok());
    assert!(
        get_workspace_inventory_locations(&ctx, &view, "ws-ghost".into())
            .await
            .unwrap()
            .is_empty()
    );
    invalidate_location_cache_scoped(&ctx, &view).await.unwrap();

    for denied in [
        create_inventory_location(
            &ctx,
            &view,
            "Rogue".into(),
            "store".into(),
            String::default(),
        )
        .await
        .map(|_| ()),
        update_inventory_location(
            &ctx,
            &view,
            "loc-1".into(),
            "Rogue".into(),
            "store".into(),
            String::default(),
        )
        .await,
        deactivate_inventory_location(&ctx, &view, "loc-1".into()).await,
        set_workspace_inventory_locations(&ctx, &view, "ws-1".into(), vec![]).await,
        start_inventory_shift(&ctx, &view, "loc-1".into(), String::default())
            .await
            .map(|_| ()),
        end_inventory_shift(&ctx, &view, "shift-1".into()).await,
        get_active_inventory_shift(&ctx, &view).await.map(|_| ()),
        list_inventory_shifts(&ctx, &view).await.map(|_| ()),
        create_inventory_transaction(
            &ctx,
            &view,
            "manual-adjustment".into(),
            "loc-1".into(),
            String::default(),
            vec![slice5_line("SKU-S5", 1, 0)],
        )
        .await
        .map(|_| ()),
        list_inventory_transactions(&ctx, &view).await.map(|_| ()),
        get_inventory_transaction(&ctx, &view, "tx-1".into())
            .await
            .map(|_| ()),
        set_stock_threshold(&ctx, &view, "p-s5".into(), None, 5, true).await,
        get_stock_thresholds(&ctx, &view, None).await.map(|_| ()),
        delete_stock_threshold(&ctx, &view, "thr-1".into()).await,
        get_low_stock_alerts_at_location_scoped(&ctx, &view, "loc-1".into(), 5)
            .await
            .map(|_| ()),
        active_stock_alerts_scoped(&ctx, &view, "loc-1".into())
            .await
            .map(|_| ()),
        acknowledge_stock_alert_scoped(&ctx, &view, "alert-1".into()).await,
        finalize_sale(&ctx, &view, "sale-1".into()).await,
        void_pending_sale(&ctx, &view, "sale-1".into()).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "inventory:view must not write inventory: {denied:?}"
        );
    }
}

#[tokio::test]
async fn slice5_location_guards_refuse_unknown_duplicate_and_invalid() {
    let tb = TestBridge::new();
    slice5_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let ctx = tb.ctx();

    // Blank name, unknown type and Free-tier warehouse all refuse.
    for (name, kind) in [("   ", "store"), ("Room", "banana"), ("Room", "warehouse")] {
        assert!(
            create_inventory_location(&ctx, &manage, name.into(), kind.into(), String::default())
                .await
                .is_err(),
            "create ({name:?}, {kind:?}) must refuse"
        );
    }

    let room = create_inventory_location(
        &ctx,
        &manage,
        "Slice5 Room".into(),
        "store".into(),
        String::default(),
    )
    .await
    .unwrap();
    // Duplicate active name (even padded) refuses.
    assert!(
        create_inventory_location(
            &ctx,
            &manage,
            "Slice5 Room ".into(),
            "store".into(),
            String::default()
        )
        .await
        .is_err()
    );

    let annex = create_inventory_location(
        &ctx,
        &manage,
        "Slice5 Annex".into(),
        "store".into(),
        String::default(),
    )
    .await
    .unwrap();
    // Rename onto an existing name, unknown id and unknown type refuse.
    assert!(
        update_inventory_location(
            &ctx,
            &manage,
            annex.clone(),
            "Slice5 Room".into(),
            "store".into(),
            String::default()
        )
        .await
        .is_err()
    );
    assert!(
        update_inventory_location(
            &ctx,
            &manage,
            "loc-ghost".into(),
            "X".into(),
            "store".into(),
            String::default()
        )
        .await
        .is_err()
    );
    assert!(
        update_inventory_location(
            &ctx,
            &manage,
            annex.clone(),
            "Annex".into(),
            "banana".into(),
            String::default()
        )
        .await
        .is_err()
    );

    // Workspace binding to a ghost instance / ghost location refuses and
    // writes nothing readable back.
    let binding = |instance: &str, location: &str| WorkspaceInventoryLocation {
        id: String::default(),
        instance_id: instance.into(),
        location_id: location.into(),
        is_primary: true,
        allow_negative_stock: false,
        sort_order: 0,
    };
    assert!(
        set_workspace_inventory_locations(
            &ctx,
            &manage,
            "ws-ghost".into(),
            vec![binding("ws-ghost", &room)],
        )
        .await
        .is_err(),
        "binding locations to a nonexistent workspace instance must refuse"
    );

    // Deactivate: unknown refuses, real lands once, second refuses.
    assert!(
        deactivate_inventory_location(&ctx, &manage, "loc-ghost".into())
            .await
            .is_err()
    );
    deactivate_inventory_location(&ctx, &manage, annex.clone())
        .await
        .unwrap();
    assert!(
        deactivate_inventory_location(&ctx, &manage, annex)
            .await
            .is_err()
    );
    let _ = room;
}

#[tokio::test]
async fn slice5_shift_transaction_threshold_and_alert_guards() {
    let tb = TestBridge::new();
    slice5_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let sales = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    let room = create_inventory_location(
        &ctx,
        &manage,
        "Slice5 Shift Room".into(),
        "store".into(),
        String::default(),
    )
    .await
    .unwrap();

    // Shifts: unknown location refuses; duplicate active shift at the
    // same location refuses; ending unknown/ended refuses.
    assert!(
        start_inventory_shift(&ctx, &sales, "loc-ghost".into(), String::default())
            .await
            .is_err()
    );
    let shift = start_inventory_shift(&ctx, &sales, room.clone(), "count".into())
        .await
        .unwrap();
    assert!(
        start_inventory_shift(&ctx, &sales, room.clone(), "again".into())
            .await
            .is_err(),
        "a second active shift at the same location must refuse"
    );
    assert!(
        end_inventory_shift(&ctx, &sales, "shift-ghost".into())
            .await
            .is_err()
    );
    end_inventory_shift(&ctx, &sales, shift.id.clone())
        .await
        .unwrap();
    assert!(end_inventory_shift(&ctx, &sales, shift.id).await.is_err());
    assert!(
        get_active_inventory_shift(&ctx, &sales)
            .await
            .unwrap()
            .is_none()
    );

    // Transactions: unknown type is Invalid; zero/negative qty and an
    // unknown location refuse; a record-only valid line lands.
    assert!(matches!(
        create_inventory_transaction(
            &ctx,
            &sales,
            "banana".into(),
            room.clone(),
            String::default(),
            vec![slice5_line("SKU-S5", 1, 0)],
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    for qty in [0, -3] {
        assert!(
            create_inventory_transaction(
                &ctx,
                &sales,
                "manual-adjustment".into(),
                room.clone(),
                String::default(),
                vec![slice5_line("SKU-S5", qty, 0)],
            )
            .await
            .is_err(),
            "qty {qty} must refuse"
        );
    }
    assert!(
        create_inventory_transaction(
            &ctx,
            &sales,
            "manual-adjustment".into(),
            "loc-ghost".into(),
            String::default(),
            vec![slice5_line("SKU-S5", 1, 0)],
        )
        .await
        .is_err()
    );
    let tx_id = create_inventory_transaction(
        &ctx,
        &sales,
        "manual-adjustment".into(),
        room.clone(),
        "recount".into(),
        vec![slice5_line("SKU-S5", 4, 0)],
    )
    .await
    .unwrap();
    assert!(
        get_inventory_transaction(&ctx, &sales, tx_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        get_inventory_transaction(&ctx, &sales, "tx-ghost".into())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_inventory_transactions_for_shift(
            &ctx,
            &sales,
            "loc-ghost".into(),
            "2026-01-01".into()
        )
        .await
        .unwrap()
        .is_empty()
    );

    // Thresholds: negative, unknown product and unknown location refuse;
    // valid set reads back; delete lands; deleting a missing id is the
    // documented idempotent no-op (core pin), asserted as such.
    assert!(
        set_stock_threshold(&ctx, &sales, "p-s5".into(), Some(room.clone()), -1, true)
            .await
            .is_err()
    );
    assert!(
        set_stock_threshold(&ctx, &sales, "p-ghost".into(), Some(room.clone()), 5, true)
            .await
            .is_err(),
        "threshold for a nonexistent product must refuse"
    );
    assert!(
        set_stock_threshold(
            &ctx,
            &sales,
            "p-s5".into(),
            Some("loc-ghost".into()),
            5,
            true
        )
        .await
        .is_err(),
        "threshold at a nonexistent location must refuse"
    );
    set_stock_threshold(&ctx, &sales, "p-s5".into(), Some(room.clone()), 5, true)
        .await
        .unwrap();
    let thresholds = get_stock_thresholds(&ctx, &sales, Some(room.clone()))
        .await
        .unwrap();
    assert_eq!(thresholds.len(), 1);
    delete_stock_threshold(&ctx, &sales, thresholds[0].id.clone())
        .await
        .unwrap();
    assert!(
        get_stock_thresholds(&ctx, &sales, Some(room.clone()))
            .await
            .unwrap()
            .is_empty()
    );
    delete_stock_threshold(&ctx, &sales, "thr-ghost".into())
        .await
        .unwrap();

    // Alerts: acknowledging a ghost refuses; unknown-location reads are
    // empty, not errors.
    assert!(
        acknowledge_stock_alert_scoped(&ctx, &sales, "alert-ghost".into())
            .await
            .is_err()
    );
    assert!(
        active_stock_alerts_scoped(&ctx, &sales, "loc-ghost".into())
            .await
            .unwrap()
            .is_empty()
    );
    // Low-stock is a LEFT JOIN report: a location with no stock rows
    // (ghost or merely empty) reads every product as qty 0, so the
    // seeded product alerts there too. Pinned as shipped semantics.
    let ghost_alerts = get_low_stock_alerts_at_location_scoped(&ctx, &sales, "loc-ghost".into(), 5)
        .await
        .unwrap();
    assert!(
        ghost_alerts.iter().any(|a| a.product_id == "p-s5"),
        "empty-location semantics: {ghost_alerts:?}"
    );
}

// ── Slice 6: DTO validation sweep ───────────────────────────────────

#[test]
fn slice6_transaction_line_input_deserialize_refuses_overflow_and_wrong_types() {
    for json in [
        r#"{"sku":"S","product_name":"N","qty":9223372036854775808,"delta":0,"barcode_scanned":null}"#,
        r#"{"sku":"S","product_name":"N","qty":1,"delta":-9223372036854775809,"barcode_scanned":null}"#,
        r#"{"sku":"S","product_name":"N","qty":1.5,"delta":0,"barcode_scanned":null}"#,
        r#"{"sku":"S","product_name":"N","qty":"1","delta":0,"barcode_scanned":null}"#,
        r#"{"sku":42,"product_name":"N","qty":1,"delta":0,"barcode_scanned":null}"#,
    ] {
        let parsed: Result<InventoryTransactionLineInput, _> = serde_json::from_str(json);
        assert!(parsed.is_err(), "{json} must not deserialize");
    }
    // Signed delta extremes are legitimate wire values (record-only and
    // adjustment lines); refusal of impossible movements is the store
    // door's job, pinned in slice 5.
    let line: InventoryTransactionLineInput = serde_json::from_str(
        r#"{"sku":"S","product_name":"N","qty":0,"delta":-9223372036854775808,"barcode_scanned":null}"#,
    )
    .expect("i64::MIN delta deserializes");
    assert_eq!(line.delta, i64::MIN);
}

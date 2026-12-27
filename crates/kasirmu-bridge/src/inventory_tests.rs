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

// ── stk15: workspace bindings, pending-sale pair, fault classification ─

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

/// Seed the store-pin DB with the provisioned baseline (workspace
/// instances `default-store-pos` / `default-warehouse`, …) plus the
/// sales-token user/terminal/product rows the shift and transaction
/// FKs need. Returns nothing; locations are created through the bridge
/// doors under test.
fn stk15_seed_store_pin(tb: &TestBridge) {
    slice5_seed_store_pin(tb);
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    kasirmu_core::migrations::seed_provisioned_baseline(&db);
    let instances: i64 = db
        .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
        .unwrap();
    assert_eq!(instances, 5, "provisioned baseline must seed 5 instances");
}

fn stk15_binding(
    instance: &str,
    location: &str,
    is_primary: bool,
    allow_negative_stock: bool,
    sort_order: i64,
) -> WorkspaceInventoryLocation {
    WorkspaceInventoryLocation {
        id: String::new(),
        instance_id: instance.into(),
        location_id: location.into(),
        is_primary,
        allow_negative_stock,
        sort_order,
    }
}

fn stk15_stock_at(tb: &TestBridge, product_id: &str, location_id: &str) -> i64 {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT COALESCE((SELECT qty FROM stock_summary
                          WHERE item_id = ?1 AND location_id = ?2), 0)",
        rusqlite::params![product_id, location_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn stk15_workspace_bindings_round_trip_and_resolver_views() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let ctx = tb.ctx();

    let room_a = create_inventory_location(
        &ctx,
        &manage,
        "Stk15 Room A".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();
    let room_b = create_inventory_location(
        &ctx,
        &manage,
        "Stk15 Room B".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();

    // Bind B second, A primary (negative stock allowed) first.
    set_workspace_inventory_locations(
        &ctx,
        &manage,
        "default-store-pos".into(),
        vec![
            stk15_binding("default-store-pos", &room_b, false, false, 1),
            stk15_binding("default-store-pos", &room_a, true, true, 0),
        ],
    )
    .await
    .unwrap();
    let bound = get_workspace_inventory_locations(&ctx, &view, "default-store-pos".into())
        .await
        .unwrap();
    assert_eq!(bound.len(), 2);
    assert_eq!(
        bound[0].location_id, room_a,
        "sort_order decides read order"
    );
    assert!(bound[0].is_primary);
    assert!(bound[0].allow_negative_stock);
    assert_eq!(bound[1].location_id, room_b);
    assert!(!bound[1].is_primary);

    // The unified resolver enriches the same bindings with names/flags.
    let resolved =
        get_workspace_locations_scoped(&ctx, &view, "default-store-pos".into(), "store-pos".into())
            .await
            .unwrap();
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].location_id, room_a);
    assert_eq!(resolved[0].location_name, "Stk15 Room A");
    assert!(resolved[0].is_primary);
    assert!(resolved[0].allow_negative_stock);

    // Unbound warehouse resolves to every active location, none primary.
    let warehouse =
        get_workspace_locations_scoped(&ctx, &view, "default-warehouse".into(), "warehouse".into())
            .await
            .unwrap();
    assert!(
        warehouse.iter().any(|l| l.location_id == room_a)
            && warehouse.iter().any(|l| l.location_id == room_b),
        "unbound warehouse must list active locations: {warehouse:?}"
    );
    assert!(warehouse.iter().all(|l| !l.is_primary));

    // Unknown workspace type has no binding concept: empty, not error.
    assert!(
        get_workspace_locations_scoped(&ctx, &view, "default-store-pos".into(), "banana".into())
            .await
            .unwrap()
            .is_empty()
    );
    // Ghost instance is a named NotFound, not an empty picker.
    stk15_assert_core_kind(
        get_workspace_locations_scoped(&ctx, &view, "ws-ghost".into(), "store-pos".into()).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "resolve ghost workspace",
    );

    // Split-brain: a single-binding FK plus multi-binding rows refuse.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET bound_location_id = ?1
             WHERE id = 'default-store-pos'",
            [&room_b],
        )
        .unwrap();
    }
    stk15_assert_core_kind(
        get_workspace_locations_scoped(&ctx, &view, "default-store-pos".into(), "store-pos".into())
            .await,
        kasirmu_core::CoreErrorKind::Validation,
        "split-brain workspace binding",
    );
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET bound_location_id = NULL
             WHERE id = 'default-store-pos'",
            [],
        )
        .unwrap();
    }

    // Rebinding replaces wholesale; clearing with an empty set works.
    set_workspace_inventory_locations(
        &ctx,
        &manage,
        "default-store-pos".into(),
        vec![stk15_binding("default-store-pos", &room_b, true, false, 0)],
    )
    .await
    .unwrap();
    let rebound = get_workspace_inventory_locations(&ctx, &view, "default-store-pos".into())
        .await
        .unwrap();
    assert_eq!(rebound.len(), 1);
    assert_eq!(rebound[0].location_id, room_b);
    set_workspace_inventory_locations(&ctx, &manage, "default-store-pos".into(), vec![])
        .await
        .unwrap();
    assert!(
        get_workspace_inventory_locations(&ctx, &view, "default-store-pos".into())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn stk15_finalize_and_void_pending_sale_boundaries() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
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
        "Stk15 Sale Room".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();

    // Seed pending/completed sales directly: the doors under test act
    // on rows the checkout flow would have written. Money stays i64
    // minor units. p-void carries deduction_locations for 2 units of
    // SKU-S5 at the room; p-bad carries malformed deduction JSON.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(&format!(
            "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
                VALUES ('p-s5', '{room}', 3, '2026-07-31T00:00:00.000Z');
             INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
                VALUES ('stk15-p1', 'pending', 2500, 'IDR', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                       ('stk15-c1', 'completed', 2500, 'IDR', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO sales (id, status, total_minor, currency, line_count, deduction_locations, created_at, updated_at)
                VALUES ('stk15-p-void', 'pending', 2000, 'IDR', 1,
                        '{{\"lines\":[{{\"sku\":\"SKU-S5\",\"deductions\":[{{\"location_id\":\"{room}\",\"qty\":2}}]}}]}}',
                        '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                       ('stk15-p-bad', 'pending', 2000, 'IDR', 1, 'not-json',
                        '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');"
        ))
        .unwrap();
    }
    let sale_state = |id: &str| -> Option<(String, i64)> {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT status, version FROM sales WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };

    // Finalize transitions pending -> completed exactly once; a retry
    // is the documented idempotent no-op (version does not move again,
    // so loyalty cannot double-award).
    finalize_sale(&ctx, &sales, "stk15-p1".into())
        .await
        .unwrap();
    let (status, version) = sale_state("stk15-p1").unwrap();
    assert_eq!(status, "completed");
    finalize_sale(&ctx, &sales, "stk15-p1".into())
        .await
        .unwrap();
    assert_eq!(
        sale_state("stk15-p1").unwrap(),
        ("completed".into(), version)
    );

    // Shipped semantics, pinned as-is: finalizing a ghost or an
    // already-completed sale is also a silent no-op and creates no row.
    // (Contrast void below, which names the missing pending sale.)
    finalize_sale(&ctx, &sales, "stk15-ghost".into())
        .await
        .unwrap();
    assert!(sale_state("stk15-ghost").is_none());
    finalize_sale(&ctx, &sales, "stk15-c1".into())
        .await
        .unwrap();
    assert_eq!(sale_state("stk15-c1").unwrap().0, "completed");

    // Void restores the deducted stock to its original location.
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 3);
    void_pending_sale(&ctx, &sales, "stk15-p-void".into())
        .await
        .unwrap();
    assert_eq!(sale_state("stk15-p-void").unwrap().0, "voided");
    assert_eq!(
        stk15_stock_at(&tb, "p-s5", &room),
        5,
        "void must credit the 2 deducted units back"
    );

    // Void refuses, by name, anything that is not a pending sale.
    for id in ["stk15-p-void", "stk15-c1", "stk15-ghost"] {
        stk15_assert_core_kind(
            void_pending_sale(&ctx, &sales, id.into()).await,
            kasirmu_core::CoreErrorKind::NotFound,
            "void a non-pending sale",
        );
    }
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 5);

    // Malformed deduction JSON fails closed: still pending, no credit.
    stk15_assert_core_kind(
        void_pending_sale(&ctx, &sales, "stk15-p-bad".into()).await,
        kasirmu_core::CoreErrorKind::Validation,
        "void with malformed deduction_locations",
    );
    assert_eq!(sale_state("stk15-p-bad").unwrap().0, "pending");
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 5);

    // A voided sale cannot be resurrected by finalize.
    finalize_sale(&ctx, &sales, "stk15-p-void".into())
        .await
        .unwrap();
    assert_eq!(sale_state("stk15-p-void").unwrap().0, "voided");
}

#[tokio::test]
async fn stk15_alert_acknowledge_and_threshold_boundaries() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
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
        "Stk15 Alert Room".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();

    // Zero is a legitimate threshold boundary (alert only at empty);
    // re-setting the same product/location updates in place.
    set_stock_threshold(&ctx, &sales, "p-s5".into(), Some(room.clone()), 0, true)
        .await
        .unwrap();
    let thresholds = get_stock_thresholds(&ctx, &sales, Some(room.clone()))
        .await
        .unwrap();
    assert_eq!(thresholds.len(), 1);
    set_stock_threshold(&ctx, &sales, "p-s5".into(), Some(room.clone()), 5, false)
        .await
        .unwrap();
    let thresholds = get_stock_thresholds(&ctx, &sales, Some(room.clone()))
        .await
        .unwrap();
    assert_eq!(thresholds.len(), 1, "re-set must update, not duplicate");

    // Seed an active alert event and acknowledge it through the door:
    // the acknowledger is the session user, and a second acknowledge
    // names the now-missing ACTIVE alert.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO stock_alert_events
                (id, threshold_id, product_id, location_id, current_qty, threshold,
                 status, triggered_at)
             VALUES ('stk15-alert-1', ?1, 'p-s5', ?2, 0, 5, 'active',
                     '2026-07-31T00:00:00.000Z')",
            rusqlite::params![thresholds[0].id, room],
        )
        .unwrap();
    }
    let active = active_stock_alerts_scoped(&ctx, &sales, room.clone())
        .await
        .unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].product_sku, "SKU-S5");
    assert_eq!(active[0].status, "active");

    acknowledge_stock_alert_scoped(&ctx, &sales, "stk15-alert-1".into())
        .await
        .unwrap();
    let after = active_stock_alerts_scoped(&ctx, &sales, room.clone())
        .await
        .unwrap();
    assert_eq!(after.len(), 1, "acknowledged alerts stay listed");
    assert_eq!(after[0].status, "acknowledged");
    assert!(
        after[0]
            .acknowledged_by
            .as_deref()
            .is_some_and(|u| u.starts_with("user-pin-")),
        "acknowledger must be the session user: {:?}",
        after[0].acknowledged_by
    );
    stk15_assert_core_kind(
        acknowledge_stock_alert_scoped(&ctx, &sales, "stk15-alert-1".into()).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "double acknowledge",
    );
}

#[tokio::test]
async fn stk15_adjustment_atomicity_and_shift_listing() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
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
        "Stk15 Adjust Room".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
             VALUES ('p-s5', ?1, 10, '2026-07-31T00:00:00.000Z')",
            [&room],
        )
        .unwrap();
    }
    let line = |sku: &str, qty: i64, delta: i64| InventoryTransactionLineInput {
        sku: sku.into(),
        product_name: "Widget".into(),
        qty,
        delta,
        barcode_scanned: None,
    };

    // Signed deltas move stock; record-only delta 0 does not.
    let tx1 = create_inventory_transaction(
        &ctx,
        &sales,
        "manual-adjustment".into(),
        room.clone(),
        "shrinkage".into(),
        vec![line("SKU-S5", 3, -3)],
    )
    .await
    .unwrap();
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 7);
    create_inventory_transaction(
        &ctx,
        &sales,
        "stock-count".into(),
        room.clone(),
        "recount".into(),
        vec![line("SKU-S5", 7, 0)],
    )
    .await
    .unwrap();
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 7);

    // The detail read carries the recorded line.
    let (header, lines) = get_inventory_transaction(&ctx, &sales, tx1.clone())
        .await
        .unwrap()
        .expect("created transaction must be readable");
    assert_eq!(header.location_id, room);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].sku, "SKU-S5");
    assert_eq!(lines[0].qty, 3);

    // Over-deduction refuses atomically: no header, no stock change.
    let before = list_inventory_transactions(&ctx, &sales)
        .await
        .unwrap()
        .len();
    assert!(
        create_inventory_transaction(
            &ctx,
            &sales,
            "manual-adjustment".into(),
            room.clone(),
            "too much".into(),
            vec![line("SKU-S5", 99, -99)],
        )
        .await
        .is_err(),
        "adjusting below zero must refuse"
    );
    assert_eq!(stk15_stock_at(&tb, "p-s5", &room), 7);
    assert_eq!(
        list_inventory_transactions(&ctx, &sales)
            .await
            .unwrap()
            .len(),
        before,
        "a refused adjustment must not leave a header row"
    );

    // Multi-line atomicity: a bad second line rolls the first back too.
    assert!(
        create_inventory_transaction(
            &ctx,
            &sales,
            "manual-adjustment".into(),
            room.clone(),
            "mixed".into(),
            vec![line("SKU-S5", 2, -2), line("SKU-GHOST", 1, -1)],
        )
        .await
        .is_err()
    );
    assert_eq!(
        stk15_stock_at(&tb, "p-s5", &room),
        7,
        "the valid first line must roll back with the refused second"
    );
    assert_eq!(
        list_inventory_transactions(&ctx, &sales)
            .await
            .unwrap()
            .len(),
        before
    );

    // Type vocabulary is exact: case/whitespace variants are Invalid
    // at the bridge door and write nothing.
    for bad_type in [
        "Sale",
        "SALE",
        " manual-adjustment",
        "manual_adjustment",
        "",
    ] {
        assert!(
            matches!(
                create_inventory_transaction(
                    &ctx,
                    &sales,
                    bad_type.into(),
                    room.clone(),
                    String::new(),
                    vec![line("SKU-S5", 1, 0)],
                )
                .await,
                Err(BridgeError::Invalid(_))
            ),
            "type {bad_type:?} must refuse as Invalid"
        );
    }
    assert_eq!(
        list_inventory_transactions(&ctx, &sales)
            .await
            .unwrap()
            .len(),
        before
    );

    // Shift-window listing: matching staff+location+window sees the
    // transactions; a future window or another location sees none.
    let in_window =
        list_inventory_transactions_for_shift(&ctx, &sales, room.clone(), "2020-01-01".into())
            .await
            .unwrap();
    assert_eq!(in_window.len(), before);
    assert!(
        list_inventory_transactions_for_shift(&ctx, &sales, room.clone(), "2999-01-01".into())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        list_inventory_transactions_for_shift(
            &ctx,
            &sales,
            "loc-ghost".into(),
            "2020-01-01".into()
        )
        .await
        .unwrap()
        .is_empty()
    );
}

/// Every inventory door, driven with the token each door requires.
/// `invalidate_location_cache_scoped` is the one door with no store
/// connection, so fault matrices expect it to keep succeeding.
async fn stk15_all_doors(
    tb: &TestBridge,
    manage: &str,
    view: &str,
    sales: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = tb.ctx();
    vec![
        (
            "create_inventory_location",
            create_inventory_location(&ctx, manage, "X".into(), "store".into(), String::new())
                .await
                .map(|_| ()),
        ),
        (
            "list_inventory_locations",
            list_inventory_locations(&ctx, view).await.map(|_| ()),
        ),
        (
            "update_inventory_location(store)",
            update_inventory_location(
                &ctx,
                manage,
                "loc-1".into(),
                "X".into(),
                "store".into(),
                String::new(),
            )
            .await,
        ),
        (
            "update_inventory_location(warehouse)",
            update_inventory_location(
                &ctx,
                manage,
                "loc-1".into(),
                "X".into(),
                "warehouse".into(),
                String::new(),
            )
            .await,
        ),
        (
            "deactivate_inventory_location",
            deactivate_inventory_location(&ctx, manage, "loc-1".into()).await,
        ),
        (
            "get_workspace_locations_scoped",
            get_workspace_locations_scoped(&ctx, view, "ws-1".into(), "store-pos".into())
                .await
                .map(|_| ()),
        ),
        (
            "set_workspace_inventory_locations",
            set_workspace_inventory_locations(&ctx, manage, "ws-1".into(), vec![]).await,
        ),
        (
            "get_workspace_inventory_locations",
            get_workspace_inventory_locations(&ctx, view, "ws-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "start_inventory_shift",
            start_inventory_shift(&ctx, sales, "loc-1".into(), String::new())
                .await
                .map(|_| ()),
        ),
        (
            "end_inventory_shift",
            end_inventory_shift(&ctx, sales, "shift-1".into()).await,
        ),
        (
            "get_active_inventory_shift",
            get_active_inventory_shift(&ctx, sales).await.map(|_| ()),
        ),
        (
            "list_inventory_shifts",
            list_inventory_shifts(&ctx, sales).await.map(|_| ()),
        ),
        (
            "create_inventory_transaction",
            create_inventory_transaction(
                &ctx,
                sales,
                "manual-adjustment".into(),
                "loc-1".into(),
                String::new(),
                vec![slice5_line("SKU-S5", 1, 0)],
            )
            .await
            .map(|_| ()),
        ),
        (
            "list_inventory_transactions",
            list_inventory_transactions(&ctx, sales).await.map(|_| ()),
        ),
        (
            "list_inventory_transactions_for_shift",
            list_inventory_transactions_for_shift(&ctx, sales, "loc-1".into(), "2020-01-01".into())
                .await
                .map(|_| ()),
        ),
        (
            "get_inventory_transaction",
            get_inventory_transaction(&ctx, sales, "tx-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "set_stock_threshold",
            set_stock_threshold(&ctx, sales, "p-s5".into(), None, 5, true).await,
        ),
        (
            "get_stock_thresholds",
            get_stock_thresholds(&ctx, sales, None).await.map(|_| ()),
        ),
        (
            "delete_stock_threshold",
            delete_stock_threshold(&ctx, sales, "thr-1".into()).await,
        ),
        (
            "get_low_stock_alerts_at_location_scoped",
            get_low_stock_alerts_at_location_scoped(&ctx, sales, "loc-1".into(), 5)
                .await
                .map(|_| ()),
        ),
        (
            "active_stock_alerts_scoped",
            active_stock_alerts_scoped(&ctx, sales, "loc-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "acknowledge_stock_alert_scoped",
            acknowledge_stock_alert_scoped(&ctx, sales, "alert-1".into()).await,
        ),
        (
            "finalize_sale",
            finalize_sale(&ctx, sales, "sale-1".into()).await,
        ),
        (
            "void_pending_sale",
            void_pending_sale(&ctx, sales, "sale-1".into()).await,
        ),
        (
            "invalidate_location_cache_scoped",
            invalidate_location_cache_scoped(&ctx, view).await,
        ),
    ]
}

#[tokio::test]
async fn stk15_unsafe_store_id_is_internal_for_every_door() {
    // A session whose store id would escape the data directory must
    // refuse as an Internal fault at every door that opens the store —
    // never create a file outside it, never misreport as a denial.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = scoped_bridge(
        conn,
        "owner-token",
        "user-owner",
        "role-owner",
        "../stk15-escape",
    );
    for (door, result) in
        stk15_all_doors(&bridge, "owner-token", "owner-token", "owner-token").await
    {
        if door == "invalidate_location_cache_scoped" {
            assert!(result.is_ok(), "{door} takes no store connection");
        } else {
            assert!(
                matches!(&result, Err(BridgeError::Internal(msg))
                    if msg.contains("opening store db")),
                "{door} with an unsafe store id must refuse Internal: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn stk15_poisoned_store_lock_is_internal_for_every_door() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let sales = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;

    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    for (door, result) in stk15_all_doors(&tb, &manage, &view, &sales).await {
        if door == "invalidate_location_cache_scoped" {
            assert!(result.is_ok(), "{door} takes no store connection");
        } else {
            assert!(
                matches!(&result, Err(BridgeError::Internal(msg))
                    if msg.contains("store db lock")),
                "{door} with a poisoned store lock must refuse Internal: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn stk15_missing_subscription_refuses_location_doors_without_writes() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let ctx = tb.ctx();
    let room = create_inventory_location(
        &ctx,
        &manage,
        "Stk15 Sub Room".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();

    // Remove the default tenant subscription from the GLOBAL identity
    // DB: both quota-gated doors must fail closed as Internal, and
    // neither may write.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
            )
            .unwrap();
    }
    let created = create_inventory_location(
        &ctx,
        &manage,
        "Stk15 Sub Annex".into(),
        "store".into(),
        String::new(),
    )
    .await;
    assert!(
        matches!(&created, Err(BridgeError::Internal(msg))
            if msg.contains("subscription not found")),
        "missing subscription must refuse Internal: {created:?}"
    );
    let promoted = update_inventory_location(
        &ctx,
        &manage,
        room.clone(),
        "Stk15 Sub Room".into(),
        "warehouse".into(),
        String::new(),
    )
    .await;
    assert!(
        matches!(&promoted, Err(BridgeError::Internal(msg))
            if msg.contains("subscription not found")),
        "warehouse promotion without subscription must refuse Internal: {promoted:?}"
    );
    let listed = list_inventory_locations(&ctx, &view).await.unwrap();
    assert!(!listed.iter().any(|l| l.name == "Stk15 Sub Annex"));
    assert_eq!(
        listed.iter().find(|l| l.id == room).unwrap().location_type,
        "store",
        "the refused promotion must not have been written"
    );
}

#[tokio::test]
async fn stk15_warehouse_rename_and_global_threshold_and_shifts() {
    let tb = TestBridge::new();
    stk15_seed_store_pin(&tb);
    let manage = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_LOCATIONS_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let sales = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    // A pre-existing (legacy) warehouse can be renamed on a Free tier:
    // only a PROMOTION into warehouse is quota-gated, not stewardship
    // of a row that already is one.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO inventory_locations (id, name, type, is_active)
                VALUES ('loc-stk15-wh', 'Stk15 Legacy Warehouse', 'warehouse', 1),
                       ('loc-stk15-off', 'Stk15 Closed Room', 'store', 0);
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
                VALUES ('p-s5', 'loc-stk15-wh', 2, '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    update_inventory_location(
        &ctx,
        &manage,
        "loc-stk15-wh".into(),
        "Stk15 Renamed Warehouse".into(),
        "warehouse".into(),
        String::new(),
    )
    .await
    .unwrap();
    let listed = list_inventory_locations(&ctx, &view).await.unwrap();
    let wh = listed.iter().find(|l| l.id == "loc-stk15-wh").unwrap();
    assert_eq!(wh.name, "Stk15 Renamed Warehouse");
    assert_eq!(wh.location_type, "warehouse");

    // Global (location-less) threshold: readable via the None door,
    // invisible to a per-location read, and it drives low-stock alerts
    // at a location with no custom threshold of its own.
    set_stock_threshold(&ctx, &sales, "p-s5".into(), None, 5, true)
        .await
        .unwrap();
    let global = get_stock_thresholds(&ctx, &sales, None).await.unwrap();
    assert_eq!(global.len(), 1);
    assert_eq!(global[0].threshold, 5);
    assert!(
        get_stock_thresholds(&ctx, &sales, Some("loc-stk15-wh".into()))
            .await
            .unwrap()
            .is_empty()
    );
    let alerts = get_low_stock_alerts_at_location_scoped(&ctx, &sales, "loc-stk15-wh".into(), 0)
        .await
        .unwrap();
    let alert = alerts
        .iter()
        .find(|a| a.product_id == "p-s5")
        .expect("global threshold 5 must alert at qty 2 even with default 0");
    assert_eq!(alert.current_qty, 2);
    assert_eq!(alert.threshold, 5);
    assert_eq!(alert.price_minor, 1000, "money stays i64 minor units");

    // One user may hold active shifts at two locations at once; the
    // history list carries both, and ending both clears the active one.
    let room = create_inventory_location(
        &ctx,
        &manage,
        "Stk15 Shift Room".into(),
        "store".into(),
        String::new(),
    )
    .await
    .unwrap();
    let shift_a = start_inventory_shift(&ctx, &sales, room.clone(), "a".into())
        .await
        .unwrap();
    let shift_b = start_inventory_shift(&ctx, &sales, "loc-stk15-wh".into(), "b".into())
        .await
        .unwrap();
    assert_ne!(shift_a.id, shift_b.id);
    assert_eq!(list_inventory_shifts(&ctx, &sales).await.unwrap().len(), 2);
    assert!(
        get_active_inventory_shift(&ctx, &sales)
            .await
            .unwrap()
            .is_some()
    );
    end_inventory_shift(&ctx, &sales, shift_a.id).await.unwrap();
    end_inventory_shift(&ctx, &sales, shift_b.id).await.unwrap();
    assert!(
        get_active_inventory_shift(&ctx, &sales)
            .await
            .unwrap()
            .is_none()
    );
}

// ── Slice 34d: the shared store open/lock fault spelling ──────────
//
// Every inventory door now opens and locks through one pair of
// helpers, including `update_inventory_location`'s quota re-open and
// re-lock — the two fault arms the stk15 sweeps could never reach,
// because the promotion check's identical open/lock of the same
// store faults first. The sweeps still pin the doors end to end;
// this pins the shared bodies the quota arms now ride on.

#[test]
fn s34d_shared_store_open_and_lock_faults_are_internal() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    // Control: a safe store id opens and locks.
    let conn = open_store_conn(&ctx, "store-s34d").expect("safe store id opens");
    drop(lock_store_db(&conn).expect("unpoisoned lock locks"));

    // An unsafe store id is an Internal open fault, never a file
    // created outside the data directory.
    let fault = open_store_conn(&ctx, "../s34d-escape");
    assert!(
        matches!(&fault, Err(BridgeError::Internal(msg)) if msg.contains("opening store db")),
        "unsafe store id must fault Internal naming the open: {fault:?}"
    );

    // A poisoned lock is an Internal lock fault, never a denial.
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());
    let conn = open_store_conn(&ctx, "store-s34d").expect("the cached conn reopens");
    let fault = lock_store_db(&conn);
    assert!(
        matches!(&fault, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
        "poisoned lock must fault Internal naming the lock: {fault:?}"
    );
}

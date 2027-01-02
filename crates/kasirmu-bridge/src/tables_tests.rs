//! Unit tests for the table command bodies (Wave-F test relocation:
//! moved out of `apps/desktop-client/src/commands/tables_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `tables.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the nine bridge command bodies and the
//! module's `Store`/`Table` imports exactly as the desktop sibling
//! module did. The desktop file's `scoped_state` harness (which built
//! `AppState::for_test_with_conn`, swapped in an isolated
//! `StoreDatabaseManager` and seeded a session) maps 1:1 onto the
//! crate's headless `TestBridge`; every assertion is kept verbatim.

use super::*;
use crate::testing::TestBridge;

use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;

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

fn seed_staff(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// Unique per-test directory for the isolated store-db manager. The manager
/// creates the directory lazily on first `open_store`; rooted under
/// `target/test-scratch` rather than `std::env::temp_dir()`, which on this
/// project's Windows machines is the MACHINE-level `C:\WINDOWS\TEMP` -- a
/// directory an ordinary user can create in but not delete from, so a stale
/// entry made the create itself fail with `os error 5`. `scratch_dir`'s
/// per-call UUID replaces the pid/nanos/counter triple.
fn unique_store_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-tables");
    (scratch.path().to_path_buf(), scratch)
}

/// Isolated store-db manager over a fresh directory — the direct twin of the
/// desktop `scoped_state` harness's
/// `StoreDatabaseManager::new(temp_dir, migrations::ALL)`.
///
/// Returns the `ScratchDir` guard alongside: `scratch_dir()` hands back a bare
/// `PathBuf` that nothing deletes, and this module was one of six that leaked a
/// directory per test because of it (706 measured). The guard must ride on the
/// bridge — see `TestBridge::with_db_manager_scratch`.
fn store_manager() -> (StoreDatabaseManager, kasirmu_test_support::ScratchDir) {
    let (dir, scratch) = unique_store_dir();
    (
        StoreDatabaseManager::new(dir, kasirmu_core::migrations::ALL),
        scratch,
    )
}

/// `TestBridge` with a fresh migrated global DB, an isolated store-db dir
/// and one seeded session (the bridge twin of the desktop `scoped_state` +
/// `mock_app` pair).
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

fn make_table(name: &str) -> Table {
    Table {
        id: String::default(), // DB generates UUID
        name: name.into(),
        capacity: 4,
        pos_x: 50.0,
        pos_y: 50.0,
        shape: "circle".into(),
        width: 10.0,
        height: 10.0,
        status: "available".into(),
        active_sale_id: None,
        section: "Indoor".into(),
        active: true,
        sort_order: 0,
        created_at: String::default(),
        updated_at: String::default(),
    }
}

// ── Session validation ────────────────────────────────────────────

#[test]
fn tables_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_list_tables_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = list_tables_scoped(&bridge.ctx(), "bad-token", None).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Permission matrix: owner (has TABLES_CREATE/EDIT/DELETE) ──────

#[tokio::test]
async fn owner_can_create_table() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = create_table_scoped(&bridge.ctx(), "tok", make_table("T1")).await;
    assert!(result.is_ok(), "owner should create a table");
    let t = result.unwrap();
    assert_eq!(t.name, "T1");
    assert_ne!(t.id, "");
}

#[tokio::test]
async fn owner_can_list_tables() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    // Create two tables then list.
    create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    create_table_scoped(&bridge.ctx(), "tok", make_table("T2"))
        .await
        .unwrap();

    let tables = list_tables_scoped(&bridge.ctx(), "tok", None)
        .await
        .unwrap();
    assert_eq!(tables.len(), 2);
    assert!(tables.iter().any(|t| t.name == "T1"));
    assert!(tables.iter().any(|t| t.name == "T2"));
}

#[tokio::test]
async fn owner_can_get_table_by_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    let fetched = get_table_scoped(&bridge.ctx(), "tok", &created.id).await;
    assert!(fetched.is_ok());
    assert!(fetched.unwrap().is_some());
}

#[tokio::test]
async fn owner_can_update_table() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let mut created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    created.name = "T1-updated".into();
    let updated = update_table_scoped(&bridge.ctx(), "tok", created).await;
    assert!(updated.is_ok(), "owner should update a table");
    assert_eq!(updated.unwrap().name, "T1-updated");
}

#[tokio::test]
async fn owner_can_delete_table() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    let deleted = delete_table_scoped(&bridge.ctx(), "tok", &created.id).await;
    assert!(deleted.is_ok(), "owner should delete a table");

    let fetched = get_table_scoped(&bridge.ctx(), "tok", &created.id)
        .await
        .unwrap();
    assert!(fetched.is_none(), "deleted table should not exist");
}

#[tokio::test]
async fn owner_can_update_table_status() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    // "cleaning" is a valid status without requiring a sale FK.
    let updated = update_table_status_scoped(&bridge.ctx(), "tok", &created.id, "cleaning").await;
    if let Err(ref e) = updated {
        eprintln!("status error: {e:?}");
    }
    assert!(updated.is_ok(), "owner should update table status");
    assert_eq!(updated.unwrap().status, "cleaning");
}

// ── assign_table_order / release_table permission checks ──────────
// These tests verify permission denial. Positive tests are omitted
// because assign_table_order requires a valid sale FK, and the Sale
// creation path is complex (Cart → Sale::from_cart → create_sale).
// Core Store tests in crates/kasirmu-core/src/db/tables_tests.rs already
// cover the assign/release business logic.

#[tokio::test]
async fn staff_denied_assign_table_order() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "owner-tok", "user-owner", "role-owner", "s1");
    bridge.sessions().write().unwrap().insert(
        "staff-tok".into(),
        SessionContext::new(
            "user-staff".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Staff has TABLES_ASSIGN but the scoped function also checks via
    // require_permission_for_session. Verify the FK error surfaces (staff
    // passes permission but sale FK fails) OR a permission denial.
    let result = assign_table_order_scoped(&bridge.ctx(), "staff-tok", "table-1", "sale-1").await;
    // Staff HAS TABLES_ASSIGN, so this will get past the permission check
    // but fail on the missing table FK. That's fine — the point is it
    // doesn't panic and the permission gate is exercised.
    assert!(result.is_err());
}

#[tokio::test]
async fn staff_denied_release_table() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "owner-tok", "user-owner", "role-owner", "s1");
    bridge.sessions().write().unwrap().insert(
        "staff-tok".into(),
        SessionContext::new(
            "user-staff".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Staff has TABLES_CLOSE so the permission gate is passed.
    // The error will be a missing table FK — verify it doesn't panic.
    let result = release_table_scoped(&bridge.ctx(), "staff-tok", "nonexistent-table").await;
    assert!(result.is_err());
}

// ── Permission matrix: staff (has TABLES_ASSIGN/CLOSE but NOT CREATE/EDIT/DELETE) ─

#[tokio::test]
async fn staff_denied_create_table() {
    let conn = crate::testing::temp_conn();
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = create_table_scoped(&bridge.ctx(), "tok", make_table("T1")).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── list_tables_scoped ────────────────────────────────────────────

#[tokio::test]
async fn list_tables_empty_when_no_tables() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let tables = list_tables_scoped(&bridge.ctx(), "tok", None)
        .await
        .unwrap();
    assert!(tables.is_empty());
}

#[tokio::test]
async fn list_tables_scoped_filter_by_section() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let mut indoor = make_table("Indoor-1");
    indoor.section = "Indoor".into();
    let mut patio = make_table("Patio-1");
    patio.section = "Patio".into();

    create_table_scoped(&bridge.ctx(), "tok", indoor)
        .await
        .unwrap();
    create_table_scoped(&bridge.ctx(), "tok", patio)
        .await
        .unwrap();

    let indoor_tables = list_tables_scoped(&bridge.ctx(), "tok", Some("Indoor".into()))
        .await
        .unwrap();
    assert_eq!(indoor_tables.len(), 1);
    assert_eq!(indoor_tables[0].name, "Indoor-1");
}

// ── list_sections_scoped ──────────────────────────────────────────

#[tokio::test]
async fn list_sections_returns_created_sections() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let mut t1 = make_table("T1");
    t1.section = "Patio".into();
    let mut t2 = make_table("T2");
    t2.section = "Bar".into();
    let mut t3 = make_table("T3");
    t3.section = "Patio".into();

    create_table_scoped(&bridge.ctx(), "tok", t1).await.unwrap();
    create_table_scoped(&bridge.ctx(), "tok", t2).await.unwrap();
    create_table_scoped(&bridge.ctx(), "tok", t3).await.unwrap();

    let sections = list_sections_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert!(sections.contains(&"Patio".to_string()));
    assert!(sections.contains(&"Bar".to_string()));
}

// ── get_table_scoped returns None for unknown id ──────────────────

#[tokio::test]
async fn get_table_scoped_returns_none_for_unknown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = get_table_scoped(&bridge.ctx(), "tok", "nonexistent-id")
        .await
        .unwrap();
    assert!(result.is_none());
}

// ── Slice 25c: create/update must not bypass the status/link doors ──

#[tokio::test]
async fn s25c_create_and_update_cannot_forge_table_status_or_sale_link() {
    // TBL-01 reserves `occupied` for a table linked to an active sale,
    // reached only through assign_table_order_scoped; release is the
    // only way back, and update_table_status_scoped owns plain status
    // transitions. The full-row create/update doors must not become a
    // side entrance that forges any of those states: a TABLES_EDIT
    // holder renaming a table is not thereby seating or unseating a
    // party, and a new table cannot be born occupied or pre-linked.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();

    // A real sale in the store DB, so a forged link is not stopped by
    // the foreign key alone — the door itself must refuse it.
    let sale_id = {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        let cart = kasirmu_core::Cart::new("USD".parse().unwrap());
        let sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
        Store::new(&db).create_sale(&sale).unwrap();
        sale.id
    };

    // Born occupied, born linked, and born with a nonsense status all
    // refuse, and none of them lands a row.
    for (name, status, link) in [
        ("BornOccupied", "occupied", None),
        ("BornLinked", "available", Some(sale_id.clone())),
        ("BornNonsense", "banana", None),
    ] {
        let mut forged = make_table(name);
        forged.status = status.into();
        forged.active_sale_id = link;
        let result = create_table_scoped(&ctx, "tok", forged).await;
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "create {name} ({status}) must refuse as Core: {result:?}"
        );
    }
    assert!(
        list_tables_scoped(&ctx, "tok", None)
            .await
            .unwrap()
            .is_empty(),
        "a refused create must not land a row"
    );

    // Control: an ordinary available table creates, then seats via the
    // assign door.
    let created = create_table_scoped(&ctx, "tok", make_table("T1"))
        .await
        .unwrap();

    // Full-row update cannot move status or link in either direction.
    for (status, link) in [
        ("occupied", None),
        ("available", Some(sale_id.clone())),
        ("reserved", None),
        ("banana", None),
    ] {
        let mut forged = created.clone();
        forged.status = status.into();
        forged.active_sale_id = link;
        let result = update_table_scoped(&ctx, "tok", forged).await;
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "update to {status} must refuse as Core: {result:?}"
        );
        let after = get_table_scoped(&ctx, "tok", &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after.status, "available", "refused update must not write");
        assert_eq!(after.active_sale_id, None);
    }

    // Seat the party properly, then prove update can neither unseat it
    // nor re-point it, while a floor-plan edit that carries the
    // occupied/link pair through unchanged still works.
    let seated = assign_table_order_scoped(&ctx, "tok", &created.id, &sale_id)
        .await
        .unwrap();
    assert_eq!(seated.status, "occupied");
    for (status, link) in [
        ("available", None),
        ("cleaning", None),
        ("occupied", None),
        ("occupied", Some("some-other-sale".to_string())),
    ] {
        let mut forged = seated.clone();
        forged.status = status.into();
        forged.active_sale_id = link;
        let result = update_table_scoped(&ctx, "tok", forged).await;
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "update of a seated table to {status} must refuse: {result:?}"
        );
    }
    let mut renamed = seated.clone();
    renamed.name = "T1-renamed".into();
    renamed.pos_x = 60.0;
    let renamed = update_table_scoped(&ctx, "tok", renamed).await.unwrap();
    assert_eq!(renamed.name, "T1-renamed");
    assert_eq!(renamed.status, "occupied");
    assert_eq!(renamed.active_sale_id.as_deref(), Some(sale_id.as_str()));
}

/// Every table door with plausible arguments, normalised so one
/// assertion shape sweeps all nine.
async fn s25c_all_table_doors(
    bridge: &TestBridge,
    token: &str,
    table_id: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    let mut update = make_table("Tx");
    update.id = table_id.into();
    vec![
        (
            "list",
            list_tables_scoped(&ctx, token, None).await.map(|_| ()),
        ),
        (
            "get",
            get_table_scoped(&ctx, token, table_id).await.map(|_| ()),
        ),
        (
            "sections",
            list_sections_scoped(&ctx, token).await.map(|_| ()),
        ),
        (
            "create",
            create_table_scoped(&ctx, token, make_table("Tx-new"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_table_scoped(&ctx, token, update).await.map(|_| ()),
        ),
        ("delete", delete_table_scoped(&ctx, token, table_id).await),
        (
            "status",
            update_table_status_scoped(&ctx, token, table_id, "cleaning")
                .await
                .map(|_| ()),
        ),
        (
            "assign",
            assign_table_order_scoped(&ctx, token, table_id, "sale-x")
                .await
                .map(|_| ()),
        ),
        (
            "release",
            release_table_scoped(&ctx, token, table_id)
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s25c_every_table_door_refuses_an_unknown_token() {
    // The reads gate on sales:process|sales:view and are
    // session-scoped: an unknown token must not read another store's
    // floor plan, and no write door may treat it as a session.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    let doors = s25c_all_table_doors(&bridge, "bad-token", &created.id).await;
    assert_eq!(doors.len(), 9, "every table door is swept");
    for (door, result) in doors {
        assert!(
            matches!(result, Err(BridgeError::InvalidSession)),
            "{door} with an unknown token must refuse InvalidSession: {result:?}"
        );
    }
    // Nothing was written through the refused doors.
    let after = get_table_scoped(&bridge.ctx(), "tok", &created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.status, "available");
    assert_eq!(
        list_tables_scoped(&bridge.ctx(), "tok", None)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn s25c_poisoned_store_lock_is_internal_for_every_table_door() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    let store_conn = bridge.db_manager().open_store("s1").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());
    let doors = s25c_all_table_doors(&bridge, "tok", &created.id).await;
    assert_eq!(doors.len(), 9);
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25c_unsafe_store_id_is_internal_for_every_table_door() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "../s25c-escape");
    let doors = s25c_all_table_doors(&bridge, "tok", "t-x").await;
    assert_eq!(doors.len(), 9);
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg)) if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25c_broken_store_tables_fault_not_empty_for_every_table_door() {
    // A broken store DB must fault on every door — an Ok(empty list)
    // would render a wiped floor plan as a quiet restaurant.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let created = create_table_scoped(&bridge.ctx(), "tok", make_table("T1"))
        .await
        .unwrap();
    {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE tables;")
            .unwrap();
    }
    let doors = s25c_all_table_doors(&bridge, "tok", &created.id).await;
    assert_eq!(doors.len(), 9);
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25c_each_write_door_asks_for_its_own_permission() {
    // One permission per write door, pinned in both directions: a
    // token granting an unrelated permission is denied everywhere,
    // and a token granting exactly the door's permission passes that
    // gate (success, or a Core fault past the gate — never a denial).
    // Swapping two doors' permission constants fails here. The reads
    // gate on sales:process|sales:view, so the unrelated token is
    // denied there too.
    use kasirmu_core::permissions as perm;
    let bridge = TestBridge::new();
    let wrong = bridge.token_granting(perm::SETTINGS_READ).await;
    let ctx = bridge.ctx();
    assert!(matches!(
        list_tables_scoped(&ctx, &wrong, None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_table_scoped(&ctx, &wrong, "nope").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sections_scoped(&ctx, &wrong).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    let mut update = make_table("Tx");
    update.id = "t-x".into();
    let denied: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "create",
            create_table_scoped(&ctx, &wrong, make_table("Tx"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_table_scoped(&ctx, &wrong, update).await.map(|_| ()),
        ),
        ("delete", delete_table_scoped(&ctx, &wrong, "t-x").await),
        (
            "status",
            update_table_status_scoped(&ctx, &wrong, "t-x", "cleaning")
                .await
                .map(|_| ()),
        ),
        (
            "assign",
            assign_table_order_scoped(&ctx, &wrong, "t-x", "sale-x")
                .await
                .map(|_| ()),
        ),
        (
            "release",
            release_table_scoped(&ctx, &wrong, "t-x").await.map(|_| ()),
        ),
    ];
    for (door, result) in denied {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} without its permission must deny: {result:?}"
        );
    }

    let create_tok = bridge.token_granting(perm::TABLES_CREATE).await;
    let created = create_table_scoped(&ctx, &create_tok, make_table("T1"))
        .await
        .unwrap();

    let edit_tok = bridge.token_granting(perm::TABLES_EDIT).await;
    let mut renamed = created.clone();
    renamed.name = "T1-renamed".into();
    let renamed = update_table_scoped(&ctx, &edit_tok, renamed).await.unwrap();
    assert_eq!(renamed.name, "T1-renamed");
    // The edit token does not carry the create door with it.
    assert!(matches!(
        create_table_scoped(&ctx, &edit_tok, make_table("T2")).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    let close_tok = bridge.token_granting(perm::TABLES_CLOSE).await;
    let cleaned = update_table_status_scoped(&ctx, &close_tok, &created.id, "cleaning")
        .await
        .unwrap();
    assert_eq!(cleaned.status, "cleaning");
    let released = release_table_scoped(&ctx, &close_tok, &created.id)
        .await
        .unwrap();
    assert_eq!(released.status, "cleaning");
    assert_eq!(released.active_sale_id, None);

    // Assign's gate is its own: the close token cannot seat a party,
    // the assign token passes the gate and faults on the missing sale.
    assert!(matches!(
        assign_table_order_scoped(&ctx, &close_tok, &created.id, "sale-x").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let assign_tok = bridge.token_granting(perm::TABLES_ASSIGN).await;
    assert!(matches!(
        assign_table_order_scoped(&ctx, &assign_tok, &created.id, "sale-x").await,
        Err(BridgeError::Core { .. })
    ));

    let delete_tok = bridge.token_granting(perm::TABLES_DELETE).await;
    // A cleaning, unlinked table deletes through its own door only.
    assert!(matches!(
        delete_table_scoped(&ctx, &close_tok, &created.id).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    delete_table_scoped(&ctx, &delete_tok, &created.id)
        .await
        .unwrap();
    let view_tok = bridge.token_granting(perm::SALES_VIEW).await;
    assert!(
        get_table_scoped(&ctx, &view_tok, &created.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[derive(Default)]
struct S25cSink {
    events: std::sync::Mutex<Vec<(&'static str, serde_json::Value)>>,
}

impl crate::ctx::EventSink for S25cSink {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.events.lock().unwrap().push((event, payload));
    }
}

#[tokio::test]
async fn s25c_table_lifecycle_emits_status_and_deleted_events() {
    // The floor plan is live UI: every successful write broadcasts the
    // row it produced, delete broadcasts the id, and a refused write
    // broadcasts nothing a second screen could act on.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let sink = std::sync::Arc::new(S25cSink::default());
    let bridge =
        scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1").with_emitter(sink.clone());
    bridge.sessions().write().unwrap().insert(
        "staff-tok".into(),
        SessionContext::new(
            "user-staff".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = bridge.ctx();

    // Denied create emits nothing.
    assert!(
        create_table_scoped(&ctx, "staff-tok", make_table("Nope"))
            .await
            .is_err()
    );
    assert!(sink.events.lock().unwrap().is_empty());

    let sale_id = {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        let cart = kasirmu_core::Cart::new("USD".parse().unwrap());
        let sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
        Store::new(&db).create_sale(&sale).unwrap();
        sale.id
    };

    let created = create_table_scoped(&ctx, "tok", make_table("T1"))
        .await
        .unwrap();
    let mut renamed = created.clone();
    renamed.name = "T1-renamed".into();
    update_table_scoped(&ctx, "tok", renamed).await.unwrap();
    // A refused status move emits nothing.
    assert!(
        update_table_status_scoped(&ctx, "tok", &created.id, "banana")
            .await
            .is_err()
    );
    assert_eq!(sink.events.lock().unwrap().len(), 2);

    assign_table_order_scoped(&ctx, "tok", &created.id, &sale_id)
        .await
        .unwrap();
    release_table_scoped(&ctx, "tok", &created.id)
        .await
        .unwrap();
    update_table_status_scoped(&ctx, "tok", &created.id, "available")
        .await
        .unwrap();
    delete_table_scoped(&ctx, "tok", &created.id).await.unwrap();

    let events = sink.events.lock().unwrap();
    let names: Vec<&str> = events.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "tables:status-changed",
            "tables:status-changed",
            "tables:status-changed",
            "tables:status-changed",
            "tables:status-changed",
            "tables:deleted",
        ]
    );
    let statuses: Vec<&str> = events[..5]
        .iter()
        .map(|(_, payload)| payload["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        statuses,
        [
            "available",
            "available",
            "occupied",
            "cleaning",
            "available"
        ]
    );
    assert_eq!(events[1].1["name"], "T1-renamed");
    assert_eq!(events[2].1["active_sale_id"], sale_id.as_str());
    assert!(events[3].1["active_sale_id"].is_null());
    for (_, payload) in &events[..5] {
        assert_eq!(payload["id"], created.id.as_str());
    }
    assert_eq!(events[5].1["id"], created.id.as_str());
}

#[tokio::test]
async fn s25c_tables_are_scoped_to_the_session_store() {
    // The session's store is the tenant boundary: a table created in
    // one store is invisible and undeletable from another, even for
    // the same owner account.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok-s1", "user-owner", "role-owner", "s1");
    bridge.sessions().write().unwrap().insert(
        "tok-s2".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "s2".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = bridge.ctx();
    let created = create_table_scoped(&ctx, "tok-s1", make_table("T1"))
        .await
        .unwrap();

    assert!(
        list_tables_scoped(&ctx, "tok-s2", None)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_table_scoped(&ctx, "tok-s2", &created.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_sections_scoped(&ctx, "tok-s2")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        delete_table_scoped(&ctx, "tok-s2", &created.id).await,
        Err(BridgeError::Core { .. })
    ));
    // The s1 row is untouched by the cross-store attempt.
    assert!(
        get_table_scoped(&ctx, "tok-s1", &created.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn s25c_inactive_and_unsectioned_tables_stay_off_the_floor_plan() {
    // Deactivation is the lifecycle door for a table that must not be
    // seated: it leaves list/sections but stays readable by id, and an
    // empty section never becomes a phantom section heading.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();

    let mut retired = make_table("Retired");
    retired.active = false;
    retired.section = "Patio".into();
    let retired = create_table_scoped(&ctx, "tok", retired).await.unwrap();
    let mut unsectioned = make_table("Loose");
    unsectioned.section = String::default();
    create_table_scoped(&ctx, "tok", unsectioned).await.unwrap();

    let listed = list_tables_scoped(&ctx, "tok", None).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Loose");
    assert!(list_sections_scoped(&ctx, "tok").await.unwrap().is_empty());
    let fetched = get_table_scoped(&ctx, "tok", &retired.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!fetched.active);
}

// ── Session-only read gates (slice A) ─────────────────────────────

fn seed_gate_user(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id],
    )
    .unwrap();
}

fn insert_gate_session(bridge: &TestBridge, token: &str, user_id: &str, role_id: &str) {
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn table_reads_gate_on_sales_process_or_sales_view() {
    // A valid session alone used to read the floor plan. The three
    // reads now need sales:process (the register) or sales:view (the
    // read-only roles): Staff and Manager hold both, Auditor holds
    // sales:view, and the empty Custom preset holds neither.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_gate_user(&conn, "user-staff", "role-staff");
    seed_gate_user(&conn, "user-auditor", "role-auditor");
    seed_gate_user(&conn, "user-manager", "role-manager");
    seed_gate_user(&conn, "user-zero", "role-custom");
    let bridge = scoped_bridge(conn, "owner-tok", "user-owner", "role-owner", "s1");
    insert_gate_session(&bridge, "staff-tok", "user-staff", "role-staff");
    insert_gate_session(&bridge, "auditor-tok", "user-auditor", "role-auditor");
    insert_gate_session(&bridge, "manager-tok", "user-manager", "role-manager");
    insert_gate_session(&bridge, "zero-tok", "user-zero", "role-custom");
    let ctx = bridge.ctx();
    let created = create_table_scoped(&ctx, "owner-tok", make_table("T1"))
        .await
        .unwrap();

    // Zero-permission session: denied at all three read doors.
    assert!(matches!(
        list_tables_scoped(&ctx, "zero-tok", None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_table_scoped(&ctx, "zero-tok", &created.id).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sections_scoped(&ctx, "zero-tok").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Staff, Auditor and Manager each pass all three.
    for token in ["staff-tok", "auditor-tok", "manager-tok"] {
        assert_eq!(
            list_tables_scoped(&ctx, token, None).await.unwrap().len(),
            1,
            "{token}"
        );
        assert!(
            get_table_scoped(&ctx, token, &created.id)
                .await
                .unwrap()
                .is_some(),
            "{token}"
        );
        assert_eq!(
            list_sections_scoped(&ctx, token).await.unwrap(),
            ["Indoor"],
            "{token}"
        );
    }
}

// ── Cross-terminal edit leases (extracted from the desktop shell) ───

fn lease_tracker() -> std::sync::RwLock<kasirmu_lan::TableLeaseTracker> {
    std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new())
}

#[tokio::test]
async fn lease_claim_records_and_release_clears_by_cart_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let tracker = lease_tracker();
    let ctx = bridge.ctx();

    claim_table_lease_scoped(
        &ctx,
        &tracker,
        "tok",
        "sale-42".into(),
        Some("Table 7".into()),
    )
    .await
    .expect("owner claim must record the lease");
    {
        let guard = tracker.read().unwrap();
        let held = guard
            .get_lease("Table 7", now_epoch_ms())
            .expect("lease recorded under the table key");
        // No terminal id is registered on the test bridge, so the door
        // falls back to the same spellings the desktop shell used.
        assert_eq!(held.terminal_id, "local-terminal");
        assert_eq!(held.terminal_label.as_deref(), Some("terminal"));
        assert_eq!(held.held_cart_id.as_deref(), Some("sale-42"));
    }

    // Release carries only the cart id; it must still clear the lease
    // keyed by the table name.
    release_table_lease_scoped(&ctx, &tracker, "tok", "sale-42".into())
        .await
        .expect("owner release must clear the lease");
    assert!(
        tracker
            .read()
            .unwrap()
            .active_leases(now_epoch_ms())
            .is_empty(),
        "release must clear the tracker"
    );
}

#[tokio::test]
async fn lease_claim_conflicts_with_foreign_holder_and_validates_ids() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let tracker = lease_tracker();
    tracker
        .write()
        .unwrap()
        .try_acquire(
            kasirmu_lan::TableLockAcquired {
                table_id: "Table 9".into(),
                terminal_id: "terminal-ipad-waiter".into(),
                terminal_label: None,
                held_cart_id: Some("sale-99".into()),
                lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
                acquired_at: chrono::Utc::now().to_rfc3339(),
            },
            now_epoch_ms(),
        )
        .unwrap();
    let ctx = bridge.ctx();

    let err = claim_table_lease_scoped(
        &ctx,
        &tracker,
        "tok",
        "sale-9".into(),
        Some("Table 9".into()),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("terminal-ipad-waiter")),
        "a foreign hold must conflict by holder name, got {err:?}"
    );

    for (tab_id, table_number) in [
        ("", Some("Table 7".to_string())),
        (" sale-42 ", Some("Table 7".to_string())),
        ("sale-42", Some(String::default())),
        ("sale-42", Some(" Table 7 ".to_string())),
    ] {
        let err = claim_table_lease_scoped(&ctx, &tracker, "tok", tab_id.into(), table_number)
            .await
            .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }
    let err = release_table_lease_scoped(&ctx, &tracker, "tok", " sale-42 ".into())
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // A foreign lease survives this terminal's release attempt, and an
    // unknown session is refused at both doors before anything moves.
    release_table_lease_scoped(&ctx, &tracker, "tok", "sale-99".into())
        .await
        .expect("foreign release attempt must not error");
    assert_eq!(
        tracker
            .read()
            .unwrap()
            .get_lease("Table 9", now_epoch_ms())
            .map(|l| l.terminal_id.clone()),
        Some("terminal-ipad-waiter".to_string())
    );
    assert!(matches!(
        claim_table_lease_scoped(&ctx, &tracker, "bad-token", "sale-1".into(), None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        release_table_lease_scoped(&ctx, &tracker, "bad-token", "sale-1".into()).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn lease_doors_gate_on_tables_edit() {
    // The empty Custom preset holds no tables grant: both lease doors
    // must refuse it and record nothing (DESKTOP-TABLE-LEASE-UNGATED-01).
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_gate_user(&conn, "user-zero", "role-custom");
    let bridge = scoped_bridge(conn, "owner-tok", "user-owner", "role-owner", "s1");
    insert_gate_session(&bridge, "zero-tok", "user-zero", "role-custom");
    let tracker = lease_tracker();
    let ctx = bridge.ctx();

    assert!(matches!(
        claim_table_lease_scoped(
            &ctx,
            &tracker,
            "zero-tok",
            "sale-42".into(),
            Some("Table 7".into()),
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        release_table_lease_scoped(&ctx, &tracker, "zero-tok", "sale-42".into()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(
        tracker
            .read()
            .unwrap()
            .active_leases(now_epoch_ms())
            .is_empty(),
        "a refused claim must not record a lease"
    );
}

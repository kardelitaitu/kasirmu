//! Unit tests for the workspaces bridge module.
//!
//! Relocated from the desktop command module (Wave E / EW7). The shell's
//! `AppState::for_test` / tauri mock app are replaced by the headless
//! `TestBridge` harness (`crate::testing`); global-identity-DB mutations
//! are hoisted into the `picker_state` seed closure so they land on the
//! connection BEFORE `with_conn` hands it to the bridge (BW1b/CW1).

use super::*;

use crate::testing::TestBridge;
use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_loads};

// -- The broken-seed leg for these listings (crate::testing, RULE at :217-221) --

// ── Token Rejection ─────────────────────────────────────────────────

#[test]
fn workspaces_scoped_rejects_invalid_token() {
    let tb = crate::testing::TestBridge::new();
    let result = tb.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── WorkspaceTypeDto ─────────────────────────────────────────────────

#[test]
fn workspace_type_dto_debug() {
    let dto = WorkspaceTypeDto {
        key: "retail".into(),
        name: "Retail".into(),
        description: "Retail POS".into(),
        icon: "store".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("retail"));
    assert!(d.contains("Retail POS"));
}

#[test]
fn workspace_type_dto_serialize() {
    let dto = WorkspaceTypeDto {
        key: "restaurant".into(),
        name: "Restaurant".into(),
        description: String::default(),
        icon: "utensils".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["key"], "restaurant");
    assert_eq!(json["description"], "");
}

// ── WorkspaceScreenDto ──────────────────────────────────────────────

#[test]
fn workspace_screen_dto_debug() {
    let dto = WorkspaceScreenDto {
        screen_key: "pos".into(),
        sort_order: 1,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("pos"));
    assert!(d.contains('1'));
}

#[test]
fn workspace_screen_dto_serialize() {
    let dto = WorkspaceScreenDto {
        screen_key: "history".into(),
        sort_order: 5,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["screen_key"], "history");
    assert_eq!(json["sort_order"], 5);
}

// ── CreateInstanceRequest ───────────────────────────────────────────

#[test]
fn create_instance_request_deserializes() {
    let json = r#"{
        "id": "ws-dt-1",
        "type_key": "restaurant-pos",
        "store_id": "store-downtown",
        "name": "Downtown - Cashier 1"
    }"#;
    let req: CreateInstanceRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.id, "ws-dt-1");
    assert_eq!(req.type_key, "restaurant-pos");
    assert_eq!(req.name, "Downtown - Cashier 1");
    assert!(req.description.is_none());
    assert!(req.colour.is_none());
    assert!(req.purpose_key.is_none());
}

// ── BootResolution (ADR #4 Phase 3) ─────────────────────────────────

#[test]
fn boot_resolution_dto_serialize_bound() {
    let res = BootResolution {
        is_bound: true,
        store_id: "store-downtown".into(),
        instance_id: Some("ws-dt-cashier-1".into()),
    };
    let json = serde_json::to_value(&res).unwrap();
    assert_eq!(json["isBound"].as_bool(), Some(true));
    assert_eq!(json["storeId"], "store-downtown");
    assert_eq!(json["instanceId"], "ws-dt-cashier-1");
}

#[test]
fn boot_resolution_dto_serialize_unbound() {
    let res = BootResolution {
        is_bound: false,
        store_id: "default".into(),
        instance_id: None,
    };
    let json = serde_json::to_value(&res).unwrap();
    assert_eq!(json["isBound"].as_bool(), Some(false));
    assert_eq!(json["storeId"], "default");
    assert!(json["instanceId"].is_null());
}

#[test]
fn boot_resolution_dto_debug() {
    let res = BootResolution {
        is_bound: false,
        store_id: "default".into(),
        instance_id: None,
    };
    let d = format!("{res:?}");
    assert!(d.contains("default"));
    assert!(d.contains("false"));
}

// ── Pre-session picker ticket binding (audit-open-findings residual) ──────────
//
// TDD red: `list_workspaces` / `list_workspace_screens` must bind the
// listing to the authenticated user server-side. Previously the commands
// trusted the caller-supplied `role_id` / `user_id`, so any caller who
// knew an owner's id could enumerate instances in any store as
// `role-owner`. Now the caller presents a short-lived HMAC ticket and the
// REAL role is resolved from the global identity DB.

use kasirmu_core::LocationProfile;
use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

/// Seed the GLOBAL identity DB with an owner and a limited user whose
/// role has no workspace-type grants (so it sees no instances — the
/// retired cashier role behaved the same way; 0048 sweep).
fn seed_global_users(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner',   'owner',   'hash', 'Owner',   'role-owner',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
}

fn make_profile(id: &str, name: &str) -> LocationProfile {
    LocationProfile {
        id: id.to_owned(),
        name: name.to_owned(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".to_owned(),
        timezone: "UTC".to_owned(),
        is_primary: false,
        created_at: "2026-07-01T10:00:00Z".to_owned(),
        updated_at: "2026-07-01T10:00:00Z".to_owned(),
    }
}

/// Build a TestBridge whose global identity DB is seeded with users (plus
/// any caller-supplied global-DB mutation, applied BEFORE the connection is
/// handed to the bridge) and whose file-backed store manager carries
/// store-a (1 instance) and store-b (1 instance) so cross-store isolation
/// can be exercised. The harness owns a unique temp store dir.
fn picker_state(global_seed: impl FnOnce(&rusqlite::Connection)) -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    global_seed(&conn);
    let tb = crate::testing::TestBridge::new().with_conn(conn);

    for (store_id, instance_id) in [("store-a", "ws-a-1"), ("store-b", "ws-b-1")] {
        let conn = tb.db_manager().open_store(store_id).unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_location_profile(&make_profile(store_id, store_id))
            .unwrap();
        store
            .create_workspace_instance(instance_id, "store-pos", store_id, "POS", "", None)
            .unwrap();
    }
    tb
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_rejects_invalid_session() {
    let tb = picker_state(|_| {});

    let result =
        list_workspaces_for_store_scoped(&tb.ctx(), "missing-token", "store-a".into()).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_refuses_a_session_without_terminals_read() {
    // The sole UI caller is the terminal-management screen, whose sibling
    // doors (list/get/ping terminals, device binding) all require
    // TERMINALS_READ. This cross-store picker named no permission, so any
    // authenticated session could enumerate a named store's instances --
    // and trigger the read-repair write into it. Worse, the listing keyed
    // on the SESSION's cached role_id: a session minted before a demotion
    // (here modelled directly: the account is role-lite, the session still
    // claims role-owner) took the owner bypass and saw every instance.
    // The gate re-derives the role from the account row, so the stale
    // claim must not answer.
    let tb = picker_state(|_| {});
    tb.sessions().write().unwrap().insert(
        "cashier-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-cashier".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    let listed =
        list_workspaces_for_store_scoped(&tb.ctx(), "cashier-token", "store-a".into()).await;
    assert!(
        matches!(listed, Err(BridgeError::PermissionDenied(_))),
        "a session whose account holds no terminals:read must be refused, \
         whatever role the session claims: {listed:?}"
    );
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_admits_terminals_read_and_still_role_filters() {
    // The gate is TERMINALS_READ (Owner/Manager/Admin presets), not
    // owner-only: a terminals reader whose role carries no workspace-type
    // grants is admitted and still sees no instances -- admission and
    // role filtering are separate questions.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES \
                ('role-term', 'Terminals', 'Terminal reader', '[\"terminals:read\"]', \
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'); \
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES \
                ('user-term', 'term', 'hash', 'Term', 'role-term', 1, \
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    });
    mint_session(&tb, "term-token", "user-term", "role-term", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "term-token", "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.is_empty(),
        "terminals reader with no workspace-type grants sees no instances, got {rows:?}"
    );
}

/// The read-repair: an EMPTY store DB lists what the GLOBAL DB holds.
///
/// This is the branch the split-brain fix exists for. `list_workspaces_for_store_scoped`
/// reads the store DB (`store-<store_id>.sqlite`), but `provision_device` writes the
/// workspaces into the GLOBAL `kasir.db` — so a freshly provisioned terminal opened an
/// EMPTY store file and the picker showed nothing. The repair notices the empty list,
/// re-reads the global DB, copies the rows across and returns them.
///
/// Every other scoped-listing test builds its fixture through `picker_state`, which seeds
/// a profile and an instance INTO the store DB (`:189-199`) — so all of them take the
/// non-empty path. Nothing exercised the repair itself, which is this test's whole point:
/// the fallback is the reason the change exists, and it was the one branch without a test.
///
/// # This used to be `#[ignore]`d, and why
///
/// The repair returned the global rows (so the picker looked fixed) while the store DB
/// stayed EMPTY, re-running against the same file on every boot. Two causes, both fixed
/// in `workspaces.rs`:
/// 1. the repair discarded its `execute` result, so a rejected write was invisible;
/// 2. the write used GLOBAL column names against a STORE database — `store_profiles` and
///    `workspace_instances.store_id` were renamed to `locations` and `location_id` by
///    `20260906_rename_store_to_location.sql`, so the INSERT failed with
///    "no such table: store_profiles" and the FK then rejected the instance.
/// The repair now resolves the names the target DB actually has.
///
/// The repair is `repair_store_db_from_global_rows` (`workspaces.rs:129`), called by
/// `list_workspaces` (the picker path, `workspaces.rs:337`) and by its sibling
/// `list_workspaces_for_store_scoped` (`workspaces.rs:994`), so the terminal-
/// management screen's cross-store picker repairs the same way.
#[tokio::test]
async fn list_workspaces_repairs_from_global_when_the_store_db_is_empty() {
    // `picker_state` always seeds the store DB, so seed the GLOBAL db by hand. Raw SQL
    // because the two schemas differ: the global db has `workspace_instances` keyed on
    // `location_id` (renamed from `store_id` by `20260906_rename_store_to_location.sql:18`)
    // and FK-linked to `locations`, not to `store_profiles` — which is the split-brain this
    // repair exists for. `picker_state` seeds that location row via `locations`.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            // The FK target first: the global schema links `workspace_instances.location_id`
            // to `locations`, so the location row has to exist before the instance.
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    // Empty the STORE db that `picker_state` seeded, leaving the global rows as the
    // only source — the exact production state this repairs. `locations` is the
    // post-rename name for what a store DB used to call `store_profiles`
    // (`20260906_rename_store_to_location.sql:18`).
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    // The repair lives in `list_workspaces` — the PICKER path, which is the one the
    // reported defect was measured through (the workspace-picker provider calls
    // `listWorkspaces` -> the `list_workspaces` command). Its sibling
    // `list_workspaces_for_store_scoped` (the terminal-management screen's cross-store
    // picker) has no repair, which is worth knowing but is not this test's subject.
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300);

    let listed = list_workspaces(&tb.ctx(), ticket, "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.iter().any(|d| d.instance_id == "ws-global-a"),
        "the repair must return the global row for an empty store db, got {rows:?}"
    );

    // And it must have COPIED it, not merely returned it: the next read has to find the
    // row in the store db, because the repair only runs while that table is empty. A
    // return-without-copy would pass the assertion above and reproduce the defect on the
    // following boot, so this half is the one that pins the repair's actual contract.
    let cached: i64 = {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-a'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        cached, 1,
        "the repair must persist the row into the store db, not only return it"
    );
}

/// The asymmetry is CLOSED: the sibling entry point now repairs too.
///
/// The repair was added to `list_workspaces` (the picker path) and not to
/// `list_workspaces_for_store_scoped` — the terminal-management screen's cross-store picker,
/// reachable from the desktop shell (`apps/desktop-tauri/src/commands/workspaces.rs:261`).
/// Reading the two functions shows the difference (the sibling has `lock_global` for the
/// assignment but neither `has_empty` nor `global_rows`); this asserts it against the same
/// fixture, so the divergence is a measured fact rather than a reading.
///
/// Same global row, same empty store DB as the test above — and the sibling returns `[]`.
/// A terminal opened through this path therefore still shows the empty grid this whole
/// defect is about.
#[tokio::test]
async fn list_workspaces_for_store_scoped_repairs_from_global_when_the_store_db_is_empty() {
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    // The sibling now repairs. This test previously asserted `rows.is_empty()` and told
    // whoever extended the repair to flip this assertion -- which is exactly what
    // happened (O-M77): the store db is seeded from the global rows, and the picker
    // shows them instead of the empty grid.
    assert_eq!(
        rows.len(),
        1,
        "the sibling must repair an empty store db from the global rows; got {rows:?}"
    );
    assert_eq!(rows[0].instance_id, "ws-global-a");
    assert_eq!(rows[0].type_key, "store-pos");
    // ...and the repair PERSISTS, which is the half that failed in round 26: a repair
    // that only returns the rows re-runs on every boot. Read the store db directly.
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let cached: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            cached, 1,
            "the repair must persist the row into the store db, not only return it"
        );
    }
}

/// The SAME repair, with the FK target present: it persists.
///
/// Round 26 measured the repair failing and round 28 established why — its INSERT needs a
/// `locations` row in the store db, and a freshly provisioned terminal has none. This is the
/// complement, and it is the half that shows the diagnosis is right rather than merely
/// consistent with the failure: keep that row and the identical insert works.
///
/// The one difference from `list_workspaces_repairs_from_global_when_the_store_db_is_empty` is
/// the absent `DELETE FROM locations`. Same global row, same emptied instances table, same
/// call — so between the two tests the ONLY variable is the FK target, which is what makes
/// this a controlled comparison instead of two anecdotes.
///
/// It describes a real state, not a contrived one: a merchant who created a location through
/// Settings has exactly this row (`create_location_profile_scoped` writes into the store db via
/// `ctx.resolve_scope`, `ctx.rs:389-392`), and for them the repair works.
#[tokio::test]
async fn the_read_repair_persists_when_its_fk_target_exists() {
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        // Instances only. The `locations` row stays, which is the whole point.
        db.execute("DELETE FROM workspace_instances", []).unwrap();
    }
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300);

    let listed = list_workspaces(&tb.ctx(), ticket, "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.iter().any(|d| d.instance_id == "ws-global-a"),
        "the repair must still return the global row, got {rows:?}"
    );

    let cached: i64 = {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-a'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        cached, 1,
        "with its FK target present the repair persists — vs 0 in the sibling test above, \
         which differs ONLY by that row. This is what identifies the missing target as the cause."
    );
}

// ── Pre-session screen listing: the account and the store are both checked ──
//
// The ticket is verified in both this fn and `list_workspaces`; only the
// sibling went on to resolve the account. `list_workspace_screens` answered
// for a DEACTIVATED member and for a store the caller has no relationship
// with, so the pair disagreed about whether the caller existed and what they
// could reach. These two cases pin the halves back together.

/// Seed one screen row for `store-pos` in `store_id`, so a permitted call has
/// something to return and a refusal is distinguishable from an empty table.
fn seed_screens(tb: &TestBridge, store_id: &str) {
    let conn = tb.db_manager().open_store(store_id).unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO workspace_type_screens (type_key, screen_key, sort_order) \
         VALUES ('store-pos', 'pos', 0)",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn list_workspace_screens_refuses_a_deactivated_account() {
    let tb = picker_state(|_| {});
    seed_screens(&tb, "store-a");
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    // The owner is live, so the ticket works...
    let live = list_workspace_screens(
        &tb.ctx(),
        crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300),
        "store-pos".into(),
        "store-a".into(),
    )
    .await
    .expect("a live account with store access may list screens");
    assert!(!live.is_empty());

    // ...then deactivated. The signature is unchanged and still valid, so only
    // a real account check can refuse this.
    {
        let db = tb.ctx().lock_global().await;
        Store::new(&db)
            .update_user("user-owner", "owner", "Owner", "role-owner", false)
            .unwrap();
    }
    let denied = list_workspace_screens(
        &tb.ctx(),
        crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300),
        "store-pos".into(),
        "store-a".into(),
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "a deactivated account must not list screens: {denied:?}"
    );
}

#[tokio::test]
async fn list_workspace_screens_refuses_a_store_outside_the_callers_access() {
    // The cashier carries `user_location_access` rows naming store-a only, so
    // store-b is out of reach — the same fail-closed rule the session path
    // applies. A ticket alone used to answer for either store.
    let tb = picker_state(|conn| {
        // `location_id` is a real FK, so the locations row must exist first.
        conn.execute_batch(
            "INSERT INTO locations (id, name, address, currency, timezone) \
                  VALUES ('store-a', 'Store A', '', 'USD', 'UTC');
             INSERT INTO user_location_access (user_id, location_id, access_level) \
                  VALUES ('user-cashier', 'store-a', 'operator');",
        )
        .unwrap();
    });
    seed_screens(&tb, "store-a");
    seed_screens(&tb, "store-b");
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = || crate::picker::sign_picker_ticket(&secret, "user-cashier", now + 300);

    list_workspace_screens(&tb.ctx(), ticket(), "store-pos".into(), "store-a".into())
        .await
        .expect("store-a is in the caller's access set");

    let denied =
        list_workspace_screens(&tb.ctx(), ticket(), "store-pos".into(), "store-b".into()).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "store-b is outside the caller's access: {denied:?}"
    );
}

#[tokio::test]
async fn list_workspaces_refuses_a_store_outside_the_callers_access() {
    // Gate-debt batch 2: the screens sibling refuses a store outside the
    // caller's `user_location_access` set, but the instance listing itself
    // only assignment-filtered — a caller with access rows for store-a and
    // no assignment could enumerate store-b instances (and trigger the
    // read-repair write into store-b) with a picker ticket.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name, address, currency, timezone) \
                  VALUES ('store-a', 'Store A', '', 'USD', 'UTC');
             INSERT INTO user_location_access (user_id, location_id, access_level) \
                  VALUES ('user-owner', 'store-a', 'operator');",
        )
        .unwrap();
    });
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = || crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300);

    let allowed = list_workspaces(&tb.ctx(), ticket(), "store-a".into())
        .await
        .expect("store-a is in the caller's access set");
    assert!(!allowed.is_empty(), "owner sees store-a instances");

    let denied = list_workspaces(&tb.ctx(), ticket(), "store-b".into()).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "store-b is outside the caller's access: {denied:?}"
    );
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_refuses_a_store_outside_the_callers_access() {
    // Session twin of the ticket case above: the doc claimed the named
    // store's access was enforced, but only the assignment filter ran.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name, address, currency, timezone) \
                  VALUES ('store-a', 'Store A', '', 'USD', 'UTC');
             INSERT INTO user_location_access (user_id, location_id, access_level) \
                  VALUES ('user-owner', 'store-a', 'operator');",
        )
        .unwrap();
    });
    tb.sessions().write().unwrap().insert(
        "owner-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    if seeded_row_loads() {
        let allowed = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into())
            .await
            .expect("store-a is in the caller's access set");
        assert!(!allowed.is_empty(), "owner sees store-a instances");
    }
    let denied = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-b".into()).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "store-b is outside the caller's access: {denied:?}"
    );
}

// ── Scoped-sessions follow-up: post-login listings ────────────────────
//
// TDD red: a scoped member must not be able to switch into an
// out-of-scope workspace type or store AFTER login. `list_workspaces_scoped`
// and `list_workspaces_for_store_scoped` must scope-filter through the
// user's assignment (ADR #35 D5 / spec 0048), mirroring the picker.
// `restaurant-pos` is used as the out-of-scope type because the Free tier
// allows it (so tier entitlement filtering cannot hide it — only the
// assignment can).

fn mint_session(tb: &TestBridge, token: &str, user: &str, role: &str, store: &str) {
    tb.sessions().write().unwrap().insert(
        token.into(),
        kasirmu_core::session::SessionContext::new(
            user.into(),
            role.into(),
            "terminal-1".into(),
            store.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn scoped_assignment_filters_session_workspace_listing() {
    // A second store-a instance of a type the Free tier ALLOWS
    // (restaurant-pos) so only the assignment scope can hide it. Owner
    // scoped to workspace type `store-pos` only — the assignment lives on
    // the global DB and is seeded BEFORE with_conn; the instance is added
    // to the store DB after the bridge is built.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance(
                "ws-a-rest",
                "restaurant-pos",
                "store-a",
                "Restaurant",
                "",
                None,
            )
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let listed = list_workspaces_scoped(&tb.ctx(), "owner-token").await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the command succeeds below in both and
    // the assignment filter is consulted in both. This arm is reached only when
    // the row exists but does not verify - then the command fails first and the
    // filter is never reached.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.iter().any(|d| d.type_key == "store-pos"),
        "in-scope workspace type must list, got {rows:?}"
    );
    assert!(
        rows.iter().all(|d| d.type_key != "restaurant-pos"),
        "out-of-scope workspace type must be hidden after login, got {rows:?}"
    );
}

#[tokio::test]
async fn get_workspace_instance_scoped_refuses_out_of_scope_and_cross_store_rows() {
    // The single-instance read must apply the same two scope rules its
    // listing siblings do: the row must belong to the SESSION store (a
    // store DB file can carry another location's rows, which is why every
    // listing filters on location_id) and must sit inside the caller's
    // assignment scope. Before this pin the door fetched by id alone, so a
    // scoped member could read an out-of-scope type, and any session could
    // read a cross-store row that happened to live in its store file.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_workspace_instance(
                "ws-a-rest",
                "restaurant-pos",
                "store-a",
                "Restaurant",
                "",
                None,
            )
            .unwrap();
        store
            .create_location_profile(&make_profile("store-b", "store-b"))
            .unwrap();
        store
            .create_workspace_instance("ws-b-row", "store-pos", "store-b", "POS B", "", None)
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    let in_scope = get_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into())
        .await
        .unwrap();
    assert_eq!(in_scope.instance_id, "ws-a-1");
    assert!(
        matches!(
            get_workspace_instance_scoped(&ctx, "owner-token", "ws-a-rest".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "out-of-scope workspace type must refuse through the get door"
    );
    assert!(
        matches!(
            get_workspace_instance_scoped(&ctx, "owner-token", "ws-b-row".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "a row belonging to another store must refuse through the get door"
    );
    assert!(matches!(
        get_workspace_instance_scoped(&ctx, "bad-token", "ws-a-1".into()).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn scoped_assignment_branch_dimension_denies_out_of_scope_store_for_session() {
    // Owner scoped to branch store-a only — store-b is out of scope, so
    // the terminal-management listing of store-b must yield nothing
    // (fail closed, same as the picker). Global DB seeded before with_conn.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let in_scope =
        list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into()).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the branch dimension answers below in
    // both and both halves of this case are asserted. This arm is reached only
    // when the row exists but does not verify - then BOTH legs are refused,
    // in-scope store first, and neither the "lists" nor the "denies" half is
    // reachable.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, in_scope, "free").await;
        return;
    }
    let in_scope = in_scope.unwrap();
    assert!(in_scope.iter().any(|d| d.instance_id == "ws-a-1"));

    let out_of_scope = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-b".into())
        .await
        .unwrap();
    assert!(
        out_of_scope.is_empty(),
        "branch out of scope must deny the whole store listing, got {out_of_scope:?}"
    );
}

#[tokio::test]
async fn scoped_assignment_workspace_dimension_filters_for_store_listing() {
    // Same Free-tier-allowed out-of-scope type as the session listing test.
    // Owner scoped to workspace type `store-pos` only — the assignment lives
    // on the global DB and is seeded BEFORE with_conn; the instance is added
    // to the store DB after the bridge is built.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance(
                "ws-a-rest",
                "restaurant-pos",
                "store-a",
                "Restaurant",
                "",
                None,
            )
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into()).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the list below exists in both and the
    // filter runs in both. This arm is reached only when the row exists but does
    // not verify - then the filter has no list.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.iter().any(|d| d.type_key == "store-pos"),
        "in-scope workspace type must list, got {rows:?}"
    );
    assert!(
        rows.iter().all(|d| d.type_key != "restaurant-pos"),
        "out-of-scope workspace type must be hidden, got {rows:?}"
    );
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_filters_by_tier_entitlement() {
    let tb = picker_state(|_| {});
    // Add a kds instance to store-a. The Free tier (default subscription)
    // does NOT allow kds — only store-pos, restaurant-pos, admin.
    // The scoped listing must filter it out.
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance("ws-a-kds", "kds", "store-a", "KDS", "", None)
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into()).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the list below exists in both and the
    // filter runs in both. This arm is reached only when the row exists but does
    // not verify - then the filter has no list.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    // store-pos (ws-a-1) is allowed by the Free tier → must be present.
    assert!(
        rows.iter().any(|d| d.type_key == "store-pos"),
        "Free tier must still list store-pos, got {rows:?}"
    );
    // kds is NOT allowed by the Free tier → must be filtered out.
    assert!(
        rows.iter().all(|d| d.type_key != "kds"),
        "Free tier must not list kds, got {rows:?}"
    );
}

#[tokio::test]
async fn picker_and_get_instance_apply_tier_entitlement_like_scoped_listings() {
    // Parity: list_workspaces_scoped / list_workspaces_for_store_scoped
    // filter by subscription entitlement (a Free session must not enumerate
    // kds), but the pre-session picker listed every type the role could
    // reach and the get-by-id door returned any in-scope row. Entry was
    // still denied later by create_session, so this leaked unentitled
    // instance names/types and offered a pick that could only fail.
    let tb = picker_state(|_| {});
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance("ws-a-kds", "kds", "store-a", "KDS", "", None)
            .unwrap();
    }
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300);
    let listed = list_workspaces(&tb.ctx(), ticket, "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.iter().any(|d| d.type_key == "store-pos"),
        "Free tier must still list store-pos in the picker, got {rows:?}"
    );
    assert!(
        rows.iter().all(|d| d.type_key != "kds"),
        "Free tier must not list kds in the picker, got {rows:?}"
    );
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    assert!(
        matches!(
            get_workspace_instance_scoped(&tb.ctx(), "owner-token", "ws-a-kds".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "unentitled type must refuse through the get door"
    );
    assert_eq!(
        get_workspace_instance_scoped(&tb.ctx(), "owner-token", "ws-a-1".into())
            .await
            .unwrap()
            .instance_id,
        "ws-a-1"
    );
}

#[tokio::test]
async fn list_all_workspaces_scoped_catalogue_is_not_entitlement_filtered() {
    // Justified catalogue, not an instance leak (contrast
    // picker_and_get_instance_apply_tier_entitlement_like_scoped_listings):
    // a Free session's staff screens still need the kds/warehouse type
    // names for the assignment name map and editor -- including scopes
    // assigned before a downgrade or ahead of an upgrade, which
    // set_assignment accepts without an entitlement check. The same
    // catalogue ships as the UI fallback list, and no instance row,
    // store, or assignment is disclosed here. Entitlement bites on the
    // instance doors and at session entry, not on naming the types.
    let tb = picker_state(|_| {});
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let types = list_all_workspaces_scoped(&tb.ctx(), "owner-token")
        .await
        .unwrap();
    for key in ["store-pos", "kds", "warehouse"] {
        assert!(
            types.iter().any(|t| t.key == key),
            "Free-tier catalogue must still name {key}, got {types:?}"
        );
    }
    assert!(matches!(
        list_all_workspaces_scoped(&tb.ctx(), "bad-token").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn list_workspaces_scoped_rejects_tampered_subscription_signature() {
    // Parity with create_session (round 6) and every other subscription-
    // trusting command: the tenant_subscription row's RSA signature must
    // be verified before its tier/allowed-types are honored. A tampered
    // row (forged pro tier + kds, invalid signature) must fail closed.
    // Tamper the subscription before minting the session (global DB seeded
    // before with_conn).
    let tb = picker_state(|conn| {
        conn.execute(
            "UPDATE tenant_subscription
             SET tier_key = 'pro',
                 allowed_types_json = '[\"store-pos\",\"restaurant-pos\",\"admin\",\"kds\"]',
                 signature = 'TAMPERED_SIGNATURE'
             WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let result = list_workspaces_scoped(&tb.ctx(), "owner-token").await;
    let err = result.expect_err("tampered subscription must fail the scoped listing");
    match err {
        BridgeError::Invalid(msg) => {
            assert!(
                msg.contains("signature") || msg.contains("subscription"),
                "error must name the signature gate, got: {msg}"
            );
        }
        BridgeError::Core { .. } => {}
        other => panic!("expected BridgeError::Invalid/Core, got {other:?}"),
    }
}

// ── §J B1: remediation target resolution ─────────────────────────────

/// Seed one location row so "known store" has a referent. Written out rather
/// than relying on whatever `fresh_db` seeds, so a future change to the default
/// location cannot quietly flip these assertions.
fn conn_with_location(id: &str) -> rusqlite::Connection {
    let conn = crate::testing::temp_conn();
    conn.execute(
        "INSERT OR IGNORE INTO locations (id, name) VALUES (?1, 'Seeded Store')",
        rusqlite::params![id],
    )
    .unwrap();
    conn
}

#[test]
fn remediation_target_without_an_id_keeps_the_session_store() {
    // The historical behaviour, and the reason the signature change is
    // backward compatible: omitting the argument resolves to the caller's own
    // store and needs no `locations` lookup at all.
    let conn = conn_with_location("store-1");
    let got = remediation_target(&conn, "store-9", None).unwrap();
    assert_eq!(got, "store-9");
}

#[test]
fn remediation_target_accepts_a_location_that_exists() {
    let conn = conn_with_location("store-1");
    let got = remediation_target(&conn, "store-9", Some("store-1".into())).unwrap();
    assert_eq!(got, "store-1");
}

#[test]
fn remediation_target_refuses_a_store_that_is_not_a_location() {
    // The whole point of the check: without it, an invented id reaches
    // `open_store`, which CREATES the missing database, and the command returns
    // a clean 0 — a quota repair that reports success having done nothing
    // anywhere.
    let conn = conn_with_location("store-1");
    let err = remediation_target(&conn, "store-9", Some("store-does-not-exist".into()))
        .expect_err("unknown store must be refused");
    match err {
        BridgeError::Invalid(msg) => assert!(msg.contains("unknown store"), "got: {msg}"),
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

#[test]
fn remediation_target_refuses_a_blank_id_instead_of_defaulting() {
    // A blank string is not "unspecified". Treated as unspecified it would
    // silently act on the caller's store while the UI believed it was acting on
    // the store named in the request; treated literally it would name a
    // database file with an empty id.
    let conn = conn_with_location("store-1");
    let err = remediation_target(&conn, "store-9", Some("   ".into()))
        .expect_err("blank store_id must be refused");
    match err {
        BridgeError::Invalid(msg) => {
            assert!(msg.contains("must not be blank"), "got: {msg}");
        }
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

#[test]
fn remediation_target_trims_so_padding_cannot_mint_a_second_store() {
    // " store-1 " must resolve to exactly store-1. Passed through untrimmed it
    // would open a different database path that merely looks like the same one,
    // and get_location_profile would then reject a store the owner can see.
    let conn = conn_with_location("store-1");
    let got = remediation_target(&conn, "store-9", Some("  store-1  ".into())).unwrap();
    assert_eq!(got, "store-1");
}

// ── Device-binding read failure on the boot path ───────────────────────

/// Seed one terminal bound to `store-a`/`ws-a-1`, then force ONLY the binding
/// read to fail. The baseline already seeds the primary store `default`.
///
/// `get_terminal_binding` selects `bound_location_id, bound_instance_id,
/// binding_signature`; `get_terminal_by_device_id` does not read
/// `binding_signature`, so dropping that column makes exactly the inner
/// read error while the outer read still succeeds.
fn binding_read_is_corrupt() -> TestBridge {
    picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-a', 'Store A', '', '', 'USD', 'UTC', 0,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        let store = Store::new(conn);
        let terminal = kasirmu_core::Terminal::new("Tablet-1", "tablet-1");
        store.create_terminal(&terminal).unwrap();
        store
            .update_terminal_binding(&terminal.id, "store-a", "ws-a-1", "deadbeef")
            .unwrap();
        conn.execute_batch("ALTER TABLE terminals DROP COLUMN binding_signature;")
            .unwrap();
    })
}

/// A device-binding read error must NOT be read as "this terminal is
/// unbound". `resolve_boot_store` used `.ok().flatten()` on
/// `get_terminal_binding`, so an errored read collapsed into the same `None`
/// as a genuinely unbound terminal and the device silently booted into the
/// PRIMARY store — unpinning a bound terminal from its assigned store and
/// instance. The sibling read in the same expression,
/// `get_terminal_by_device_id`, propagates with `?`; only `Ok(None)` means
/// "unbound".
#[tokio::test]
async fn resolve_boot_store_refuses_when_the_binding_read_errors() {
    let tb = binding_read_is_corrupt();

    let result = resolve_boot_store(&tb.ctx(), Some("tablet-1".into())).await;

    // RED: the errored read read as "unbound" → Ok(is_bound=false, primary
    // store). GREEN: the read failure refuses the boot.
    assert!(
        result.is_err(),
        "a binding read failure must refuse, not silently unpin the terminal: {result:?}"
    );
}

/// The documented unbound path survives: a terminal whose binding row exists
/// but carries no binding at all is genuinely unbound, so it still resolves
/// to the primary store rather than erroring.
#[tokio::test]
async fn resolve_boot_store_falls_back_to_primary_when_no_binding_exists() {
    let tb = picker_state(|conn| {
        Store::new(conn)
            .create_terminal(&kasirmu_core::Terminal::new("Tablet-2", "tablet-2"))
            .unwrap();
    });

    let resolution = resolve_boot_store(&tb.ctx(), Some("tablet-2".into()))
        .await
        .expect("an unbound terminal is not an error");
    assert!(!resolution.is_bound);
    assert_eq!(resolution.store_id, "default");
}

// ── Slice 18b: picker refusals, scoped screens, lifecycle, boot doors ──

fn s18b_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn s18b_ticket(tb: &TestBridge, user: &str, expiry: i64) -> String {
    crate::picker::sign_picker_ticket(&tb.ctx().picker_ticket_secret, user, expiry)
}

fn s18b_sign(secret: &str, terminal: &str, store: &str, instance: &str) -> String {
    use hmac::Mac as _;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(terminal.as_bytes());
    mac.update(b":");
    mac.update(store.as_bytes());
    mac.update(b":");
    mac.update(instance.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

#[tokio::test]
async fn s18b_picker_doors_refuse_forged_expired_ghost_and_inactive_tickets() {
    let tb = picker_state(|_| {});
    seed_screens(&tb, "store-a");
    let now = s18b_now();
    let ctx = tb.ctx();

    // Control: a live ticket lists both the instances and the screens.
    let live = list_workspaces(
        &ctx,
        s18b_ticket(&tb, "user-owner", now + 300),
        "store-a".into(),
    )
    .await
    .unwrap();
    assert!(live.iter().any(|d| d.instance_id == "ws-a-1"), "{live:?}");
    assert!(
        !list_workspace_screens(
            &ctx,
            s18b_ticket(&tb, "user-owner", now + 300),
            "store-pos".into(),
            "store-a".into(),
        )
        .await
        .unwrap()
        .is_empty()
    );

    // Forged signature, expired-but-validly-signed, and a ticket naming a
    // user the global DB does not know: all uniform PermissionDenied on
    // BOTH picker doors, never an empty list that looks like "no access".
    for ticket in [
        format!("user-owner.{}.{}", now + 300, "00".repeat(32)),
        s18b_ticket(&tb, "user-owner", now - 1),
        s18b_ticket(&tb, "user-ghost", now + 300),
        "not-a-ticket".to_string(),
    ] {
        let listed = list_workspaces(&ctx, ticket.clone(), "store-a".into()).await;
        assert!(
            matches!(listed, Err(BridgeError::PermissionDenied(_))),
            "picker listing must refuse {ticket:?}: {listed:?}"
        );
        let screens =
            list_workspace_screens(&ctx, ticket, "store-pos".into(), "store-a".into()).await;
        assert!(
            matches!(screens, Err(BridgeError::PermissionDenied(_))),
            "picker screens must refuse: {screens:?}"
        );
    }

    // Deactivation after minting revokes the picker listing too (the
    // screens sibling is pinned separately above in this file).
    {
        let db = ctx.lock_global().await;
        Store::new(&db)
            .update_user("user-owner", "owner", "Owner", "role-owner", false)
            .unwrap();
    }
    let denied = list_workspaces(
        &ctx,
        s18b_ticket(&tb, "user-owner", now + 300),
        "store-a".into(),
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "inactive account must not list picker workspaces: {denied:?}"
    );
}

#[tokio::test]
async fn s18b_picker_listing_scope_filters_out_of_scope_workspace_type() {
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance(
                "ws-a-rest",
                "restaurant-pos",
                "store-a",
                "Restaurant",
                "",
                None,
            )
            .unwrap();
    }
    let rows = list_workspaces(
        &tb.ctx(),
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "store-a".into(),
    )
    .await
    .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    assert!(
        rows.iter().all(|d| d.type_key != "restaurant-pos"),
        "picker must hide out-of-scope types: {rows:?}"
    );
}

#[tokio::test]
async fn s18b_picker_default_store_falls_back_to_primary_global_rows() {
    // The requested store is the literal "default" with an empty store DB
    // and no global rows under that id, while the PRIMARY location is a
    // different id holding the instances. The picker must re-read under
    // the primary id, return those rows, and persist the repair.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "DELETE FROM workspace_instances WHERE location_id = 'default';\
             UPDATE locations SET is_primary = 0 WHERE id = 'default';\
             INSERT INTO locations (id, name, is_primary) VALUES ('store-a', 'Store A', 1);\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    // Empty the default store DB its provisioning seeded, so the picker
    // takes the empty-list repair path at all.
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    let rows = list_workspaces(
        &tb.ctx(),
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "default".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "primary fallback rows: {rows:?}");
    assert_eq!(rows[0].instance_id, "ws-global-a");
    let cached: i64 = {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-a'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        cached, 1,
        "fallback repair must persist into the default store db"
    );
}

#[tokio::test]
async fn s18b_screens_scoped_maps_sort_order_and_refuses_bad_session() {
    let tb = picker_state(|_| {});
    seed_screens(&tb, "store-a"); // 'pos' at sort_order 0, ahead of seeded rows
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    let screens = list_workspace_screens_scoped(&ctx, "owner-token", "store-pos".into())
        .await
        .unwrap();
    assert_eq!(screens[0].screen_key, "pos");
    assert_eq!(screens[0].sort_order, 0);
    assert!(
        screens
            .windows(2)
            .all(|w| w[0].sort_order <= w[1].sort_order),
        "screens must arrive in sort order: {screens:?}"
    );
    assert!(
        screens
            .iter()
            .any(|s| s.screen_key == "sales" && s.sort_order == 1)
    );

    // An unknown type is an empty nav, not an error.
    assert!(
        list_workspace_screens_scoped(&ctx, "owner-token", "banana".into())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        list_workspace_screens_scoped(&ctx, "bad-token", "store-pos".into()).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn s18b_create_quota_update_archive_round_trip_preserves_fields() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    let ctx = tb.ctx();

    // A tier-disallowed type (kds on Free) refuses at the quota door and
    // creates nothing.
    let mut kds = slice5_create_req("ws-s18b-kds", "kds");
    kds.store_id = "store-pin".into();
    assert!(
        create_workspace_instance_scoped(&ctx, &update, kds)
            .await
            .is_err()
    );
    assert!(
        get_workspace_instance_scoped(&ctx, &update, "ws-s18b-kds".into())
            .await
            .is_err()
    );

    // Explicit purpose/description/colour round-trip through create + get.
    let mut req = slice5_create_req("ws-s18b", "store-pos");
    req.purpose_key = Some("checkout".into());
    req.description = Some("Front till".into());
    req.colour = Some("#123456".into());
    let created = create_workspace_instance_scoped(&ctx, &update, req)
        .await
        .unwrap();
    assert_eq!(created.instance_id, "ws-s18b");
    assert_eq!(created.type_key, "store-pos");
    assert_eq!(created.store_id, "store-pin");
    assert_eq!(created.purpose_key, "checkout");
    assert_eq!(created.colour.as_deref(), Some("#123456"));
    assert!(!created.is_default);

    // Update renames and re-colours; the stored description follows too.
    update_workspace_instance_scoped(
        &ctx,
        &update,
        "ws-s18b".into(),
        "Renamed Till".into(),
        Some("Back till".into()),
        Some("#abcdef".into()),
    )
    .await
    .unwrap();
    let fetched = get_workspace_instance_scoped(&ctx, &read, "ws-s18b".into())
        .await
        .unwrap();
    assert_eq!(fetched.name, "Renamed Till");
    assert_eq!(fetched.colour.as_deref(), Some("#abcdef"));
    assert_eq!(
        fetched.purpose_key, "checkout",
        "update must not reset purpose"
    );
    let stored_desc: String = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT description FROM workspace_instances WHERE id = 'ws-s18b'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(stored_desc, "Back till");

    // The type catalogue is a staff:read door: read lists store-pos, the
    // update-only token is refused.
    let types = list_all_workspaces_scoped(&ctx, &read).await.unwrap();
    assert!(types.iter().any(|t| t.key == "store-pos"), "{types:?}");
    assert!(matches!(
        list_all_workspaces_scoped(&ctx, &update).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Archive removes it from the get door.
    archive_workspace_instance_scoped(&ctx, &update, "ws-s18b".into())
        .await
        .unwrap();
    assert!(
        get_workspace_instance_scoped(&ctx, &read, "ws-s18b".into())
            .await
            .is_err(),
        "archived instance must not resolve through the get door"
    );
}

#[tokio::test]
async fn s18b_membership_default_flag_and_empty_set_clears() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(
        &tb,
        &[
            ("user-pin-staff:update", "role-pin-staff:update"),
            ("user-pin-staff:read", "role-pin-staff:read"),
        ],
    )
    .await;
    let ctx = tb.ctx();
    let me = "user-pin-staff:update";
    create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s18b-m", "store-pos"))
        .await
        .unwrap();

    set_user_workspace_instances_scoped(
        &ctx,
        &update,
        me.into(),
        vec!["ws-s18b-m".into()],
        Some("ws-s18b-m".into()),
    )
    .await
    .unwrap();
    assert!(
        get_workspace_instance_scoped(&ctx, &update, "ws-s18b-m".into())
            .await
            .unwrap()
            .is_default,
        "the assigned default must surface as is_default for that user"
    );

    // An empty replacement set clears the membership (and the default).
    set_user_workspace_instances_scoped(&ctx, &update, me.into(), vec![], None)
        .await
        .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, me.into())
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
    assert!(
        !get_workspace_instance_scoped(&ctx, &update, "ws-s18b-m".into())
            .await
            .unwrap()
            .is_default
    );
    // Reading membership for a user with no rows is empty, not an error.
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, "user-nobody".into())
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn s18b_missing_subscription_refuses_writes_but_listings_bootstrap_free() {
    // Write/remediation doors require the tenant row: absent is Internal,
    // never a silent Free-tier write.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let ctx = tb.ctx();
    for result in [
        create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s18b", "store-pos"))
            .await
            .map(|_| ()),
        recover_workspace_instances_scoped(&ctx, &switch, None)
            .await
            .map(|_| ()),
        suspend_surplus_workspace_instances_scoped(&ctx, &switch, None)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(BridgeError::Internal(_))),
            "missing subscription must refuse as Internal: {result:?}"
        );
    }

    // The two listings instead bootstrap Free and still answer.
    let tb = picker_state(|conn| {
        conn.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let rows = list_workspaces_scoped(&tb.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    let rows = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into())
        .await
        .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
}

#[test]
fn s18b_verify_binding_hmac_accepts_only_the_exact_signed_tuple() {
    let sig = s18b_sign("s18b-secret", "term-1", "store-a", "ws-a-1");
    assert!(verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-a",
        "ws-a-1",
        &sig
    ));
    // Any field substitution, a different secret, malformed hex, and a
    // truncated signature all refuse.
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-2",
        "store-a",
        "ws-a-1",
        &sig
    ));
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-b",
        "ws-a-1",
        &sig
    ));
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-a",
        "ws-a-2",
        &sig
    ));
    assert!(!verify_binding_hmac(
        "other-secret",
        "term-1",
        "store-a",
        "ws-a-1",
        &sig
    ));
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-a",
        "ws-a-1",
        "zz"
    ));
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-a",
        "ws-a-1",
        &sig[..32]
    ));
    assert!(!verify_binding_hmac(
        "s18b-secret",
        "term-1",
        "store-a",
        "ws-a-1",
        ""
    ));
}

fn s18b_dto() -> WorkspaceDto {
    WorkspaceDto {
        instance_id: "ws-repair".into(),
        type_key: "store-pos".into(),
        store_id: "store-a".into(),
        store_name: "Store A".into(),
        purpose_key: "general".into(),
        name: "POS".into(),
        description: "till".into(),
        icon: "store".into(),
        layout_mode: "fullscreen".into(),
        colour: None,
        is_default: false,
    }
}

#[test]
fn s18b_repair_handles_legacy_schema_poisoned_lock_and_broken_db() {
    // Legacy (pre-rename) schema: store_profiles + store_id column.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE store_profiles (id TEXT PRIMARY KEY, name TEXT);\
         CREATE TABLE workspace_instances (id TEXT PRIMARY KEY, type_key TEXT, \
            store_id TEXT, name TEXT, description TEXT, status TEXT);",
    )
    .unwrap();
    assert!(table_exists(&conn, "store_profiles"));
    assert!(!table_exists(&conn, "locations"));
    let arc = std::sync::Arc::new(std::sync::Mutex::new(conn));
    repair_store_db_from_global_rows(&arc, &[s18b_dto()]);
    repair_store_db_from_global_rows(&arc, &[s18b_dto()]); // idempotent
    {
        let db = arc.lock().unwrap();
        let n: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-repair'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "legacy repair must persist exactly one row");
        let parent: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM store_profiles WHERE id = 'store-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(parent, 1);
    }

    // A DB with neither schema: both inserts fail and are reported, not
    // panicked on.
    let broken = std::sync::Arc::new(std::sync::Mutex::new(
        rusqlite::Connection::open_in_memory().unwrap(),
    ));
    repair_store_db_from_global_rows(&broken, &[s18b_dto()]);
    repair_store_db_from_global_rows(&broken, &[]);

    // A poisoned store lock skips the repair instead of panicking.
    let poisoned = std::sync::Arc::new(std::sync::Mutex::new(
        rusqlite::Connection::open_in_memory().unwrap(),
    ));
    let clone = poisoned.clone();
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the repair lock");
    })
    .join();
    repair_store_db_from_global_rows(&poisoned, &[s18b_dto()]);
}

/// A terminal bound (validly signed) to an instance that no longer exists
/// in the bound store, plus the primary store the fallback must name.
fn s18b_bound_to_ghost() -> TestBridge {
    picker_state(|conn| {
        conn.execute_batch("INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');")
            .unwrap();
        let store = Store::new(conn);
        let terminal = kasirmu_core::Terminal::new("Tablet-S18B", "tablet-s18b");
        store.create_terminal(&terminal).unwrap();
        let sig = s18b_sign("s18b-secret", &terminal.id, "store-a", "ws-ghost");
        store
            .update_terminal_binding(&terminal.id, "store-a", "ws-ghost", &sig)
            .unwrap();
        // A second terminal bound to a LIVE instance, so the no-secret
        // case is distinguishable from the gone-instance fallback.
        let live = kasirmu_core::Terminal::new("Tablet-S18B-Live", "tablet-s18b-live");
        store.create_terminal(&live).unwrap();
        let sig = s18b_sign("s18b-secret", &live.id, "store-a", "ws-a-1");
        store
            .update_terminal_binding(&live.id, "store-a", "ws-a-1", &sig)
            .unwrap();
    })
}

fn s18b_keyring(secret: Option<&str>) {
    use kasirmu_security::Keyring as _;
    let keyring = kasirmu_security::InMemoryKeyring::new();
    if let Some(secret) = secret {
        keyring
            .set_secret(DEVICE_BINDING_KEYRING_NAME, secret)
            .unwrap();
    }
    crate::terminals::set_test_binding_keyring(Box::new(keyring));
}

#[tokio::test]
async fn s18b_boot_unknown_device_no_secret_and_gone_instance_fall_back() {
    // Unknown device: no terminal row at all -> primary, unbound.
    let tb = picker_state(|_| {});
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-unknown".into()))
        .await
        .unwrap();
    assert!(!res.is_bound);
    assert_eq!(res.store_id, "default");
    assert_eq!(res.instance_id, None);

    let tb = s18b_bound_to_ghost();
    // No secret in the keyring: the signature cannot verify, so the
    // binding is not honored.
    s18b_keyring(None);
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b-live".into()))
        .await
        .unwrap();
    assert!(!res.is_bound, "no secret must not boot bound: {res:?}");
    assert_eq!(res.store_id, "default");

    // Valid signature but the bound instance is gone from the bound
    // store: documented primary fallback, not an error and not bound.
    s18b_keyring(Some("s18b-secret"));
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b".into()))
        .await
        .unwrap();
    assert!(!res.is_bound, "gone instance must not boot bound: {res:?}");
    assert_eq!(res.store_id, "default");
    assert_eq!(res.instance_id, None);
}

struct S18bUnreadableKeyring;

impl kasirmu_security::Keyring for S18bUnreadableKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "locked".into(),
        ))
    }
    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "locked".into(),
        ))
    }
    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "locked".into(),
        ))
    }
}

#[tokio::test]
async fn s18b_boot_unreadable_keyring_and_missing_primary_refuse() {
    // An unreadable keyring is an Internal refusal, not a silent unpin.
    let tb = s18b_bound_to_ghost();
    crate::terminals::set_test_binding_keyring(Box::new(S18bUnreadableKeyring));
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b".into())).await;
    assert!(
        matches!(res, Err(BridgeError::Internal(_))),
        "unreadable keyring must refuse: {res:?}"
    );

    // No primary location at all: the fallback has nowhere to land.
    let tb = picker_state(|conn| {
        conn.execute("UPDATE locations SET is_primary = 0", [])
            .unwrap();
    });
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-unknown".into())).await;
    assert!(
        matches!(res, Err(BridgeError::Internal(_))),
        "missing primary must refuse: {res:?}"
    );
}

// ── Slice 5: membership / role / archive / recover / suspend refusals ──

fn slice5_create_req(id: &str, type_key: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: type_key.into(),
        store_id: "store-pin".into(),
        name: "Slice Five POS".into(),
        purpose_key: None,
        description: None,
        colour: None,
    }
}

fn slice5_seed_store_pin_location(tb: &TestBridge) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    Store::new(&db)
        .create_location_profile(&make_profile("store-pin", "store-pin"))
        .unwrap();
}

/// Seed org-wide assignments for the named pin users: membership
/// doors staff-reach-check their target, and a pin user with no
/// assignment row is refused fail-closed — the org-wide row is the
/// shape the backfill migration gives every real user.
async fn slice5_seed_org_assignments(tb: &TestBridge, users: &[(&str, &str)]) {
    let global = tb.ctx().lock_global().await;
    let store = Store::new(&global);
    for (user, role) in users {
        store
            .set_assignment(
                user,
                role,
                &AssignmentSpec {
                    scope_mode: ScopeMode::Global,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
}

#[tokio::test]
async fn slice5_read_only_token_refuses_every_workspace_write() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(&tb, &[("user-pin-staff:read", "role-pin-staff:read")]).await;
    let ctx = tb.ctx();

    // Reads the role does grant still work (the control).
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, "user-pin-staff-read".into())
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
    assert!(
        !list_all_workspaces_scoped(&ctx, &read)
            .await
            .unwrap()
            .is_empty()
    );
    // Unknown instance read refuses rather than inventing a DTO.
    assert!(
        get_workspace_instance_scoped(&ctx, &read, "ws-ghost".into())
            .await
            .is_err()
    );

    for denied in [
        create_workspace_instance_scoped(&ctx, &read, slice5_create_req("ws-s5", "store-pos"))
            .await
            .map(|_| ()),
        update_workspace_instance_scoped(&ctx, &read, "ws-s5".into(), "Renamed".into(), None, None)
            .await,
        archive_workspace_instance_scoped(&ctx, &read, "ws-s5".into()).await,
        set_user_workspace_instances_scoped(
            &ctx,
            &read,
            "user-pin-staff-read".into(),
            vec!["ws-s5".into()],
            None,
        )
        .await,
        recover_workspace_instances_scoped(&ctx, &read, None)
            .await
            .map(|_| ()),
        suspend_surplus_workspace_instances_scoped(&ctx, &read, None)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "staff:read must not write workspaces: {denied:?}"
        );
    }
    // The denied create leaked nothing.
    assert!(
        get_workspace_instance_scoped(&ctx, &read, "ws-s5".into())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn slice5_staff_update_unknown_invalid_and_membership_refusals_preserve_state() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(
        &tb,
        &[
            ("user-pin-staff:update", "role-pin-staff:update"),
            ("user-pin-staff:read", "role-pin-staff:read"),
        ],
    )
    .await;
    let ctx = tb.ctx();
    let target_user = "user-pin-staff:update";

    // Unknown type and blank id refuse before anything is created.
    assert!(
        create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-bad", "banana"))
            .await
            .is_err()
    );
    assert!(
        create_workspace_instance_scoped(&ctx, &update, slice5_create_req("  ", "store-pos"))
            .await
            .is_err()
    );

    // Control: a valid create lands.
    let created =
        create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s5", "store-pos"))
            .await
            .unwrap();
    assert_eq!(created.instance_id, "ws-s5");

    // Duplicate id refuses and the original row is untouched.
    assert!(
        create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s5", "store-pos"))
            .await
            .is_err()
    );
    assert_eq!(
        get_workspace_instance_scoped(&ctx, &update, "ws-s5".into())
            .await
            .unwrap()
            .name,
        "Slice Five POS"
    );

    // Unknown update/archive and blank rename refuse.
    assert!(
        update_workspace_instance_scoped(&ctx, &update, "ws-ghost".into(), "X".into(), None, None)
            .await
            .is_err()
    );
    assert!(
        archive_workspace_instance_scoped(&ctx, &update, "ws-ghost".into())
            .await
            .is_err()
    );
    assert!(
        update_workspace_instance_scoped(&ctx, &update, "ws-s5".into(), "   ".into(), None, None)
            .await
            .is_err()
    );

    // Membership: valid assignment lands (duplicates dedupe).
    set_user_workspace_instances_scoped(
        &ctx,
        &update,
        target_user.into(),
        vec!["ws-s5".into(), "ws-s5".into()],
        Some("ws-s5".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, target_user.into())
            .await
            .unwrap(),
        vec!["ws-s5".to_string()]
    );

    // A ghost instance in the replacement set must refuse AND preserve the
    // existing assignment — not silently wipe it and report success.
    assert!(
        set_user_workspace_instances_scoped(
            &ctx,
            &update,
            target_user.into(),
            vec!["ws-ghost".into()],
            None,
        )
        .await
        .is_err(),
        "assigning a nonexistent instance must refuse"
    );
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, target_user.into())
            .await
            .unwrap(),
        vec!["ws-s5".to_string()],
        "the refused assignment must not wipe the prior membership"
    );

    // A default outside the assigned set refuses and preserves state.
    assert!(
        set_user_workspace_instances_scoped(
            &ctx,
            &update,
            target_user.into(),
            vec!["ws-s5".into()],
            Some("ws-other".into()),
        )
        .await
        .is_err()
    );
    // A ghost user refuses too.
    assert!(
        set_user_workspace_instances_scoped(
            &ctx,
            &update,
            "user-ghost".into(),
            vec!["ws-s5".into()],
            None,
        )
        .await
        .is_err(),
        "assigning membership to a nonexistent user must refuse"
    );

    // Archive control: the real instance archives.
    archive_workspace_instance_scoped(&ctx, &update, "ws-s5".into())
        .await
        .unwrap();
}

#[tokio::test]
async fn slice5_recover_and_suspend_refuse_unknown_or_blank_store() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    let ctx = tb.ctx();

    for target in [Some("no-such-store".to_string()), Some("   ".to_string())] {
        let recovered = recover_workspace_instances_scoped(&ctx, &switch, target.clone()).await;
        assert!(
            matches!(recovered, Err(BridgeError::Invalid(_))),
            "recover must refuse target {target:?}: {recovered:?}"
        );
        let suspended =
            suspend_surplus_workspace_instances_scoped(&ctx, &switch, target.clone()).await;
        assert!(
            matches!(suspended, Err(BridgeError::Invalid(_))),
            "suspend must refuse target {target:?}: {suspended:?}"
        );
    }

    // Controls: own store (None) and an existing named store both answer.
    assert_eq!(
        recover_workspace_instances_scoped(&ctx, &switch, None)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        suspend_surplus_workspace_instances_scoped(&ctx, &switch, None)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        recover_workspace_instances_scoped(&ctx, &switch, Some("default".into()))
            .await
            .unwrap(),
        0
    );

    // Bad session refuses before any remediation.
    assert!(matches!(
        recover_workspace_instances_scoped(&ctx, "bad-token", None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        suspend_surplus_workspace_instances_scoped(&ctx, "bad-token", None).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn create_workspace_instance_refuses_caller_store_other_than_session() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let mut req = slice5_create_req("ws-foreign-store", "store-pos");
    req.store_id = "store-other".into();
    let result = create_workspace_instance_scoped(&tb.ctx(), &update, req).await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "caller-supplied store_id must not label an instance outside the session store: {result:?}"
    );
}

#[tokio::test]
async fn recover_and_suspend_refuse_store_outside_assignment_branches() {
    let tb = picker_state(|conn| {
        let store = Store::new(conn);
        store
            .create_location_profile(&make_profile("store-b", "store-b"))
            .unwrap();
        store
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();
    for result in [
        recover_workspace_instances_scoped(&ctx, "owner-token", Some("store-b".into())).await,
        suspend_surplus_workspace_instances_scoped(&ctx, "owner-token", Some("store-b".into()))
            .await,
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "branch-scoped caller must not remediate another store: {result:?}"
        );
    }
}

// ── ws15: picker refusals, scoped CRUD boundaries, boot fallbacks ─────

fn ws15_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn ws15_ticket(tb: &TestBridge, user_id: &str, expires_at: i64) -> String {
    crate::picker::sign_picker_ticket(&tb.ctx().picker_ticket_secret, user_id, expires_at)
}

fn ws15_req(id: &str, type_key: &str, store_id: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: type_key.into(),
        store_id: store_id.into(),
        name: "Ws15 POS".into(),
        purpose_key: None,
        description: None,
        colour: None,
    }
}

fn ws15_store_instance_count(tb: &TestBridge, store_id: &str) -> i64 {
    let conn = tb.db_manager().open_store(store_id).unwrap();
    let db = conn.lock().unwrap();
    db.query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
        .unwrap()
}

fn ws15_instance_status(tb: &TestBridge, store_id: &str, instance_id: &str) -> String {
    let conn = tb.db_manager().open_store(store_id).unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT status FROM workspace_instances WHERE id = ?1",
        rusqlite::params![instance_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn ws15_picker_refuses_forged_expired_ghost_and_inactive_tickets() {
    let tb = picker_state(|conn| {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-inactive', 'inactive', 'hash', 'Inactive', 'role-owner', 0, \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    });
    let ctx = tb.ctx();
    let before = ws15_store_instance_count(&tb, "store-a");

    // Forged and expired tickets are refused identically by both picker
    // commands, before any store row is read or written.
    for ticket in [
        "not-a-ticket".to_string(),
        ws15_ticket(&tb, "user-owner", ws15_now() - 60),
    ] {
        let listed = list_workspaces(&ctx, ticket.clone(), "store-a".into()).await;
        assert!(
            matches!(listed, Err(BridgeError::PermissionDenied(_))),
            "forged/expired ticket must not list workspaces: {listed:?}"
        );
        let screens =
            list_workspace_screens(&ctx, ticket, "store-pos".into(), "store-a".into()).await;
        assert!(
            matches!(screens, Err(BridgeError::PermissionDenied(_))),
            "forged/expired ticket must not list screens: {screens:?}"
        );
    }

    // A correctly signed ticket for an account that no longer exists, and
    // one for a deactivated account, are both refused: the signature alone
    // is not the authority, the live global row is.
    for user in ["user-ghost", "user-inactive"] {
        let listed = list_workspaces(
            &ctx,
            ws15_ticket(&tb, user, ws15_now() + 300),
            "store-a".into(),
        )
        .await;
        assert!(
            matches!(listed, Err(BridgeError::PermissionDenied(_))),
            "{user} must not list workspaces: {listed:?}"
        );
        let screens = list_workspace_screens(
            &ctx,
            ws15_ticket(&tb, user, ws15_now() + 300),
            "store-pos".into(),
            "store-a".into(),
        )
        .await;
        assert!(
            matches!(screens, Err(BridgeError::PermissionDenied(_))),
            "{user} must not list screens: {screens:?}"
        );
    }
    assert_eq!(ws15_store_instance_count(&tb, "store-a"), before);

    // Control: the live owner's ticket still lists store-a, and only store-a.
    let rows = list_workspaces(
        &ctx,
        ws15_ticket(&tb, "user-owner", ws15_now() + 300),
        "store-a".into(),
    )
    .await
    .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    assert!(
        rows.iter().all(|d| d.store_id == "store-a"),
        "picker listing must not leak another store: {rows:?}"
    );
}

#[tokio::test]
async fn ws15_picker_scoped_assignment_filters_workspace_types() {
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance(
                "ws-a-rest",
                "restaurant-pos",
                "store-a",
                "Restaurant",
                "",
                None,
            )
            .unwrap();
    }
    let rows = list_workspaces(
        &tb.ctx(),
        ws15_ticket(&tb, "user-owner", ws15_now() + 300),
        "store-a".into(),
    )
    .await
    .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    assert!(
        rows.iter().all(|d| d.type_key != "restaurant-pos"),
        "out-of-scope type must be hidden in the picker: {rows:?}"
    );
}

#[tokio::test]
async fn ws15_picker_default_store_falls_back_to_primary_location_rows() {
    // The store DB for "default" is empty and the global DB holds no
    // "default" instances, but the primary location (store-a) has one.
    // The picker must surface (and repair in) the primary's rows rather
    // than showing an empty grid on a provisioned terminal.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "DELETE FROM workspace_instances WHERE location_id = 'default';\
             UPDATE locations SET is_primary = 0 WHERE id = 'default';\
             INSERT INTO locations (id, name, is_primary) VALUES ('store-a', 'Store A', 1);\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    let rows = list_workspaces(
        &tb.ctx(),
        ws15_ticket(&tb, "user-owner", ws15_now() + 300),
        "default".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].instance_id, "ws-global-a");
    assert_eq!(
        ws15_store_instance_count(&tb, "default"),
        1,
        "the primary fallback must persist through the repair, not only return rows"
    );
}

#[tokio::test]
async fn ws15_picker_empty_store_and_global_returns_empty_without_writing() {
    let tb = picker_state(|_| {});
    {
        let conn = tb.db_manager().open_store("store-b").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    // No global rows for store-b either, and store-b is not "default", so
    // there is no primary fallback to invent rows from.
    let rows = list_workspaces(
        &tb.ctx(),
        ws15_ticket(&tb, "user-owner", ws15_now() + 300),
        "store-b".into(),
    )
    .await
    .unwrap();
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(ws15_store_instance_count(&tb, "store-b"), 0);
}

#[tokio::test]
async fn ws15_scoped_listing_without_subscription_defaults_to_free() {
    let tb = picker_state(|conn| {
        conn.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_workspace_instance("ws-a-kds", "kds", "store-a", "KDS", "", None)
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    // No assignment row (legacy user) and no subscription row: the listing
    // passes through unfiltered by assignment but still honours the Free
    // tier entitlement, and never leaks store-b.
    let rows = list_workspaces_scoped(&tb.ctx(), "owner-token")
        .await
        .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    assert!(rows.iter().all(|d| d.type_key != "kds"), "{rows:?}");
    assert!(rows.iter().all(|d| d.store_id == "store-a"), "{rows:?}");

    // The explicitly-named-store sibling applies the same bootstrap.
    let rows = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into())
        .await
        .unwrap();
    assert!(rows.iter().any(|d| d.instance_id == "ws-a-1"), "{rows:?}");
    assert!(rows.iter().all(|d| d.type_key != "kds"), "{rows:?}");

    assert!(matches!(
        list_workspaces_scoped(&tb.ctx(), "bad-token").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn ws15_create_refuses_cross_store_request_without_writing() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    // The other store's location row exists inside the session store DB,
    // so only an explicit scope check can stop the row landing here
    // labelled as the other store (invisible to both stores' listings).
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_location_profile(&make_profile("store-other", "store-other"))
            .unwrap();
    }
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let ctx = tb.ctx();

    for target in ["store-other", "", "   "] {
        let denied =
            create_workspace_instance_scoped(&ctx, &update, ws15_req("ws-x", "store-pos", target))
                .await;
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "create for {target:?} from a store-pin session must refuse: {denied:?}"
        );
    }
    assert!(
        get_workspace_instance_scoped(&ctx, &update, "ws-x".into())
            .await
            .is_err(),
        "the refused cross-store create must not write a row"
    );
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 0);

    // Control: naming the session store itself still creates.
    let created =
        create_workspace_instance_scoped(&ctx, &update, ws15_req("ws-x", "store-pos", "store-pin"))
            .await
            .unwrap();
    assert_eq!(created.store_id, "store-pin");
}

#[tokio::test]
async fn ws15_create_quota_entitlement_and_field_round_trip() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let ctx = tb.ctx();

    // Free tier does not entitle kds: refused, nothing written.
    assert!(
        create_workspace_instance_scoped(&ctx, &update, ws15_req("ws-kds", "kds", "store-pin"))
            .await
            .is_err()
    );
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 0);

    // A valid create round-trips the optional fields.
    let mut req = ws15_req("ws-one", "store-pos", "store-pin");
    req.purpose_key = Some("checkout".into());
    req.description = Some("Front till".into());
    req.colour = Some("#3366ff".into());
    let created = create_workspace_instance_scoped(&ctx, &update, req)
        .await
        .unwrap();
    assert_eq!(created.purpose_key, "checkout");
    // The DTO surfaces the workspace TYPE description; the instance's own
    // description is stored on the row, checked directly below.
    assert_eq!(created.description, "Cashier terminal for retail");
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let stored: String = db
            .query_row(
                "SELECT description FROM workspace_instances WHERE id = 'ws-one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "Front till");
    }
    assert_eq!(created.colour.as_deref(), Some("#3366ff"));

    // Free tier allows one POS register per store: the second is refused
    // by quota and writes nothing.
    assert!(
        create_workspace_instance_scoped(
            &ctx,
            &update,
            ws15_req("ws-two", "store-pos", "store-pin")
        )
        .await
        .is_err(),
        "second register must exceed the Free quota"
    );
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 1);
}

#[tokio::test]
async fn ws15_create_refuses_missing_or_tampered_subscription() {
    // Missing row: create (unlike the listings) must not bootstrap Free.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let denied = create_workspace_instance_scoped(
        &tb.ctx(),
        &update,
        ws15_req("ws-one", "store-pos", "store-pin"),
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::Internal(_))),
        "missing subscription must refuse create: {denied:?}"
    );
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 0);

    // Tampered signature: refused before any write.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "UPDATE tenant_subscription SET signature = 'TAMPERED' WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    assert!(
        create_workspace_instance_scoped(
            &tb.ctx(),
            &update,
            ws15_req("ws-one", "store-pos", "store-pin")
        )
        .await
        .is_err(),
        "tampered subscription must refuse create"
    );
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 0);
}

#[tokio::test]
async fn ws15_update_instance_success_and_none_preserves_fields() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let ctx = tb.ctx();
    let mut req = ws15_req("ws-one", "store-pos", "store-pin");
    req.description = Some("Front till".into());
    req.colour = Some("#3366ff".into());
    create_workspace_instance_scoped(&ctx, &update, req)
        .await
        .unwrap();

    update_workspace_instance_scoped(
        &ctx,
        &update,
        "ws-one".into(),
        "Renamed Till".into(),
        Some("Back till".into()),
        Some("#ff6633".into()),
    )
    .await
    .unwrap();
    let dto = get_workspace_instance_scoped(&ctx, &update, "ws-one".into())
        .await
        .unwrap();
    assert_eq!(dto.name, "Renamed Till");
    // DTO description is the type description; the updated instance
    // description lives on the row.
    assert_eq!(dto.description, "Cashier terminal for retail");
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let stored: String = db
            .query_row(
                "SELECT description FROM workspace_instances WHERE id = 'ws-one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "Back till");
    }
    assert_eq!(dto.colour.as_deref(), Some("#ff6633"));
    // Immutable dimensions are untouched by the rename.
    assert_eq!(dto.type_key, "store-pos");
    assert_eq!(dto.store_id, "store-pin");

    // None description/colour preserves the stored values.
    update_workspace_instance_scoped(&ctx, &update, "ws-one".into(), "Till 2".into(), None, None)
        .await
        .unwrap();
    let dto = get_workspace_instance_scoped(&ctx, &update, "ws-one".into())
        .await
        .unwrap();
    assert_eq!(dto.name, "Till 2");
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let stored: String = db
            .query_row(
                "SELECT description FROM workspace_instances WHERE id = 'ws-one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored, "Back till",
            "None must preserve the stored description"
        );
    }
    assert_eq!(dto.colour.as_deref(), Some("#ff6633"));
}

#[tokio::test]
async fn ws15_screens_scoped_sorted_unknown_type_and_bad_token() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO workspace_type_screens (type_key, screen_key, sort_order) VALUES \
                ('store-pos', 'pos', 2), ('store-pos', 'history', 1), ('kds', 'queue', 0);",
        )
        .unwrap();
    }
    let read = tb.token_granting(permissions::STAFF_READ).await;
    let ctx = tb.ctx();

    let screens = list_workspace_screens_scoped(&ctx, &read, "store-pos".into())
        .await
        .unwrap();
    let keys: Vec<(&str, i32)> = screens
        .iter()
        .map(|s| (s.screen_key.as_str(), s.sort_order))
        .collect();
    // Seeded store-pos screens (sales/customers/loyalty/sales-history/
    // promotions) plus the two inserted rows, in sort_order order.
    assert_eq!(
        keys,
        vec![
            ("history", 1),
            ("sales", 1),
            ("customers", 2),
            ("pos", 2),
            ("loyalty", 3),
            ("sales-history", 4),
            ("promotions", 5),
        ]
    );

    // An unknown type is an empty list, not an error and not another
    // type's screens.
    assert!(
        list_workspace_screens_scoped(&ctx, &read, "banana".into())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        list_workspace_screens_scoped(&ctx, "bad-token", "store-pos".into()).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn ws15_read_gates_deny_a_write_only_token() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let ctx = tb.ctx();

    // STAFF_UPDATE does not imply STAFF_READ for these two reads.
    let denied =
        get_user_workspace_instances_scoped(&ctx, &update, "user-pin-staff:update".into()).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "{denied:?}"
    );
    let denied = list_all_workspaces_scoped(&ctx, &update).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "{denied:?}"
    );
    for denied in [
        get_user_workspace_instances_scoped(&ctx, "bad-token", "user-x".into())
            .await
            .map(|_| ()),
        list_all_workspaces_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::InvalidSession)),
            "{denied:?}"
        );
    }
}

#[tokio::test]
async fn ws15_membership_clear_empty_set_and_ghost_read() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(
        &tb,
        &[
            ("user-pin-staff:update", "role-pin-staff:update"),
            ("user-pin-staff:read", "role-pin-staff:read"),
        ],
    )
    .await;
    let ctx = tb.ctx();
    create_workspace_instance_scoped(&ctx, &update, ws15_req("ws-one", "store-pos", "store-pin"))
        .await
        .unwrap();
    let target = "user-pin-staff:update";

    set_user_workspace_instances_scoped(
        &ctx,
        &update,
        target.into(),
        vec!["ws-one".into()],
        Some("ws-one".into()),
    )
    .await
    .unwrap();
    // An empty replacement set with no default clears the assignment.
    set_user_workspace_instances_scoped(&ctx, &update, target.into(), vec![], None)
        .await
        .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, target.into())
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
    // A default with an empty set is outside the set: refused by name.
    let denied = set_user_workspace_instances_scoped(
        &ctx,
        &update,
        target.into(),
        vec![],
        Some("ws-one".into()),
    )
    .await;
    assert!(matches!(denied, Err(BridgeError::Invalid(_))), "{denied:?}");
    // Reading a ghost user's assignments is an empty list, not a leak or
    // an invented membership.
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, "user-ghost".into())
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn ws15_recover_and_suspend_refuse_missing_or_tampered_subscription() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    for denied in [
        recover_workspace_instances_scoped(&tb.ctx(), &switch, None).await,
        suspend_surplus_workspace_instances_scoped(&tb.ctx(), &switch, None).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::Internal(_))),
            "missing subscription must refuse remediation: {denied:?}"
        );
    }

    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "UPDATE tenant_subscription SET signature = 'TAMPERED' WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    assert!(
        recover_workspace_instances_scoped(&tb.ctx(), &switch, None)
            .await
            .is_err(),
        "tampered subscription must refuse recover"
    );
    assert!(
        suspend_surplus_workspace_instances_scoped(&tb.ctx(), &switch, None)
            .await
            .is_err(),
        "tampered subscription must refuse suspend"
    );
}

#[tokio::test]
async fn ws15_suspend_surplus_then_recover_counts_and_order() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    // Explicit target validation reads the GLOBAL locations table.
    {
        let db = tb.ctx().lock_global().await;
        db.execute(
            "INSERT INTO locations (id, name) VALUES ('store-pin', 'Pin Store')",
            [],
        )
        .unwrap();
    }
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        for (id, accessed) in [
            ("ws-old", "2026-01-01T00:00:00.000Z"),
            ("ws-mid", "2026-02-01T00:00:00.000Z"),
            ("ws-new", "2026-03-01T00:00:00.000Z"),
        ] {
            store
                .create_workspace_instance(id, "store-pos", "store-pin", id, "", None)
                .unwrap();
            db.execute(
                "UPDATE workspace_instances SET last_accessed_at = ?2 WHERE id = ?1",
                rusqlite::params![id, accessed],
            )
            .unwrap();
        }
    }
    let ctx = tb.ctx();

    // Free tier: one register. Suspending the surplus keeps the most
    // recently used and suspends the two older ones.
    assert_eq!(
        suspend_surplus_workspace_instances_scoped(&ctx, &switch, Some("store-pin".into()))
            .await
            .unwrap(),
        2
    );
    assert_eq!(ws15_instance_status(&tb, "store-pin", "ws-new"), "active");
    assert_eq!(
        ws15_instance_status(&tb, "store-pin", "ws-mid"),
        "quota_suspended"
    );
    assert_eq!(
        ws15_instance_status(&tb, "store-pin", "ws-old"),
        "quota_suspended"
    );

    // At the limit there is nothing to recover.
    assert_eq!(
        recover_workspace_instances_scoped(&ctx, &switch, None)
            .await
            .unwrap(),
        0
    );

    // Freeing the slot (archive the active register) lets recover restore
    // exactly one: the most recently used of the suspended pair.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET status = 'archived' WHERE id = 'ws-new'",
            [],
        )
        .unwrap();
    }
    assert_eq!(
        recover_workspace_instances_scoped(&ctx, &switch, Some("store-pin".into()))
            .await
            .unwrap(),
        1
    );
    assert_eq!(ws15_instance_status(&tb, "store-pin", "ws-mid"), "active");
    assert_eq!(
        ws15_instance_status(&tb, "store-pin", "ws-old"),
        "quota_suspended"
    );
}

fn ws15_dto(instance_id: &str, store_id: &str) -> WorkspaceDto {
    WorkspaceDto {
        instance_id: instance_id.into(),
        type_key: "store-pos".into(),
        store_id: store_id.into(),
        store_name: store_id.into(),
        purpose_key: "general".into(),
        name: "POS".into(),
        description: String::default(),
        icon: String::default(),
        layout_mode: String::default(),
        colour: None,
        is_default: false,
    }
}

#[test]
fn ws15_repair_writes_legacy_store_profiles_schema() {
    // A pre-rename store DB: no `locations`, instances keyed by store_id.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE store_profiles (id TEXT PRIMARY KEY, name TEXT NOT NULL);\
         CREATE TABLE workspace_instances (id TEXT PRIMARY KEY, type_key TEXT NOT NULL, \
             store_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, \
             status TEXT NOT NULL);",
    )
    .unwrap();
    let conn = std::sync::Arc::new(std::sync::Mutex::new(conn));
    repair_store_db_from_global_rows(&conn, &[ws15_dto("ws-legacy", "store-legacy")]);
    let db = conn.lock().unwrap();
    let profile: String = db
        .query_row(
            "SELECT name FROM store_profiles WHERE id = 'store-legacy'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(profile, "store-legacy");
    let (store_id, status): (String, String) = db
        .query_row(
            "SELECT store_id, status FROM workspace_instances WHERE id = 'ws-legacy'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(store_id, "store-legacy");
    assert_eq!(status, "active");
}

#[test]
fn ws15_repair_insert_failures_and_poisoned_lock_do_not_panic() {
    // Both inserts fail (extra NOT NULL columns the repair cannot fill):
    // the repair reports and writes nothing instead of panicking or
    // half-writing.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE locations (id TEXT PRIMARY KEY, name TEXT NOT NULL, extra TEXT NOT NULL);\
         CREATE TABLE workspace_instances (id TEXT PRIMARY KEY, type_key TEXT NOT NULL, \
             location_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, \
             status TEXT NOT NULL, extra TEXT NOT NULL);",
    )
    .unwrap();
    let conn = std::sync::Arc::new(std::sync::Mutex::new(conn));
    repair_store_db_from_global_rows(&conn, &[ws15_dto("ws-x", "store-x")]);
    {
        let db = conn.lock().unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    // A poisoned store lock skips the repair entirely.
    let poisoned = std::sync::Arc::new(std::sync::Mutex::new(
        rusqlite::Connection::open_in_memory().unwrap(),
    ));
    let clone = std::sync::Arc::clone(&poisoned);
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the repair lock");
    })
    .join();
    assert!(poisoned.lock().is_err());
    repair_store_db_from_global_rows(&poisoned, &[ws15_dto("ws-x", "store-x")]);
}

fn ws15_sign(secret: &str, terminal_id: &str, store_id: &str, instance_id: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(terminal_id.as_bytes());
    mac.update(b":");
    mac.update(store_id.as_bytes());
    mac.update(b":");
    mac.update(instance_id.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

#[test]
fn ws15_verify_binding_hmac_binds_every_field() {
    let sig = ws15_sign("secret-1", "term-1", "store-a", "ws-a-1");
    assert!(verify_binding_hmac(
        "secret-1", "term-1", "store-a", "ws-a-1", &sig
    ));
    // Any single field swapped, a wrong secret, a truncated signature or
    // non-hex input all fail closed.
    assert!(!verify_binding_hmac(
        "secret-2", "term-1", "store-a", "ws-a-1", &sig
    ));
    assert!(!verify_binding_hmac(
        "secret-1", "term-2", "store-a", "ws-a-1", &sig
    ));
    assert!(!verify_binding_hmac(
        "secret-1", "term-1", "store-b", "ws-a-1", &sig
    ));
    assert!(!verify_binding_hmac(
        "secret-1", "term-1", "store-a", "ws-b-1", &sig
    ));
    assert!(!verify_binding_hmac(
        "secret-1",
        "term-1",
        "store-a",
        "ws-a-1",
        &sig[..32]
    ));
    assert!(!verify_binding_hmac(
        "secret-1", "term-1", "store-a", "ws-a-1", "not-hex!"
    ));
    assert!(!verify_binding_hmac(
        "secret-1", "term-1", "store-a", "ws-a-1", ""
    ));
}

#[tokio::test]
async fn ws15_boot_empty_and_unknown_device_use_primary_store() {
    let tb = picker_state(|_| {});
    for device in [None, Some(String::default()), Some("no-such-device".into())] {
        let resolution = resolve_boot_store(&tb.ctx(), device.clone()).await.unwrap();
        assert!(!resolution.is_bound, "{device:?}: {resolution:?}");
        assert_eq!(resolution.store_id, "default");
        assert_eq!(resolution.instance_id, None);
    }
}

#[tokio::test]
async fn ws15_boot_without_primary_store_refuses() {
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "DELETE FROM workspace_instances;\
             DELETE FROM locations;",
        )
        .unwrap();
    });
    for device in [Some(String::default()), Some("no-such-device".into())] {
        let denied = resolve_boot_store(&tb.ctx(), device).await;
        assert!(
            matches!(denied, Err(BridgeError::Internal(_))),
            "no primary store must refuse boot resolution: {denied:?}"
        );
    }
}

fn ws15_bound_bridge(instance_id: &str, signature: &str) -> TestBridge {
    let instance_id = instance_id.to_string();
    let signature = signature.to_string();
    picker_state(move |conn| {
        conn.execute(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A')",
            [],
        )
        .unwrap();
        let store = Store::new(conn);
        let terminal = kasirmu_core::Terminal::new("Tablet-ws15", "tablet-ws15");
        store.create_terminal(&terminal).unwrap();
        // The signature the caller passes is minted over a placeholder
        // terminal id only when it is the sentinel below; otherwise it is
        // stored verbatim (forged / non-hex cases).
        let stored = if signature == "ws15-valid" {
            ws15_sign("ws15-secret", &terminal.id, "store-a", &instance_id)
        } else {
            signature.clone()
        };
        store
            .update_terminal_binding(&terminal.id, "store-a", &instance_id, &stored)
            .unwrap();
    })
}

fn ws15_install_keyring(secret: Option<&str>) {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    if let Some(secret) = secret {
        kasirmu_security::Keyring::set_secret(&keyring, DEVICE_BINDING_KEYRING_NAME, secret)
            .unwrap();
    }
    crate::terminals::set_test_binding_keyring(Box::new(keyring));
}

#[tokio::test]
async fn ws15_boot_bound_missing_secret_or_instance_falls_back_to_primary() {
    // Valid binding, but the keyring holds no secret: unverifiable means
    // unbound, never bound-on-trust.
    let tb = ws15_bound_bridge("ws-a-1", "ws15-valid");
    ws15_install_keyring(None);
    let resolution = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into()))
        .await
        .unwrap();
    assert!(!resolution.is_bound, "{resolution:?}");
    assert_eq!(resolution.store_id, "default");

    // Valid signature over an instance that no longer exists in the bound
    // store: fall back to primary instead of booting into a ghost.
    let tb = ws15_bound_bridge("ws-ghost", "ws15-valid");
    ws15_install_keyring(Some("ws15-secret"));
    let resolution = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into()))
        .await
        .unwrap();
    assert!(!resolution.is_bound, "{resolution:?}");
    assert_eq!(resolution.store_id, "default");
    assert_eq!(resolution.instance_id, None);

    // A non-hex stored signature is a failed verification, not an error.
    let tb = ws15_bound_bridge("ws-a-1", "not-hex!");
    ws15_install_keyring(Some("ws15-secret"));
    let resolution = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into()))
        .await
        .unwrap();
    assert!(!resolution.is_bound, "{resolution:?}");
    assert_eq!(resolution.store_id, "default");
}

struct Ws15UnreadableKeyring;

impl kasirmu_security::Keyring for Ws15UnreadableKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }
}

#[tokio::test]
async fn ws15_boot_unreadable_keyring_refuses_instead_of_unpinning() {
    // An unreadable credential store is not a forged signature: boot must
    // surface the failure rather than silently booting the bound terminal
    // into the primary store.
    let tb = ws15_bound_bridge("ws-a-1", "ws15-valid");
    crate::terminals::set_test_binding_keyring(Box::new(Ws15UnreadableKeyring));
    let denied = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into())).await;
    assert!(
        matches!(denied, Err(BridgeError::Internal(_))),
        "unreadable keyring must refuse: {denied:?}"
    );
}

/// Argument-trust residual: `user_id` is caller-supplied, so both the
/// membership write and read must staff-reach-check the TARGET user —
/// a branch-scoped `staff:update`/`staff:read` holder must not assign
/// or enumerate workspace instances for a user outside their reach.
#[tokio::test]
async fn user_workspace_instances_refuse_target_outside_staff_reach() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch(
                "INSERT OR IGNORE INTO locations (id, name) VALUES ('store-pin', 'Pin'), ('store-other', 'Other');",
            )
            .unwrap();
        let store = Store::new(&global);
        // Callers: scoped to store-pin only.
        for (user, role) in [
            ("user-pin-staff:update", "role-pin-staff:update"),
            ("user-pin-staff:read", "role-pin-staff:read"),
        ] {
            store
                .set_assignment(
                    user,
                    role,
                    &AssignmentSpec {
                        scope_mode: ScopeMode::Scoped,
                        branches_all: false,
                        branches: vec!["store-pin".into()],
                        workspaces_all: true,
                        workspaces: vec![],
                        scope_type: ScopeType::Location,
                        scope_id: Some("store-pin".into()),
                    },
                )
                .unwrap();
        }
        // Target: a real user scoped to another branch/location.
        global
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                 VALUES ('user-foreign', 'foreign', 'hash', 'Foreign', 'role-pin-staff:update', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
                [],
            )
            .unwrap();
        store
            .set_assignment(
                "user-foreign",
                "role-pin-staff:update",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-other".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Location,
                    scope_id: Some("store-other".into()),
                },
            )
            .unwrap();
    }
    create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-reach", "store-pos"))
        .await
        .unwrap();

    assert!(
        matches!(
            set_user_workspace_instances_scoped(
                &ctx,
                &update,
                "user-foreign".into(),
                vec!["ws-reach".into()],
                None,
            )
            .await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "assigning instances to a user outside staff reach must refuse"
    );
    assert!(
        matches!(
            get_user_workspace_instances_scoped(&ctx, &read, "user-foreign".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "reading instances of a user outside staff reach must refuse"
    );
    // Controls: in-reach target (the caller themself) still works.
    set_user_workspace_instances_scoped(
        &ctx,
        &update,
        "user-pin-staff:update".into(),
        vec!["ws-reach".into()],
        Some("ws-reach".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, "user-pin-staff:update".into())
            .await
            .unwrap(),
        vec!["ws-reach".to_string()]
    );
}

// ── Slice 21c: workspace doors — broken identity, clock, locks ─────

#[tokio::test]
async fn s21c_picker_broken_identity_tables_refuse() {
    // A ticket whose account names a role this install does not have:
    // Internal by name, never a listing under an invented role.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF; \
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-norole', 'norole', 'h', 'No Role', 'role-ghost', 1, \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    });
    let denied = list_workspaces(
        &tb.ctx(),
        s18b_ticket(&tb, "user-norole", s18b_now() + 300),
        "store-a".into(),
    )
    .await;
    assert!(
        matches!(&denied, Err(BridgeError::Internal(m)) if m.contains("role-ghost")),
        "{denied:?}"
    );

    // The identity table itself unreadable: both picker doors error
    // instead of treating the account as absent or present.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
            .unwrap();
    });
    let listed = list_workspaces(
        &tb.ctx(),
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "store-a".into(),
    )
    .await;
    assert!(listed.is_err(), "{listed:?}");
    let screens = list_workspace_screens(
        &tb.ctx(),
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "store-pos".into(),
        "store-a".into(),
    )
    .await;
    assert!(screens.is_err(), "{screens:?}");

    // The assignment read broken: the picker listing refuses rather
    // than listing unfiltered.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
            .unwrap();
    });
    let listed = list_workspaces(
        &tb.ctx(),
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "store-a".into(),
    )
    .await;
    assert!(listed.is_err(), "{listed:?}");

    // The store-access table broken two ways: gone entirely, and a
    // narrow schema whose first query answers but whose second cannot.
    for fault in [
        "DROP TABLE user_location_access;",
        "DROP TABLE user_location_access; \
         CREATE TABLE user_location_access (user_id TEXT); \
         INSERT INTO user_location_access (user_id) VALUES ('user-owner');",
    ] {
        let tb = picker_state(|conn| {
            conn.execute_batch(fault).unwrap();
        });
        seed_screens(&tb, "store-a");
        let screens = list_workspace_screens(
            &tb.ctx(),
            s18b_ticket(&tb, "user-owner", s18b_now() + 300),
            "store-pos".into(),
            "store-a".into(),
        )
        .await;
        assert!(screens.is_err(), "{fault}: {screens:?}");
    }
}

#[tokio::test]
async fn s21c_traversal_store_id_refuses_at_every_workspace_door() {
    // A store id that cannot name a file inside the data directory
    // must refuse at open_store on every door that takes one from the
    // caller or the session — never escape the store directory.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Global,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    let ctx = tb.ctx();
    let ticket = s18b_ticket(&tb, "user-owner", s18b_now() + 300);
    let listed = list_workspaces(&ctx, ticket.clone(), "../evil".into()).await;
    assert!(
        matches!(&listed, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "{listed:?}"
    );
    let screens = list_workspace_screens(&ctx, ticket, "store-pos".into(), "../evil".into()).await;
    assert!(
        matches!(&screens, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "{screens:?}"
    );

    mint_session(&tb, "evil-token", "user-owner", "role-owner", "../evil");
    for (door, result) in [
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "evil-token").await.map(|_| ()),
        ),
        (
            "list_for_store",
            list_workspaces_for_store_scoped(&ctx, "evil-token", "../evil".into())
                .await
                .map(|_| ()),
        ),
        (
            "get_instance",
            get_workspace_instance_scoped(&ctx, "evil-token", "ws-a-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "screens_scoped",
            list_workspace_screens_scoped(&ctx, "evil-token", "store-pos".into())
                .await
                .map(|_| ()),
        ),
        (
            "list_all",
            list_all_workspaces_scoped(&ctx, "evil-token")
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_workspace_instance_scoped(
                &ctx,
                "evil-token",
                ws15_req("ws-evil", "store-pos", "../evil"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "update",
            update_workspace_instance_scoped(
                &ctx,
                "evil-token",
                "ws-a-1".into(),
                "Renamed".into(),
                None,
                None,
            )
            .await,
        ),
        (
            "archive",
            archive_workspace_instance_scoped(&ctx, "evil-token", "ws-a-1".into()).await,
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "evil-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "evil-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "set_membership",
            set_user_workspace_instances_scoped(
                &ctx,
                "evil-token",
                "user-owner".into(),
                vec!["ws-a-1".into()],
                None,
            )
            .await,
        ),
        (
            "get_membership",
            get_user_workspace_instances_scoped(&ctx, "evil-token", "user-owner".into())
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(&result, Err(BridgeError::Internal(_))),
            "{door} must refuse a traversal store id as Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s21c_clock_rollback_refuses_every_subscription_door() {
    // A ledger timestamp far in the future means the wall clock was
    // rolled back: every door that trusts the subscription refuses
    // instead of honouring a tier under a tampered clock.
    let tb = picker_state(|conn| {
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) \
             VALUES ('audit-s21c', 'user-owner', 'login', '2999-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "owner-token")
                .await
                .map(|_| ()),
        ),
        (
            "list_for_store",
            list_workspaces_for_store_scoped(&ctx, "owner-token", "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_workspace_instance_scoped(
                &ctx,
                "owner-token",
                ws15_req("ws-clock", "store-pos", "store-a"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(result.is_err(), "{door} must refuse under clock rollback");
        assert!(
            !matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door}: {result:?}"
        );
    }
    assert_eq!(
        ws15_store_instance_count(&tb, "store-a"),
        1,
        "the refused create must write nothing"
    );
}

#[tokio::test]
async fn s21c_broken_subscription_and_assignment_tables_refuse() {
    // Subscription table gone: a load ERROR is not "no row" — the
    // listings must not bootstrap Free over a broken read, and the
    // write doors must not proceed.
    let tb = picker_state(|conn| {
        conn.execute_batch("DROP TABLE tenant_subscription")
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "owner-token")
                .await
                .map(|_| ()),
        ),
        (
            "list_for_store",
            list_workspaces_for_store_scoped(&ctx, "owner-token", "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_workspace_instance_scoped(
                &ctx,
                "owner-token",
                ws15_req("ws-broken-sub", "store-pos", "store-a"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            result.is_err(),
            "{door} must refuse a broken subscription read"
        );
    }

    // Assignment table gone: scoped listings refuse rather than
    // listing unfiltered, and membership doors refuse rather than
    // skipping the staff-reach check.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();
    assert!(list_workspaces_scoped(&ctx, "owner-token").await.is_err());
    assert!(
        list_workspaces_for_store_scoped(&ctx, "owner-token", "store-a".into())
            .await
            .is_err()
    );
    assert!(
        get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
            .await
            .is_err()
    );
    assert!(
        set_user_workspace_instances_scoped(
            &ctx,
            "owner-token",
            "user-owner".into(),
            vec!["ws-a-1".into()],
            None,
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn s21c_broken_store_tables_refuse_scoped_doors() {
    // The store DB's instance table gone: every door that reads it
    // errors instead of answering empty / zero / success.
    let tb = picker_state(|_| {});
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE workspace_instances;")
            .unwrap();
    }
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "owner-token")
                .await
                .map(|_| ()),
        ),
        (
            "list_for_store",
            list_workspaces_for_store_scoped(&ctx, "owner-token", "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "get_instance",
            get_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_workspace_instance_scoped(
                &ctx,
                "owner-token",
                "ws-a-1".into(),
                "Renamed".into(),
                None,
                None,
            )
            .await,
        ),
        (
            "archive",
            archive_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into()).await,
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "picker_list",
            list_workspaces(
                &ctx,
                s18b_ticket(&tb, "user-owner", s18b_now() + 300),
                "store-a".into(),
            )
            .await
            .map(|_| ()),
        ),
    ] {
        assert!(result.is_err(), "{door} must refuse a broken store table");
    }

    // Screens and type catalogue tables gone.
    let tb = picker_state(|_| {});
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "DROP TABLE workspace_type_screens; \
             PRAGMA foreign_keys = OFF; DROP TABLE workspaces;",
        )
        .unwrap();
    }
    let ctx = tb.ctx();
    assert!(
        list_workspace_screens_scoped(&ctx, "owner-token", "store-pos".into())
            .await
            .is_err()
    );
    assert!(
        list_workspace_screens(
            &ctx,
            s18b_ticket(&tb, "user-owner", s18b_now() + 300),
            "store-pos".into(),
            "store-a".into(),
        )
        .await
        .is_err()
    );
    assert!(
        list_all_workspaces_scoped(&ctx, "owner-token")
            .await
            .is_err()
    );

    // The GLOBAL instance table gone: the named-store listing's
    // repair source read errors before any store row is returned.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE workspace_instances;")
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    assert!(
        list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into())
            .await
            .is_err()
    );

    // Membership table gone in the store DB.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(&tb, &[("user-pin-staff:read", "role-pin-staff:read")]).await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE user_workspace_instances")
            .unwrap();
    }
    assert!(
        get_user_workspace_instances_scoped(&tb.ctx(), &read, "user-pin-staff:read".into())
            .await
            .is_err()
    );
}

fn s21c_poison_store_lock(tb: &TestBridge, store_id: &str) {
    let conn = tb.db_manager().open_store(store_id).unwrap();
    let clone = std::sync::Arc::clone(&conn);
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the store lock");
    })
    .join();
    assert!(conn.lock().is_err(), "the store lock must be poisoned");
}

#[tokio::test]
async fn s21c_poisoned_store_lock_refuses_every_workspace_door() {
    // A poisoned store mutex is an Internal refusal on every door,
    // never a panic and never a fabricated empty answer.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Global,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    s21c_poison_store_lock(&tb, "store-a");
    let ctx = tb.ctx();
    let ticket = s18b_ticket(&tb, "user-owner", s18b_now() + 300);
    for (door, result) in [
        (
            "picker_list",
            list_workspaces(&ctx, ticket.clone(), "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "picker_screens",
            list_workspace_screens(&ctx, ticket, "store-pos".into(), "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "owner-token")
                .await
                .map(|_| ()),
        ),
        (
            "list_for_store",
            list_workspaces_for_store_scoped(&ctx, "owner-token", "store-a".into())
                .await
                .map(|_| ()),
        ),
        (
            "get_instance",
            get_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "screens_scoped",
            list_workspace_screens_scoped(&ctx, "owner-token", "store-pos".into())
                .await
                .map(|_| ()),
        ),
        (
            "list_all",
            list_all_workspaces_scoped(&ctx, "owner-token")
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_workspace_instance_scoped(
                &ctx,
                "owner-token",
                ws15_req("ws-poison", "store-pos", "store-a"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "update",
            update_workspace_instance_scoped(
                &ctx,
                "owner-token",
                "ws-a-1".into(),
                "Renamed".into(),
                None,
                None,
            )
            .await,
        ),
        (
            "archive",
            archive_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into()).await,
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "owner-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "set_membership",
            set_user_workspace_instances_scoped(
                &ctx,
                "owner-token",
                "user-owner".into(),
                vec!["ws-a-1".into()],
                None,
            )
            .await,
        ),
        (
            "get_membership",
            get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(&result, Err(BridgeError::Internal(_))),
            "{door} must refuse a poisoned store lock as Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s21c_boot_bound_instance_read_failure_refuses_not_falls_back() {
    // A validly bound terminal whose bound store cannot be read is a
    // refusal: falling back to primary would silently unpin it. Only
    // a genuinely absent instance takes the documented fallback.
    let tb = ws15_bound_bridge("ws-a-1", "ws15-valid");
    ws15_install_keyring(Some("ws15-secret"));
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE workspace_instances;")
            .unwrap();
    }
    let denied = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into())).await;
    assert!(denied.is_err(), "{denied:?}");

    // Same for a poisoned bound-store lock.
    let tb = ws15_bound_bridge("ws-a-1", "ws15-valid");
    ws15_install_keyring(Some("ws15-secret"));
    s21c_poison_store_lock(&tb, "store-a");
    let denied = resolve_boot_store(&tb.ctx(), Some("tablet-ws15".into())).await;
    assert!(
        matches!(&denied, Err(BridgeError::Internal(_))),
        "{denied:?}"
    );
}

#[test]
fn s21c_remediation_target_broken_locations_table_refuses() {
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations;")
        .unwrap();
    // An explicit target cannot be validated against a broken table:
    // refuse rather than opening (and minting) that store database.
    assert!(remediation_target(&conn, "store-a", Some("store-b".into())).is_err());
    // Omitting the target still keeps the session store without a read.
    assert_eq!(
        remediation_target(&conn, "store-a", None).unwrap(),
        "store-a"
    );
}

#[tokio::test]
async fn s21c_create_refuses_when_the_created_row_vanishes() {
    // The create door re-reads the row it wrote and returns that DTO;
    // if the row is gone at re-read it must refuse, not fabricate one.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s21c_vanish AFTER INSERT ON workspace_instances \
             BEGIN DELETE FROM workspace_instances WHERE id = NEW.id; END;",
        )
        .unwrap();
    }
    let denied = create_workspace_instance_scoped(
        &tb.ctx(),
        &update,
        ws15_req("ws-vanish", "store-pos", "store-pin"),
    )
    .await;
    assert!(denied.is_err(), "{denied:?}");
    assert_eq!(ws15_store_instance_count(&tb, "store-pin"), 0);
}

type S21cCaptureLog = std::sync::Arc<std::sync::Mutex<Vec<Vec<(String, String)>>>>;

#[derive(Debug, Clone, Default)]
struct S21cCapture(S21cCaptureLog);

impl tracing::Subscriber for S21cCapture {
    fn enabled(&self, _m: &tracing::Metadata) -> bool {
        true
    }
    fn event(&self, ev: &tracing::Event) {
        struct V(Vec<(String, String)>);
        impl tracing::field::Visit for V {
            fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                self.0.push((f.name().to_string(), val.to_string()));
            }
            fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                self.0.push((f.name().to_string(), format!("{val:?}")));
            }
        }
        let mut v = V(Vec::new());
        ev.record(&mut v);
        self.0.lock().unwrap().push(v.0);
    }
    fn new_span(&self, _s: &tracing::span::Attributes) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record) {}
    fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
    fn enter(&self, _i: &tracing::span::Id) {}
    fn exit(&self, _i: &tracing::span::Id) {}
}

#[tokio::test]
async fn s21c_recover_and_suspend_events_carry_the_tier() {
    // The remediation completion events name the effective tier the
    // counts were computed under, so an operator can tell a Free-tier
    // suspension from a paid-tier one in the log.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let switch = tb.token_granting(permissions::WORKSPACES_SWITCH).await;
    let capture = S21cCapture::default();
    let (recovered, suspended) = {
        let _guard = tracing::subscriber::set_default(capture.clone());
        let recovered = recover_workspace_instances_scoped(&tb.ctx(), &switch, None)
            .await
            .unwrap();
        let suspended = suspend_surplus_workspace_instances_scoped(&tb.ctx(), &switch, None)
            .await
            .unwrap();
        (recovered, suspended)
    };
    assert_eq!((recovered, suspended), (0, 0));
    let events = capture.0.lock().unwrap();
    let tiers: Vec<&str> = events
        .iter()
        .flat_map(|ev| ev.iter())
        .filter(|(k, _)| k == "tier")
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        tiers.len(),
        2,
        "both remediation events must carry a tier field: {events:?}"
    );
    assert!(tiers.iter().all(|t| !t.is_empty()), "{tiers:?}");
}

#[tokio::test]
async fn s21c_bad_session_and_tampered_subscription_refuse_workspace_doors() {
    // Every scoped door resolves the session first: a bad token is
    // InvalidSession everywhere, never an empty answer.
    let tb = picker_state(|_| {});
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "get_instance",
            get_workspace_instance_scoped(&ctx, "bad-token", "ws-a-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_workspace_instance_scoped(
                &ctx,
                "bad-token",
                ws15_req("ws-bad", "store-pos", "store-a"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "update",
            update_workspace_instance_scoped(
                &ctx,
                "bad-token",
                "ws-a-1".into(),
                "Renamed".into(),
                None,
                None,
            )
            .await,
        ),
        (
            "archive",
            archive_workspace_instance_scoped(&ctx, "bad-token", "ws-a-1".into()).await,
        ),
        (
            "set_membership",
            set_user_workspace_instances_scoped(
                &ctx,
                "bad-token",
                "user-owner".into(),
                vec!["ws-a-1".into()],
                None,
            )
            .await,
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::InvalidSession)),
            "{door}: {result:?}"
        );
    }

    // A tampered subscription signature refuses the named-store
    // listing too, not only its scoped sibling.
    let tb = picker_state(|conn| {
        conn.execute(
            "UPDATE tenant_subscription SET signature = 'TAMPERED' WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    assert!(
        list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-a".into())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn s21c_boot_broken_identity_tables_refuse() {
    // The primary-location read itself failing (not merely absent)
    // refuses boot resolution on both the empty-device and the
    // unknown-device paths.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations;")
            .unwrap();
    });
    for device in [Some(String::default()), Some("tablet-unknown".into())] {
        let denied = resolve_boot_store(&tb.ctx(), device.clone()).await;
        assert!(denied.is_err(), "{device:?}: {denied:?}");
    }

    // The terminal table unreadable: an errored binding lookup is
    // not "unbound".
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE terminals;")
            .unwrap();
    });
    let denied = resolve_boot_store(&tb.ctx(), Some("tablet-unknown".into())).await;
    assert!(denied.is_err(), "{denied:?}");

    // A validly signed binding naming a store id that cannot be
    // opened refuses instead of falling back to primary.
    let tb = picker_state(|conn| {
        conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        let store = Store::new(conn);
        let terminal = kasirmu_core::Terminal::new("Tablet-S21C", "tablet-s21c");
        store.create_terminal(&terminal).unwrap();
        let sig = s18b_sign("s21c-secret", &terminal.id, "../evil", "ws-a-1");
        store
            .update_terminal_binding(&terminal.id, "../evil", "ws-a-1", &sig)
            .unwrap();
    });
    s18b_keyring(Some("s21c-secret"));
    let denied = resolve_boot_store(&tb.ctx(), Some("tablet-s21c".into())).await;
    assert!(
        matches!(&denied, Err(BridgeError::Internal(_))),
        "{denied:?}"
    );
}

// ── Slice 30e: workspace membership write faults ────────────────────
//
// The s21c sweep broke the membership table for the READ door only;
// the write door's two fault arms — the assigned-user replication
// failure and the final membership write over a broken table — were
// unexercised.

#[tokio::test]
async fn s30e_membership_write_faults_refuse_by_name() {
    // Replication fault: the store DB's users table is gone, so
    // replicating the assigned user fails as Internal naming the
    // replication step — not as "unknown user" (the user exists in
    // the global identity DB) and not as a raw storage fault.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    slice5_seed_org_assignments(&tb, &[("user-pin-staff:update", "role-pin-staff:update")]).await;
    let ctx = tb.ctx();
    create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s30e", "store-pos"))
        .await
        .unwrap();
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
            .unwrap();
    }
    let denied = set_user_workspace_instances_scoped(
        &ctx,
        &update,
        "user-pin-staff:update".into(),
        vec!["ws-s30e".into()],
        None,
    )
    .await;
    assert!(
        matches!(&denied, Err(BridgeError::Internal(msg))
            if msg.contains("replicating assigned user")),
        "a replication fault must refuse Internal by name: {denied:?}"
    );

    // Final-write fault: replication and instance validation pass,
    // but the membership table itself is gone. The write faults as
    // Core instead of reporting an assignment that never landed.
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    let read = tb.token_granting(permissions::STAFF_READ).await;
    slice5_seed_org_assignments(
        &tb,
        &[
            ("user-pin-staff:update", "role-pin-staff:update"),
            ("user-pin-staff:read", "role-pin-staff:read"),
        ],
    )
    .await;
    let ctx = tb.ctx();
    create_workspace_instance_scoped(&ctx, &update, slice5_create_req("ws-s30e", "store-pos"))
        .await
        .unwrap();
    // Control: a valid assignment lands before the fault.
    set_user_workspace_instances_scoped(
        &ctx,
        &update,
        "user-pin-staff:update".into(),
        vec!["ws-s30e".into()],
        Some("ws-s30e".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, &read, "user-pin-staff:update".into())
            .await
            .unwrap(),
        vec!["ws-s30e".to_string()]
    );
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE user_workspace_instances")
            .unwrap();
    }
    let denied = set_user_workspace_instances_scoped(
        &ctx,
        &update,
        "user-pin-staff:update".into(),
        vec![],
        None,
    )
    .await;
    assert!(
        matches!(&denied, Err(BridgeError::Core { .. })),
        "a broken membership table must fault the write as Core: {denied:?}"
    );
}

// ── Slice 32d: picker clock seam, boot device id, ghost membership ──
//
// The slice-31 ranking left ~eight uncovered lines here. The two
// picker doors spelled the unreadable-clock refusal inline where
// `auth::now_or_refuse` already owns it (now shared, pinned in
// auth); `verify_binding_hmac` carried a dead HMAC-init Err arm
// (SHA-256 accepts any key length, picker precedent). The two
// reachable doors below were unpinned: boot's env device-id
// precedence, and the membership write's unknown-user refusal,
// which only an org-global caller can reach — a restricted caller
// is refused earlier by the staff-reach gate.

#[test]
fn s32d_boot_device_id_explicit_wins_and_empty_env_does_not_shadow() {
    // COMPUTERNAME exported empty (a container default) must not
    // shadow the HOSTNAME that names the bound terminal.
    let lookup = |name: &str| match name {
        "COMPUTERNAME" => Some(String::default()),
        "HOSTNAME" => Some("tablet-host".to_string()),
        _ => None,
    };
    assert_eq!(
        resolve_boot_device_id(Some("tablet-explicit".into()), lookup),
        "tablet-explicit",
        "an explicit device id wins over the environment"
    );
    assert_eq!(resolve_boot_device_id(None, lookup), "tablet-host");
    assert_eq!(
        resolve_boot_device_id(Some(String::default()), lookup),
        "tablet-host",
        "an empty explicit id falls through to the environment"
    );

    // COMPUTERNAME still takes precedence when it actually names one.
    let both = |name: &str| match name {
        "COMPUTERNAME" => Some("tablet-computer".to_string()),
        "HOSTNAME" => Some("tablet-host".to_string()),
        _ => None,
    };
    assert_eq!(resolve_boot_device_id(None, both), "tablet-computer");

    // Nothing anywhere: empty, which boot reads as the primary store.
    assert_eq!(resolve_boot_device_id(None, |_| None), "");
    assert_eq!(
        resolve_boot_device_id(None, |_| Some(String::default())),
        "",
        "empty env values alone are still no device id"
    );
}

/// Boot lookup must use the same identity classifier as the doors
/// that mint the id: a padded explicit/env value names the trimmed
/// terminal, and a blank or control-carrying value is absent, not a
/// lookup key that can never match (or matches a shared blank row).
#[test]
fn boot_device_id_trims_padding_and_skips_blank_or_control_values() {
    let lookup = |name: &str| match name {
        "COMPUTERNAME" => Some("   ".to_string()),
        "HOSTNAME" => Some("  tablet-host\n".to_string()),
        _ => None,
    };
    assert_eq!(
        resolve_boot_device_id(Some("  tablet-explicit ".into()), lookup),
        "tablet-explicit"
    );
    assert_eq!(resolve_boot_device_id(None, lookup), "tablet-host");
    assert_eq!(
        resolve_boot_device_id(Some("  ".into()), lookup),
        "tablet-host",
        "a blank explicit id falls through like an empty one"
    );
    assert_eq!(
        resolve_boot_device_id(Some("tablet\u{7}explicit".into()), lookup),
        "tablet-host",
        "a control-carrying explicit id is no identity"
    );
    assert_eq!(
        resolve_boot_device_id(None, |_| Some("host\u{7}name".to_string())),
        "",
        "control-carrying env values alone are still no device id"
    );
}

#[tokio::test]
async fn s32d_owner_assigning_membership_to_a_ghost_user_refuses_by_name() {
    // An org-global owner passes the staff-reach gate for any
    // target, so the unknown-user refusal is the replication step's:
    // Invalid naming the ghost, with the existing membership intact
    // — never a silent success assigning instances to nobody.
    let tb = picker_state(|_| {});
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    // Control: a real assignment lands first.
    set_user_workspace_instances_scoped(
        &ctx,
        "owner-token",
        "user-owner".into(),
        vec!["ws-a-1".into()],
        Some("ws-a-1".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
            .await
            .unwrap(),
        vec!["ws-a-1".to_string()]
    );

    let denied = set_user_workspace_instances_scoped(
        &ctx,
        "owner-token",
        "user-ghost".into(),
        vec!["ws-a-1".into()],
        None,
    )
    .await;
    assert!(
        matches!(&denied, Err(BridgeError::Invalid(m)) if m.contains("unknown user: user-ghost")),
        "assigning membership to a ghost must refuse by name: {denied:?}"
    );
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
            .await
            .unwrap(),
        vec!["ws-a-1".to_string()],
        "the refused ghost assignment must not disturb existing membership"
    );
}

#[tokio::test]
async fn s32d_boot_validly_bound_terminal_boots_into_its_workspace() {
    // The bound happy path, pinned in this module rather than only
    // cross-module: a validly signed binding to a live instance
    // boots bound, naming that store and instance — the fallback
    // tests around it only prove the refusals.
    let tb = s18b_bound_to_ghost();
    s18b_keyring(Some("s18b-secret"));
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b-live".into()))
        .await
        .unwrap();
    assert!(res.is_bound, "valid binding must boot bound: {res:?}");
    assert_eq!(res.store_id, "store-a");
    assert_eq!(res.instance_id.as_deref(), Some("ws-a-1"));
}

#[tokio::test]
async fn s32d_picker_primary_fallback_read_fault_refuses_not_empty() {
    // The "default" picker re-reads under the primary id when the
    // default store is empty. If that re-read faults (here: an
    // ill-typed instance name the DTO cannot decode), the picker
    // must refuse — an empty list would read as "no workspaces"
    // and strand the terminal at a blank picker.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "DELETE FROM workspace_instances WHERE location_id = 'default';\
             UPDATE locations SET is_primary = 0 WHERE id = 'default';\
             INSERT INTO locations (id, name, is_primary) VALUES ('store-a', 'Store A', 1);\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    let ctx = tb.ctx();

    // Control: the primary fallback lists the global row.
    let rows = list_workspaces(
        &ctx,
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "default".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "primary fallback rows: {rows:?}");

    // Corrupt the global row's name to a blob and empty the default
    // store DB again so the picker takes the fallback re-read.
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE workspace_instances SET name = x'fffe' WHERE id = 'ws-global-a'",
            [],
        )
        .unwrap();
    }
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    let denied = list_workspaces(
        &ctx,
        s18b_ticket(&tb, "user-owner", s18b_now() + 300),
        "default".into(),
    )
    .await;
    assert!(
        denied.is_err(),
        "a faulting primary-fallback read must refuse, not list empty: {denied:?}"
    );
}

/// The scoped create door inherits the core writer's identity refusal:
/// padded/control id, type, store and purpose spellings never mint a
/// phantom instance, while a padded display name lands trimmed.
#[tokio::test]
async fn create_workspace_instance_scoped_refuses_padded_or_control_identities() {
    let tb = TestBridge::new();
    slice5_seed_store_pin_location(&tb);
    let update = tb.token_granting(permissions::STAFF_UPDATE).await;
    slice5_seed_org_assignments(&tb, &[("user-pin-staff:update", "role-pin-staff:update")]).await;
    let ctx = tb.ctx();

    let mut padded_store = slice5_create_req("ws-pad-store", "store-pos");
    padded_store.store_id = " store-pin ".into();
    assert!(
        matches!(
            create_workspace_instance_scoped(&ctx, &update, padded_store).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "padded store_id must not match the session store"
    );

    let mut padded_purpose = slice5_create_req("ws-pad-purpose", "store-pos");
    padded_purpose.purpose_key = Some(" general ".into());
    let mut control_name = slice5_create_req("ws-control-name", "store-pos");
    control_name.name = "POS\u{7}1".into();
    for req in [
        slice5_create_req(" ws-pad ", "store-pos"),
        slice5_create_req("ws\u{7}pad", "store-pos"),
        slice5_create_req("ws-pad-type", " store-pos "),
        padded_purpose,
        control_name,
    ] {
        let id = req.id.clone();
        assert!(
            create_workspace_instance_scoped(&ctx, &update, req)
                .await
                .is_err(),
            "padded/control identity in create for {id:?} must refuse"
        );
        assert!(
            get_workspace_instance_scoped(&ctx, &update, id)
                .await
                .is_err(),
            "refused create must not persist a phantom row"
        );
    }

    // Display-name control: padding trims, interior spaces survive.
    let mut named = slice5_create_req("ws-trimmed-name", "store-pos");
    named.name = "  Front Counter POS  ".into();
    let created = create_workspace_instance_scoped(&ctx, &update, named)
        .await
        .unwrap();
    assert_eq!(created.name, "Front Counter POS");
}

// ── Repair-before-scope-filter / stale session role (2026-12-29 audit) ──
//
// Two residuals from the terminals:read gate: (1) both repair doors ran
// the read-repair write BEFORE the assignment scope filter, so a caller
// whose assignment excludes the workspace type still caused writes into
// the store DB (the filtered return disclosed nothing, but the write is
// the side effect an out-of-scope caller must not trigger); (2) the
// session doors keyed the listing itself on the session's cached
// role_id, so a demoted account rode the owner bypass in
// `list_workspaces_inner` even where a permission gate re-derived.

#[tokio::test]
async fn list_workspaces_scoped_keys_on_the_account_role_not_the_session_claim() {
    // Account is role-lite (no workspace-type grants); the session still
    // claims role-owner, as minted before a demotion. The picker listing
    // must answer for the account row, not the cached claim.
    let tb = picker_state(|_| {});
    mint_session(&tb, "stale-token", "user-cashier", "role-owner", "store-a");

    let listed = list_workspaces_scoped(&tb.ctx(), "stale-token").await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.is_empty(),
        "a demoted account must not ride the session's stale owner claim \
         into the bypass listing, got {rows:?}"
    );
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_keys_on_the_account_role_not_the_session_claim() {
    // The terminals:read gate re-derives, but the listing keyed on
    // session.role_id: an account demoted to a terminals reader with no
    // workspace-type grants still took the owner bypass via the stale
    // session claim.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES \
                ('role-term', 'Terminals', 'Terminal reader', '[\"terminals:read\"]', \
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'); \
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES \
                ('user-term', 'term', 'hash', 'Term', 'role-term', 1, \
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    });
    mint_session(&tb, "stale-token", "user-term", "role-owner", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "stale-token", "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.is_empty(),
        "terminals reader with no workspace-type grants sees no instances \
         whatever role the session claims, got {rows:?}"
    );
}

/// Owner whose assignment scopes workspaces to `restaurant-pos` only,
/// a global `store-pos` row, and an emptied store-a DB: the repair
/// fixture, with the only global row OUTSIDE the caller's assignment.
fn out_of_scope_repair_state() -> TestBridge {
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["restaurant-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
        conn.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    let conn = tb.db_manager().open_store("store-a").unwrap();
    let db = conn.lock().unwrap();
    db.execute("DELETE FROM workspace_instances", []).unwrap();
    db.execute("DELETE FROM locations", []).unwrap();
    drop(db);
    tb
}

fn repaired_row_count(tb: &TestBridge) -> i64 {
    let conn = tb.db_manager().open_store("store-a").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-a'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn list_workspaces_does_not_repair_rows_outside_the_callers_assignment() {
    let tb = out_of_scope_repair_state();
    let secret = tb.ctx().picker_ticket_secret.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = crate::picker::sign_picker_ticket(&secret, "user-owner", now + 300);

    let listed = list_workspaces(&tb.ctx(), ticket, "store-a".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.is_empty(),
        "out-of-scope type stays hidden, got {rows:?}"
    );
    assert_eq!(
        repaired_row_count(&tb),
        0,
        "an assignment-out-of-scope caller must not trigger the read-repair write"
    );
}

#[tokio::test]
async fn list_workspaces_for_store_scoped_does_not_repair_rows_outside_the_assignment() {
    // Branch dimension: the session context (store-a/store-pos) is IN
    // scope, so the scope-aware terminals:read gate admits; the NAMED
    // store-b is outside the assignment branches, which only the final
    // filter enforced -- after the repair had already written into
    // store-b. (The workspace-type dimension is denied at the gate
    // itself, because the gate checks the session type.)
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
        conn.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('store-b', 'Store B');             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status)              VALUES ('ws-global-b', 'store-pos', 'store-b', 'POS', '', NULL, 'active');",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-b").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");

    let listed = list_workspaces_for_store_scoped(&tb.ctx(), "owner-token", "store-b".into()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, listed, "free").await;
        return;
    }
    let rows = listed.unwrap();
    assert!(
        rows.is_empty(),
        "out-of-branch store stays hidden, got {rows:?}"
    );
    let conn = tb.db_manager().open_store("store-b").unwrap();
    let db = conn.lock().unwrap();
    let cached: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id = 'ws-global-b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        cached, 0,
        "an assignment-out-of-scope caller must not trigger the read-repair write"
    );
}

#[tokio::test]
async fn get_workspace_instance_scoped_refuses_inactive_and_missing_accounts() {
    // Sibling of the listing fix (1b49e9515): the list doors hard-refuse a
    // missing/inactive account via live_role_id, but the get-by-id door
    // never re-read the account row. resolve_session revalidation is
    // windowed, fail-open on a busy DB, and skipped on a token's first
    // resolve, so a deactivated (or deleted) account's session still
    // fetched the instance by id. The picker read stays open to every
    // live role; it must not stay open to a dead account.
    let tb = picker_state(|conn| {
        conn.execute(
            "UPDATE users SET is_active = 0 WHERE id = 'user-cashier'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    mint_session(&tb, "stale-token", "user-cashier", "role-owner", "store-a");
    mint_session(&tb, "ghost-token", "user-ghost", "role-owner", "store-a");
    let ctx = tb.ctx();

    assert_eq!(
        get_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into())
            .await
            .unwrap()
            .instance_id,
        "ws-a-1",
        "a live account still reads the instance"
    );
    assert!(
        matches!(
            get_workspace_instance_scoped(&ctx, "stale-token", "ws-a-1".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "a deactivated account must not fetch by id on its stale session"
    );
    assert!(
        matches!(
            get_workspace_instance_scoped(&ctx, "ghost-token", "ws-a-1".into()).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "a session naming no account row must not fetch by id"
    );
}

#[tokio::test]
async fn workspace_doors_refuse_a_trashed_but_active_account() {
    // Trashing sets deleted_at and never clears is_active, and
    // Store::get_user does not select deleted_at -- so live_role_id's
    // is_active filter alone waved a trashed account through every
    // listing/get door that relies on it (the switch_organization shape
    // fixed in auth/session.rs). list_workspace_screens_scoped had no
    // live-account check at all: resolve_session revalidation is
    // windowed/fail-open and skipped on a token's first resolve, so the
    // same stale session listed screens too.
    let tb = picker_state(|conn| {
        conn.execute(
            "UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z' \
             WHERE id = 'user-cashier'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    mint_session(
        &tb,
        "trashed-token",
        "user-cashier",
        "role-owner",
        "store-a",
    );
    let ctx = tb.ctx();

    assert!(
        list_workspace_screens_scoped(&ctx, "owner-token", "store-pos".into())
            .await
            .is_ok(),
        "a live account still lists screens"
    );
    for (door, result) in [
        (
            "list_scoped",
            list_workspaces_scoped(&ctx, "trashed-token")
                .await
                .map(|_| ()),
        ),
        (
            "get_instance",
            get_workspace_instance_scoped(&ctx, "trashed-token", "ws-a-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "screens_scoped",
            list_workspace_screens_scoped(&ctx, "trashed-token", "store-pos".into())
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door}: a trashed-but-active account must be refused: {result:?}"
        );
    }
}

#[tokio::test]
async fn picker_doors_refuse_a_trashed_but_active_ticket_holder() {
    // Pre-session analogue of the scoped-door fix above: trashing sets
    // deleted_at and never clears is_active, and get_user does not select
    // deleted_at, so the picker doors' is_active check alone let a ticket
    // minted before trashing keep listing workspaces/screens -- and, on an
    // empty store DB, trigger the repair-from-global write. The store DB
    // is emptied and the global row seeded so that write would fire if
    // the refusal did not precede it.
    let tb = picker_state(|conn| {
        conn.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A');\
             INSERT INTO workspace_instances (id, type_key, location_id, name, description, colour, status) \
             VALUES ('ws-global-a', 'store-pos', 'store-a', 'POS', '', NULL, 'active');\
             UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z' \
             WHERE id = 'user-owner';",
        )
        .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute("DELETE FROM workspace_instances", []).unwrap();
        db.execute("DELETE FROM locations", []).unwrap();
    }
    seed_screens(&tb, "store-a");
    let ctx = tb.ctx();
    let ticket = || s18b_ticket(&tb, "user-owner", s18b_now() + 300);

    let listed = list_workspaces(&ctx, ticket(), "store-a".into()).await;
    assert!(
        matches!(listed, Err(BridgeError::PermissionDenied(_))),
        "a trashed-but-active ticket holder must not list picker workspaces: {listed:?}"
    );
    let screens =
        list_workspace_screens(&ctx, ticket(), "store-pos".into(), "store-a".into()).await;
    assert!(
        matches!(screens, Err(BridgeError::PermissionDenied(_))),
        "a trashed-but-active ticket holder must not list picker screens: {screens:?}"
    );
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let copied: i64 = db
            .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(copied, 0, "refusal must precede the repair write");
    }

    // Control: untrashing the same account admits both doors and the
    // repair then copies the global row, proving the fixture was live.
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = NULL WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    let rows = list_workspaces(&ctx, ticket(), "store-a".into())
        .await
        .unwrap();
    assert!(
        rows.iter().any(|d| d.instance_id == "ws-global-a"),
        "live control must list the repaired global row: {rows:?}"
    );
    assert!(
        !list_workspace_screens(&ctx, ticket(), "store-pos".into(), "store-a".into())
            .await
            .unwrap()
            .is_empty(),
        "live control must list screens"
    );
}

#[tokio::test]
async fn workspace_instance_write_doors_refuse_rows_outside_the_assignment() {
    // Write-side analogue of the list/get scope rules: the STAFF_UPDATE
    // gate scope-checks the SESSION context (store-a / store-pos, in
    // scope here), but create/update/archive never checked the TARGET
    // row. A caller assigned to store-pos in store-a only could create
    // a restaurant-pos instance, and rename/archive both a
    // restaurant-pos row and a store-b row living in the store-a file
    // -- rows the get door refuses to even disclose to them.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Location,
                    scope_id: Some("store-a".into()),
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_workspace_instance("ws-a-resto", "restaurant-pos", "store-a", "Resto", "", None)
            .unwrap();
        store
            .create_location_profile(&make_profile("store-b", "store-b"))
            .unwrap();
        store
            .create_workspace_instance("ws-foreign", "store-pos", "store-b", "Foreign", "", None)
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    // Create: an out-of-assignment type in the session store refuses
    // as PermissionDenied (scope is asked before quota, so the Free
    // register limit cannot mask the scope refusal), creating nothing.
    let mut req = slice5_create_req("ws-a-new-resto", "restaurant-pos");
    req.store_id = "store-a".into();
    assert!(
        matches!(
            create_workspace_instance_scoped(&ctx, "owner-token", req).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "creating an out-of-assignment type must refuse"
    );

    // Update/archive: out-of-assignment type and foreign-store rows.
    for target in ["ws-a-resto", "ws-foreign"] {
        assert!(
            matches!(
                update_workspace_instance_scoped(
                    &ctx,
                    "owner-token",
                    target.into(),
                    "Hijacked".into(),
                    None,
                    None,
                )
                .await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "renaming {target} outside the assignment must refuse"
        );
        assert!(
            matches!(
                archive_workspace_instance_scoped(&ctx, "owner-token", target.into()).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "archiving {target} outside the assignment must refuse"
        );
    }
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let rows: Vec<(String, String, String)> = db
            .prepare(
                "SELECT id, name, status FROM workspace_instances \
                 WHERE id IN ('ws-a-resto', 'ws-foreign', 'ws-a-new-resto') ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("ws-a-resto".into(), "Resto".into(), "active".into()),
                ("ws-foreign".into(), "Foreign".into(), "active".into()),
            ],
            "refused writes must leave both rows untouched and create nothing"
        );
        // Clear the seeded POS rows so the Free register quota admits
        // the in-scope create control below.
        db.execute(
            "DELETE FROM workspace_instances WHERE id IN ('ws-a-resto', 'ws-foreign')",
            [],
        )
        .unwrap();
    }

    // Controls: in-scope update, archive and create still work.
    update_workspace_instance_scoped(
        &ctx,
        "owner-token",
        "ws-a-1".into(),
        "Till One".into(),
        None,
        None,
    )
    .await
    .unwrap();
    archive_workspace_instance_scoped(&ctx, "owner-token", "ws-a-1".into())
        .await
        .unwrap();
    let mut req = slice5_create_req("ws-a-2", "store-pos");
    req.store_id = "store-a".into();
    let created = create_workspace_instance_scoped(&ctx, "owner-token", req)
        .await
        .unwrap();
    assert_eq!(created.instance_id, "ws-a-2");
    assert_eq!(created.type_key, "store-pos");
}

#[tokio::test]
async fn workspace_instance_write_doors_refuse_dead_accounts() {
    // Pin: unlike the picker reads, the write doors already re-derive
    // the account through require_session_permission, so a deactivated
    // account's stale session (still claiming role-owner) must refuse
    // at all three doors and leave the row untouched.
    let tb = picker_state(|conn| {
        conn.execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
            .unwrap();
    });
    mint_session(&tb, "stale-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    let mut req = slice5_create_req("ws-a-new", "store-pos");
    req.store_id = "store-a".into();
    assert!(matches!(
        create_workspace_instance_scoped(&ctx, "stale-token", req).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_workspace_instance_scoped(
            &ctx,
            "stale-token",
            "ws-a-1".into(),
            "Hijacked".into(),
            None,
            None,
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        archive_workspace_instance_scoped(&ctx, "stale-token", "ws-a-1".into()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let conn = tb.db_manager().open_store("store-a").unwrap();
    let db = conn.lock().unwrap();
    let (name, status): (String, String) = db
        .query_row(
            "SELECT name, status FROM workspace_instances WHERE id = 'ws-a-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((name.as_str(), status.as_str()), ("POS", "active"));
}

#[tokio::test]
async fn workspace_instance_write_doors_refuse_a_trashed_but_active_account() {
    // Trashed analogue of the deactivated pin above: trashing sets
    // deleted_at and never clears is_active, and the permission gate
    // (Store::authorize_with via get_user, which never selects
    // deleted_at) checks is_active only -- so a trashed admin's stale
    // session still created, renamed and archived workspace instances.
    // resolve_session revalidation is windowed/fail-open and skipped on
    // a token's first resolve, so the doors must refuse directly.
    let tb = picker_state(|conn| {
        conn.execute(
            "UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z' \
             WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    });
    mint_session(&tb, "trashed-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    let mut req = slice5_create_req("ws-a-new", "store-pos");
    req.store_id = "store-a".into();
    // Update first: it is the door that fully succeeds pre-fix (create
    // is additionally masked by the Free register quota downstream).
    for (door, result) in [
        (
            "update",
            update_workspace_instance_scoped(
                &ctx,
                "trashed-token",
                "ws-a-1".into(),
                "Hijacked".into(),
                None,
                None,
            )
            .await,
        ),
        (
            "archive",
            archive_workspace_instance_scoped(&ctx, "trashed-token", "ws-a-1".into()).await,
        ),
        (
            "create",
            create_workspace_instance_scoped(&ctx, "trashed-token", req)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door}: a trashed-but-active account must be refused: {result:?}"
        );
    }
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let rows: Vec<(String, String, String)> = db
            .prepare(
                "SELECT id, name, status FROM workspace_instances \
                 WHERE id IN ('ws-a-1', 'ws-a-new') ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![("ws-a-1".into(), "POS".into(), "active".into())],
            "refused writes must leave the row untouched and create nothing"
        );
    }

    // Control: untrashing the same account admits the write door,
    // proving the fixture/session were otherwise live.
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = NULL WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    update_workspace_instance_scoped(
        &ctx,
        "trashed-token",
        "ws-a-1".into(),
        "Till One".into(),
        None,
        None,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn workspace_surplus_and_membership_doors_refuse_a_trashed_but_active_account() {
    // Surplus/membership analogue of the instance write doors above:
    // recover/suspend gate on WORKSPACES_SWITCH, set/get/list-all on
    // STAFF_UPDATE/STAFF_READ, and every one of those gates checks
    // is_active only (authorize_with via get_user, which never selects
    // deleted_at). A trashed-but-active admin's stale session could
    // therefore restore quota-suspended registers, suspend surplus
    // ones, rewrite another user's workspace membership, read it back,
    // and enumerate the type catalogue. The doors must refuse directly;
    // session revalidation is windowed/fail-open.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Location,
                    scope_id: Some("store-a".into()),
                },
            )
            .unwrap();
        conn.execute(
            "UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z' \
             WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    });
    {
        // A quota-suspended register with the Free slot free: recover
        // would restore it pre-fix, so refusal must leave it suspended.
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET status = 'quota_suspended' \
             WHERE id = 'ws-a-1'",
            [],
        )
        .unwrap();
    }
    mint_session(&tb, "trashed-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    for (door, result) in [
        (
            "set_user",
            set_user_workspace_instances_scoped(
                &ctx,
                "trashed-token",
                "user-owner".into(),
                vec!["ws-a-1".into()],
                Some("ws-a-1".into()),
            )
            .await,
        ),
        (
            "get_user",
            get_user_workspace_instances_scoped(&ctx, "trashed-token", "user-owner".into())
                .await
                .map(|_| ()),
        ),
        (
            "list_all",
            list_all_workspaces_scoped(&ctx, "trashed-token")
                .await
                .map(|_| ()),
        ),
        (
            "recover",
            recover_workspace_instances_scoped(&ctx, "trashed-token", None)
                .await
                .map(|_| ()),
        ),
        (
            "suspend",
            suspend_surplus_workspace_instances_scoped(&ctx, "trashed-token", None)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door}: a trashed-but-active account must be refused: {result:?}"
        );
    }
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let (status, memberships): (String, i64) = db
            .query_row(
                "SELECT (SELECT status FROM workspace_instances WHERE id = 'ws-a-1'), \
                        (SELECT COUNT(*) FROM user_workspace_instances)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (status.as_str(), memberships),
            ("quota_suspended", 0),
            "refused doors must restore nothing and assign nothing"
        );
    }

    // Control: untrashing the same account admits every door, proving
    // the fixture/session were otherwise live.
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = NULL WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    assert_eq!(
        recover_workspace_instances_scoped(&ctx, "trashed-token", None)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        suspend_surplus_workspace_instances_scoped(&ctx, "trashed-token", None)
            .await
            .unwrap(),
        0
    );
    set_user_workspace_instances_scoped(
        &ctx,
        "trashed-token",
        "user-owner".into(),
        vec!["ws-a-1".into()],
        Some("ws-a-1".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, "trashed-token", "user-owner".into())
            .await
            .unwrap(),
        vec!["ws-a-1".to_string()]
    );
    assert!(
        !list_all_workspaces_scoped(&ctx, "trashed-token")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn set_user_workspace_instances_refuses_rows_outside_the_assignment() {
    // Membership-write analogue of the instance write doors: the
    // STAFF_UPDATE gate scope-checks the SESSION context (store-a /
    // store-pos, in scope here) and the target user sits inside the
    // caller's staff reach, but the instance list itself was only
    // existence-checked. A caller assigned to store-pos in store-a
    // only could assign a restaurant-pos instance -- and a store-b
    // row living in the store-a file -- rows the get door refuses
    // to even disclose to them, granting the target user picker
    // membership outside the caller's own scope.
    let tb = picker_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Location,
                    scope_id: Some("store-a".into()),
                },
            )
            .unwrap();
    });
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_workspace_instance("ws-a-resto", "restaurant-pos", "store-a", "Resto", "", None)
            .unwrap();
        store
            .create_location_profile(&make_profile("store-b", "store-b"))
            .unwrap();
        store
            .create_workspace_instance("ws-foreign", "store-pos", "store-b", "Foreign", "", None)
            .unwrap();
    }
    mint_session(&tb, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = tb.ctx();

    // Control: an in-scope assignment (with default) lands.
    set_user_workspace_instances_scoped(
        &ctx,
        "owner-token",
        "user-owner".into(),
        vec!["ws-a-1".into()],
        Some("ws-a-1".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
            .await
            .unwrap(),
        vec!["ws-a-1".to_string()]
    );

    // Out-of-assignment type, foreign-store row, and a mixed list
    // smuggling one past an in-scope id all refuse as
    // PermissionDenied, leaving the membership untouched.
    for ids in [
        vec!["ws-a-resto".to_string()],
        vec!["ws-foreign".to_string()],
        vec!["ws-a-1".to_string(), "ws-a-resto".to_string()],
    ] {
        let denied = set_user_workspace_instances_scoped(
            &ctx,
            "owner-token",
            "user-owner".into(),
            ids.clone(),
            ids.last().cloned(),
        )
        .await;
        assert!(
            matches!(&denied, Err(BridgeError::PermissionDenied(_))),
            "assigning {ids:?} outside the assignment must refuse: {denied:?}"
        );
        assert_eq!(
            get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
                .await
                .unwrap(),
            vec!["ws-a-1".to_string()],
            "a refused assignment must leave membership unchanged"
        );
    }

    // A nonexistent id keeps the existing named refusal, not a
    // scope verdict, and also leaves membership unchanged.
    let denied = set_user_workspace_instances_scoped(
        &ctx,
        "owner-token",
        "user-owner".into(),
        vec!["ws-ghost".into()],
        None,
    )
    .await;
    assert!(
        matches!(&denied, Err(BridgeError::Invalid(m))
            if m.contains("unknown workspace instance: ws-ghost")),
        "a ghost instance must refuse by name: {denied:?}"
    );
    assert_eq!(
        get_user_workspace_instances_scoped(&ctx, "owner-token", "user-owner".into())
            .await
            .unwrap(),
        vec!["ws-a-1".to_string()]
    );

    // In-scope reassignment still works after the refusals.
    set_user_workspace_instances_scoped(
        &ctx,
        "owner-token",
        "user-owner".into(),
        vec!["ws-a-1".into()],
        None,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn resolve_boot_store_does_not_boot_into_a_foreign_store_instance_row() {
    // Row-scope parity with the get/write/membership doors: a validly
    // signed binding names store-a/ws-a-1, but the ws-a-1 row living
    // in the store-a file belongs to store-b. Existence in the file
    // is not existence in the bound store -- booting bound would pin
    // the terminal to an instance create_session then refuses (its
    // row lookup keys on location_id), stranding it instead of
    // taking the documented primary-store fallback.
    let tb = s18b_bound_to_ghost();
    s18b_keyring(Some("s18b-secret"));

    // Control: the live bound row boots bound.
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b-live".into()))
        .await
        .unwrap();
    assert!(res.is_bound, "control must boot bound: {res:?}");
    assert_eq!(res.store_id, "store-a");
    assert_eq!(res.instance_id.as_deref(), Some("ws-a-1"));

    // Move the row to a foreign store inside the same file.
    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_location_profile(&make_profile("store-b", "store-b"))
            .unwrap();
        db.execute(
            "UPDATE workspace_instances SET location_id = 'store-b' WHERE id = 'ws-a-1'",
            [],
        )
        .unwrap();
    }

    {
        let conn = tb.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let dto = Store::new(&db)
            .get_workspace_instance("ws-a-1", None)
            .unwrap();
        assert_eq!(
            dto.store_id, "store-b",
            "fixture row must be foreign: {dto:?}"
        );
    }
    // The test keyring is one-shot (take), so re-arm it: without this
    // the second resolve would fall back on an unverifiable signature
    // and pass for the wrong reason.
    s18b_keyring(Some("s18b-secret"));
    let res = resolve_boot_store(&tb.ctx(), Some("tablet-s18b-live".into()))
        .await
        .unwrap();
    assert!(
        !res.is_bound,
        "a foreign-store instance row must not boot bound: {res:?}"
    );
    assert_eq!(res.store_id, "default");
    assert_eq!(res.instance_id, None);
}

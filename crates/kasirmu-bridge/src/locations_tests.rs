// Canonical location command tests. The pre-migration file also pinned the
// deprecated `store_profile` alias shapes and invoked the legacy IPC names;
// those aliases retired with the Store → Location caller migration
// (todo-global-saas-1.md slice 1c/1d), so the suite now exercises the
// canonical names only.
//! Location command tests relocated from the desktop
//! `commands/locations_tests.rs` (EW8). The scoped flows target
//! `kasirmu_bridge::locations` through the headless `TestBridge` harness;
//! serde shapes, seeding, and every assertion are unchanged from the
//! desktop originals (error variants map AppError -> BridgeError 1:1,
//! call args flip to (ctx, token, &args)).
#![allow(deprecated)]

use super::*;
use kasirmu_core::db::Store;
use platform_core::StoreDatabaseManager;

use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_reaches_a_paid_tier};

/// The release leg for a scoped command this file drives through the
use kasirmu_core::session::SessionContext;
use serde_json::json;

use crate::testing::TestBridge;

// ── DTO + args serde shapes ─────────────────────────────────────────

#[test]
fn location_profile_dto_serialize() {
    let dto = LocationProfileDto {
        id: "sp2".into(),
        code: Some("01".into()),
        name: "Branch".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        is_primary: false,
        created_at: "2025-02-01".into(),
        updated_at: "2025-02-01".into(),
    };
    let v = serde_json::to_value(&dto).unwrap();
    assert_eq!(v["id"], "sp2");
    assert_eq!(v["code"], "01");
    assert_eq!(v["name"], "Branch");
    assert_eq!(v["is_primary"].as_bool(), Some(false));
    assert_eq!(v["currency"], "IDR");
    assert_eq!(v["timezone"], "Asia/Jakarta");
}

#[test]
fn create_location_args_deserialize_minimal() {
    let v = json!({"id":"sp-new","name":"New Location"});
    let args: CreateLocationArgs = serde_json::from_value(v).unwrap();
    assert_eq!(args.id, "sp-new");
    assert_eq!(args.address, None);
    assert_eq!(args.currency, None);
}

#[test]
fn create_location_args_deserialize_full() {
    let v = json!({"id":"sp-full","name":"Full Location","address":"123 Rd","tax_id":"T1","currency":"EUR","timezone":"CET"});
    let args: CreateLocationArgs = serde_json::from_value(v).unwrap();
    assert_eq!(args.currency.as_deref(), Some("EUR"));
    assert_eq!(args.timezone.as_deref(), Some("CET"));
}

#[test]
fn update_location_args_deserialize() {
    let v = json!({"id":"sp1","name":"Updated","address":"New Rd","tax_id":"T2","currency":"USD","timezone":"EST"});
    let args: UpdateLocationArgs = serde_json::from_value(v).unwrap();
    assert_eq!(args.name, "Updated");
    assert_eq!(args.address, "New Rd");
}

// ── create_location_profile_scoped flow ─────────────────────────────
//
// The scoped command resolves the session's location database and then runs
// the tenant-subscription quota gate + profile INSERT against it. These
// tests pin the end-to-end behaviour (C1.2 quota, seeded rows, permission
// gating) so the branch-creation flow cannot silently regress.

/// Seed roles + the owner user (full permissions) into the global DB.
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

/// The full happy path on a fresh migrated state: the location db the session
/// resolves to already contains exactly one `default` profile row (the
/// migration seed). Debug builds mirror `get_subscription_capabilities`'s
/// dev shim — the bootstrap Free tier is upgraded to Premium before the
/// quota gate — so branch creation must SUCCEED here. This is the exact
/// flow that used to dead-end every dev user with a subscription-limit
/// rejection despite the UI reporting unlimited locations.
#[tokio::test]
async fn create_location_profile_scoped_end_to_end_owner() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "owner-tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = create_location_profile_scoped(
        &tb.ctx(),
        "owner-tok",
        &CreateLocationArgs {
            id: "location-test-1".into(),
            name: "Second Branch".into(),
            address: None,
            tax_id: None,
            currency: None,
            timezone: None,
        },
    )
    .await;

    // Release: since 19-09-26 the seeded row LOADS here — as Free, because
    // `verify_signature` honours the bootstrap sentinel only on a free-tier
    // row. So this leg no longer refuses at the signature; it refuses at the
    // Free store quota (1 store, already consumed by the migration-seeded
    // `default` profile), which is the typed `SubscriptionLimitExceeded` the
    // sibling test below asserts for Plus. The signature refusal is gone from
    // this path on purpose — it was the bug the ruling fixed — so asserting it
    // here would pin the old, broken behaviour.
    //
    // There is still no DTO, so the `COUNT(*) FROM locations == 2` below stays
    // debug-only rather than being re-cut into a second assertion of the same
    // cause.
    if !seeded_row_reaches_a_paid_tier() {
        match result {
            Err(BridgeError::Core { sub_kind, .. }) => {
                assert_eq!(
                    format!("{sub_kind:?}").to_lowercase(),
                    "subscriptionlimitexceeded",
                    "a loaded Free row must be refused by the Free store quota, not by a \
                     signature the row now passes"
                );
            }
            other => panic!("expected the typed Free quota rejection, got: {other:?}"),
        }
        return;
    }
    let created = result.unwrap();
    assert_eq!(created.id, "location-test-1");
    assert_eq!(created.name, "Second Branch");
    assert!(!created.is_primary);

    // The row must now exist in the location-scoped profile registry.
    let conn = tb.db_manager().open_store("default").unwrap();
    let count: i64 = conn
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM locations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2); // migration seed + the new branch
}

/// A Plus tenant allows 1 location, and the migrated location db already
/// contains the `default` profile row — so a second creation must be rejected
/// with the typed subscription-limit error (mapped to the localized plan copy
/// on the front-end), NEVER a generic Internal/Db error. Plus is used instead
/// of Free because debug builds upgrade only the bootstrap Free tier.
#[tokio::test]
async fn create_location_profile_scoped_rejects_when_plus_quota_reached() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "owner-tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    // Re-tier the tenant to Plus (max 1 location — already consumed by the
    // migration-seeded `default` profile). Debug builds shim only Free, so
    // this row exercises the real quota gate.
    {
        let store_conn = tb.db_manager().open_store("default").unwrap();
        store_conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE tenant_subscription SET tier_key = 'plus' WHERE tenant_id = 'default'",
                [],
            )
            .unwrap();
    }

    let result = create_location_profile_scoped(
        &tb.ctx(),
        "owner-tok",
        &CreateLocationArgs {
            id: "location-test-2".into(),
            name: "Third Branch".into(),
            address: None,
            tax_id: None,
            currency: None,
            timezone: None,
        },
    )
    .await;

    // Release: this fixture re-tiers the row to plus, which by itself breaks
    // the signature over the payload, so the command refuses on the signature
    // BEFORE the quota gate can answer - the same wrong-sub_kind shape as
    // auth's tier-denial case. The assert below would otherwise read
    // "invalidsubscriptionsignature" and call it a quota bug.
    //
    // The stamp is "free" on purpose: the re-tier above writes tier_key='plus'
    // into the STORE db (db_manager().open_store("default")) - the row the quota
    // gate reads - while the pin reads the GLOBAL identity row that
    // seeded_row_loads() is about, still free and still the sentinel. Passing
    // "plus" here would assert the wrong table's fact.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&tb, result, "free").await;
        return;
    }
    match result {
        // Typed quota rejection is the CORRECT outcome (mapped to the
        // subscription error copy on the front-end).
        Err(BridgeError::Core { sub_kind, .. }) => {
            assert_eq!(
                format!("{sub_kind:?}").to_lowercase(),
                "subscriptionlimitexceeded"
            );
        }
        other => panic!("expected typed subscription-limit rejection, got: {other:?}"),
    }
}

/// A staff session without `settings:edit` must be denied — typed
/// PermissionDenied, not Internal.
#[tokio::test]
async fn create_location_profile_scoped_denies_staff_without_settings_edit() {
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite User', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "lite-tok".into(),
        SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = create_location_profile_scoped(
        &tb.ctx(),
        "lite-tok",
        &CreateLocationArgs {
            id: "location-test-3".into(),
            name: "Staff Branch".into(),
            address: None,
            tax_id: None,
            currency: None,
            timezone: None,
        },
    )
    .await;

    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── ADR #47 resource-scope gating ───────────────────────────────────

/// Seed a manager user whose assignment is location-scoped to
/// `location_id`. `scope_mode` stays `global` so the spec-0048
/// branch/workspace axis passes any session context and the ADR #47
/// resource gate is exercised in isolation.
fn seed_location_scoped_manager(conn: &rusqlite::Connection, location_id: &str) {
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-manager', 'Manager', 'Location manager', '[\"settings:edit\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-manager', 'role-manager', 'global', 'all', 'all', 'location', ?1)",
        [location_id],
    )
    .unwrap();
}

fn manager_session(tb: &TestBridge, token: &str) {
    tb.sessions().write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            "user-manager".into(),
            "role-manager".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

/// ADR #47 ruling-3 pin: a manager assigned to location A cannot update
/// location B. The branch/workspace axis deliberately passes (global
/// scope_mode), so the typed denial can only come from the resource
/// scope — the gate this slice added.
#[tokio::test]
async fn update_location_profile_scoped_denies_manager_of_other_location() {
    let conn = crate::testing::temp_conn();
    seed_location_scoped_manager(&conn, "loc-a");
    let tb = TestBridge::new().with_conn(conn);
    manager_session(&tb, "mgr-tok");

    let result = update_location_profile_scoped(
        &tb.ctx(),
        "mgr-tok",
        &UpdateLocationArgs {
            id: "loc-b".into(),
            name: "Hostile Rename".into(),
            address: "1 Elsewhere".into(),
            tax_id: String::default(),
            currency: "USD".into(),
            timezone: "UTC".into(),
        },
    )
    .await;

    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

/// The mirror pin: the SAME manager CAN update the location their
/// assignment covers (here `default`, whose profile row exists in the
/// session's migrated location db) — the gate narrows scoped roles, it
/// does not blanket-deny them.
#[tokio::test]
async fn update_location_profile_scoped_allows_manager_of_own_location() {
    let conn = crate::testing::temp_conn();
    seed_location_scoped_manager(&conn, "default");
    let tb = TestBridge::new().with_conn(conn);
    manager_session(&tb, "mgr-tok");

    let result = update_location_profile_scoped(
        &tb.ctx(),
        "mgr-tok",
        &UpdateLocationArgs {
            id: "default".into(),
            name: "Renamed Flagship".into(),
            address: "1 Main St".into(),
            tax_id: String::default(),
            currency: "USD".into(),
            timezone: "UTC".into(),
        },
    )
    .await;

    let updated = result.expect("own-location update must pass the resource gate");
    assert_eq!(updated.name, "Renamed Flagship");
}

/// Slice-4 (ADR #48, Decision 2): the regional write boundary rejects any
/// timezone outside the three Indonesian IANA presets. UTC is the only accepted
/// non-preset value, as the legacy column default for un-migrated rows.
#[tokio::test]
async fn update_location_profile_scoped_rejects_unsupported_timezone() {
    let conn = crate::testing::temp_conn();
    seed_location_scoped_manager(&conn, "default");
    let tb = TestBridge::new().with_conn(conn);
    manager_session(&tb, "mgr-tok");

    let result = update_location_profile_scoped(
        &tb.ctx(),
        "mgr-tok",
        &UpdateLocationArgs {
            id: "default".into(),
            name: "Renamed Flagship".into(),
            address: "1 Main St".into(),
            tax_id: String::default(),
            currency: "USD".into(),
            timezone: "Europe/Berlin".into(),
        },
    )
    .await;

    assert!(matches!(result, Err(BridgeError::Invalid(_))));
}

// -- a location code that cannot be read is not a location without one --

/// `to_location_dto` enriched the DTO with the Base62 code via
/// `get_location_code(..).unwrap_or(None)`, so a read failure produced
/// `code: None` -- byte-identical to a location that was never assigned one.
/// Every scoped location read goes through this helper, so a locked or corrupt
/// `settings` table would have blanked the code on the list AND on the write
/// responses the UI echoes back. The same helper shape existed for terminals.
///
/// The pin drops `locations.index_id`, the column `get_location_code` reads, so
/// that read fails while `list_locations` still succeeds. SQLite refuses
/// `DROP COLUMN` while an index covers it, so the index goes first.
#[tokio::test]
async fn a_failed_location_code_read_refuses_instead_of_returning_a_blank_code() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "owner-tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Assign an index id so the location HAS a code, making the happy path
    // meaningful; the migration seeds the row without one.
    {
        let (_, conn) = tb.ctx().resolve_scope("owner-tok").unwrap();
        let guard = conn.lock().unwrap();
        guard
            .execute("UPDATE locations SET index_id = 1 WHERE id = 'default'", [])
            .expect("assigning the default location an index id");
    }

    // Happy path first, so the failure below is the only change.
    let before = list_locations_scoped(&tb.ctx(), "owner-tok").await.unwrap();
    assert!(!before.is_empty(), "the seed must produce a location");
    assert!(
        before.iter().any(|l| l.code.is_some()),
        "a location with an index id carries a code on the happy path"
    );

    {
        let (session, conn) = tb.ctx().resolve_scope("owner-tok").unwrap();
        let _ = session;
        let guard = conn.lock().unwrap();
        guard
            .execute_batch(
                "DROP INDEX idx_locations_tenant_index_id; \
                 ALTER TABLE locations DROP COLUMN index_id;",
            )
            .expect("dropping index_id and the index over it");
    }

    let err = list_locations_scoped(&tb.ctx(), "owner-tok")
        .await
        .expect_err("a failed code read must not return a blank code");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected the read failure to surface, got {err:?}"
    );
}

// -- O-M21: a store database that cannot be created is not a success --

/// A location whose store database could not be created must NOT come back as
/// a created location.
///
/// `create_location_profile_scoped` called `ctx.db_manager.create_store_db`
/// with a bare `let _ =` (`locations.rs:290`), so the `Result` — and with it
/// every cause — was dropped on the floor with no log at all. The profile row
/// was then written to the SESSION's store database and the command answered
/// `Ok(DTO)`.
///
/// # MEASURED on this tree, before the fix, by running this very test
///
/// With the fixture below the call returned
/// `Ok(LocationProfileDto { id: "loc-..-o-m21", .. })`, `list_locations_scoped`
/// then listed that id alongside `default`, and `store_db_exists` answered
/// `false`: a branch in the registry whose database was never
/// written. The merchant could pick it and could not use it, and the failure
/// only surfaced one command later, in `create_session` — whose
/// `open_store` error (`crates/kasirmu-bridge/src/auth.rs:1082-1085`) names the OPEN and says nothing
/// about the create that dropped the real cause.
///
/// # Why this fixture and not an unwritable data dir
///
/// A blocked data directory is refused EARLIER, by `resolve_scope`'s
/// `open_store` (`crates/kasirmu-bridge/src/ctx.rs:511-514`), so it never reaches the swallowed call —
/// a test built on it goes green against the bug. What reaches line 290 is a
/// store id the manager REFUSES while the session's own store db is open and
/// cached: `open_store` fast-paths on the cache (`platform/core/src/database/manager.rs:81-90`) and
/// never checks the id, then `create_store_db(<new id>)` fails on
/// `checked_store_db_path` (PC-1). The ids here carry `..`, which no id can
/// name and which `is_safe_store_id` rejects by construction — the state is
/// permanent and profile-independent, so the refusal is the same in debug and
/// release and no subscription row is involved.
///
/// The asserted pair is the contract: an `Err`, AND nothing that reads as a
/// created location (the DTO is not returned, no row was added, and the
/// product's own `store_db_exists` says the database is not there).
#[tokio::test]
async fn create_location_profile_refuses_when_the_store_db_cannot_be_created() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = TestBridge::new().with_conn(conn);

    // A store id that can never name a database file. It carries `..`, which
    // `StoreDatabaseManager::is_safe_store_id` refuses because the id is
    // interpolated straight into `store-<id>.sqlite`.
    let hostile_id = "loc-..-o-m21";
    assert!(
        !StoreDatabaseManager::is_safe_store_id(hostile_id),
        "the premise: this id must be one the manager refuses"
    );
    // The premise, checked against the very manager the command will use: the
    // creation failure is real, so a green test below cannot be a fixture that
    // quietly worked.
    let refusal = tb.db_manager().create_store_db(hostile_id);
    assert!(
        refusal.is_err(),
        "the premise: create_store_db must refuse this id, got {refusal:?}"
    );
    tb.sessions().write().unwrap().insert(
        "owner-tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // The list BEFORE the create, so the row count below is a comparison
    // rather than an assumption about the seed.
    let before = list_locations_scoped(&tb.ctx(), "owner-tok")
        .await
        .expect("the owner may list locations");

    let result = create_location_profile_scoped(
        &tb.ctx(),
        "owner-tok",
        &CreateLocationArgs {
            id: hostile_id.into(),
            name: "Refused Branch".into(),
            address: None,
            tax_id: None,
            currency: None,
            timezone: None,
        },
    )
    .await;

    // Release mode: without a paid tier, the quota gate refuses upstream at the
    // Free store quota (1 store, already taken by migration seed `default`),
    // exactly like create_location_profile_scoped_end_to_end_owner above.
    if !seeded_row_reaches_a_paid_tier() {
        match result {
            Err(BridgeError::Core { sub_kind, .. }) => {
                assert_eq!(
                    format!("{sub_kind:?}").to_lowercase(),
                    "subscriptionlimitexceeded",
                    "in release profile without a paid tier, Free quota refuses before store creation"
                );
            }
            other => panic!("expected Free quota rejection in release mode, got: {other:?}"),
        }
        assert!(
            !tb.ctx().db_manager.store_db_exists(hostile_id),
            "no store database was written in release mode"
        );
        let after = list_locations_scoped(&tb.ctx(), "owner-tok")
            .await
            .expect("the owner may still list locations");
        assert_eq!(after.len(), before.len());
        assert!(!after.iter().any(|l| l.id == hostile_id));
        return;
    }

    let err = result.expect_err(
        "a store database that could not be created must not be reported as a created location",
    );
    assert!(
        matches!(err, BridgeError::Internal(_)),
        "the refusal must be an Internal error carrying the creation failure, got {err:?}"
    );
    assert!(
        !tb.ctx().db_manager.store_db_exists(hostile_id),
        "no store database was written, so none may be reported as existing: {err:?}"
    );

    // The location must not exist afterwards either: before the fix this exact
    // fixture returned `Ok` AND `list_locations_scoped` returned the new id,
    // so this assertion is the one that failed.
    let after = list_locations_scoped(&tb.ctx(), "owner-tok")
        .await
        .expect("the owner may still list locations");
    assert_eq!(
        after.len(),
        before.len(),
        "a refused creation must not add a location row: before {before:?}, after {after:?}"
    );
    assert!(
        !after.iter().any(|l| l.id == hostile_id),
        "the refused id must not appear in the listing: {after:?}"
    );
}

// ── Slice 13: scoped location doors (exact gates + refusal + CRUD) ──

/// Seed a user whose role grants EXACTLY `permission` (no assignment row,
/// the legacy shape the resource gate does not scope-restrict) and a
/// session on the seeded `default` store. Returns the token.
fn slice13_exact_token(
    tb: &TestBridge,
    conn: &rusqlite::Connection,
    slug: &str,
    permission: &str,
) -> String {
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES (?1, ?2, 'slice13', ?3, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![
            format!("role-s13-{slug}"),
            format!("S13 {slug}"),
            format!("[\"{permission}\"]")
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?2, 'hash', ?3, ?4, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![
            format!("user-s13-{slug}"),
            format!("s13-{slug}"),
            format!("S13 {slug}"),
            format!("role-s13-{slug}")
        ],
    )
    .unwrap();
    let token = format!("s13-{slug}-tok");
    tb.sessions().write().unwrap().insert(
        token.clone(),
        SessionContext::new(
            format!("user-s13-{slug}"),
            format!("role-s13-{slug}"),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    token
}

fn slice13_bridge_seeded() -> (TestBridge, String, String) {
    let conn = crate::testing::temp_conn();
    // Tokens need the bridge for the session map; seed rows first with
    // placeholder-free ids, then register sessions after construction.
    let tb = TestBridge::new();
    let read = slice13_exact_token(&tb, &conn, "read", permissions::SETTINGS_READ);
    let edit = slice13_exact_token(&tb, &conn, "edit", permissions::SETTINGS_EDIT);
    let tb = tb.with_conn(conn);
    // with_conn keeps the session map, so the tokens above stay valid.
    (tb, read, edit)
}

fn slice13_update_args(id: &str, name: &str, timezone: &str) -> UpdateLocationArgs {
    UpdateLocationArgs {
        id: id.into(),
        name: name.into(),
        address: "1 Slice St".into(),
        tax_id: String::default(),
        currency: "IDR".into(),
        timezone: timezone.into(),
    }
}

fn slice13_create_args(id: &str) -> CreateLocationArgs {
    CreateLocationArgs {
        id: id.into(),
        name: "Slice13 Branch".into(),
        address: None,
        tax_id: None,
        currency: None,
        timezone: None,
    }
}

/// Seed a non-primary second location directly in the session store
/// (the scoped create door is quota-gated; its own leg is asserted
/// separately with the paid-tier guard the existing tests use).
fn slice13_seed_second(tb: &TestBridge, id: &str) {
    let conn = tb.db_manager().open_store("default").unwrap();
    let db = conn.lock().unwrap();
    Store::new(&db)
        .create_location_profile(&LocationProfile {
            id: id.into(),
            name: "Second".into(),
            address: "2 Slice St".into(),
            tax_id: String::default(),
            currency: "IDR".into(),
            timezone: "Asia/Jakarta".into(),
            is_primary: false,
            created_at: "2026-07-31T00:00:00.000Z".into(),
            updated_at: "2026-07-31T00:00:00.000Z".into(),
        })
        .unwrap();
}

#[tokio::test]
async fn slice13_locations_invalid_session_refuses_every_scoped_door() {
    let (tb, _read, _edit) = slice13_bridge_seeded();
    let ctx = tb.ctx();
    for token in ["bogus", ""] {
        let doors: Vec<Result<(), BridgeError>> = vec![
            list_locations_scoped(&ctx, token).await.map(|_| ()),
            get_location_profile_scoped(&ctx, token, "default")
                .await
                .map(|_| ()),
            get_primary_location_scoped(&ctx, token).await.map(|_| ()),
            create_location_profile_scoped(&ctx, token, &slice13_create_args("loc-x"))
                .await
                .map(|_| ()),
            update_location_profile_scoped(
                &ctx,
                token,
                &slice13_update_args("default", "X", "UTC"),
            )
            .await
            .map(|_| ()),
            set_primary_location_scoped(&ctx, token, "default")
                .await
                .map(|_| ()),
            delete_location_profile_scoped(&ctx, token, "default").await,
            get_location_ticket_prefix_scoped(&ctx, token, "default")
                .await
                .map(|_| ()),
            set_location_ticket_prefix_scoped(&ctx, token, "default", "S13")
                .await
                .map(|_| ()),
        ];
        for (i, door) in doors.into_iter().enumerate() {
            assert!(
                matches!(door, Err(BridgeError::InvalidSession)),
                "door {i} token {token:?}: {door:?}"
            );
        }
    }
    // The unscoped global read has no session to refuse.
    assert!(get_primary_location(&ctx).await.is_ok());
}

#[tokio::test]
async fn slice13_locations_exact_permission_gates() {
    let (tb, read, edit) = slice13_bridge_seeded();
    let ctx = tb.ctx();

    // READ-only: read doors answer (unknown/blank ids are read misses),
    // every write door denies and state is preserved.
    let before = list_locations_scoped(&ctx, &read).await.unwrap();
    assert!(before.iter().any(|l| l.id == "default" && l.is_primary));
    assert_eq!(
        get_location_profile_scoped(&ctx, &read, "default")
            .await
            .unwrap()
            .unwrap()
            .id,
        "default"
    );
    for id in ["ghost", "", "  "] {
        assert!(
            get_location_profile_scoped(&ctx, &read, id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            get_location_ticket_prefix_scoped(&ctx, &read, id)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert_eq!(
        get_primary_location_scoped(&ctx, &read)
            .await
            .unwrap()
            .unwrap()
            .id,
        "default"
    );
    let prefix_before = get_location_ticket_prefix_scoped(&ctx, &read, "default")
        .await
        .unwrap();
    for door in [
        create_location_profile_scoped(&ctx, &read, &slice13_create_args("loc-nope"))
            .await
            .map(|_| ()),
        update_location_profile_scoped(&ctx, &read, &slice13_update_args("default", "Nope", "UTC"))
            .await
            .map(|_| ()),
        set_primary_location_scoped(&ctx, &read, "default")
            .await
            .map(|_| ()),
        delete_location_profile_scoped(&ctx, &read, "default").await,
        set_location_ticket_prefix_scoped(&ctx, &read, "default", "NOPE")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(door, Err(BridgeError::PermissionDenied(_))),
            "read token write door: {door:?}"
        );
    }
    assert_eq!(
        list_locations_scoped(&ctx, &read).await.unwrap().len(),
        before.len()
    );
    assert_eq!(
        get_location_ticket_prefix_scoped(&ctx, &read, "default")
            .await
            .unwrap(),
        prefix_before
    );

    // EDIT-only: write door answers, every read door denies — exact
    // gates, not a hierarchy.
    let renamed = update_location_profile_scoped(
        &ctx,
        &edit,
        &slice13_update_args("default", "Edit Renamed", "Asia/Jakarta"),
    )
    .await
    .unwrap();
    assert_eq!(renamed.name, "Edit Renamed");
    for door in [
        list_locations_scoped(&ctx, &edit).await.map(|_| ()),
        get_location_profile_scoped(&ctx, &edit, "default")
            .await
            .map(|_| ()),
        get_primary_location_scoped(&ctx, &edit).await.map(|_| ()),
        get_location_ticket_prefix_scoped(&ctx, &edit, "default")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(door, Err(BridgeError::PermissionDenied(_))),
            "edit token read door: {door:?}"
        );
    }
}

#[tokio::test]
async fn slice13_locations_crud_round_trip() {
    let (tb, read, edit) = slice13_bridge_seeded();
    let ctx = tb.ctx();
    slice13_seed_second(&tb, "loc-s13");

    assert_eq!(list_locations_scoped(&ctx, &read).await.unwrap().len(), 2);
    assert_eq!(
        get_location_profile_scoped(&ctx, &read, "loc-s13")
            .await
            .unwrap()
            .unwrap()
            .name,
        "Second"
    );

    let updated = update_location_profile_scoped(
        &ctx,
        &edit,
        &slice13_update_args("loc-s13", "Second Renamed", "Asia/Makassar"),
    )
    .await
    .unwrap();
    assert_eq!(
        (updated.name.as_str(), updated.timezone.as_str()),
        ("Second Renamed", "Asia/Makassar")
    );

    // Ticket prefix: normalized on write, clearable, read back as stored.
    assert_eq!(
        set_location_ticket_prefix_scoped(&ctx, &edit, "loc-s13", " s13-a ")
            .await
            .unwrap(),
        Some("S13-A".to_string())
    );
    assert_eq!(
        get_location_ticket_prefix_scoped(&ctx, &read, "loc-s13")
            .await
            .unwrap(),
        Some("S13-A".to_string())
    );
    assert_eq!(
        set_location_ticket_prefix_scoped(&ctx, &edit, "loc-s13", "  ")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        get_location_ticket_prefix_scoped(&ctx, &read, "loc-s13")
            .await
            .unwrap(),
        None
    );

    // Primary swap both ways; exactly one primary throughout.
    let promoted = set_primary_location_scoped(&ctx, &edit, "loc-s13")
        .await
        .unwrap();
    assert!(promoted.is_primary);
    assert_eq!(
        get_primary_location_scoped(&ctx, &read)
            .await
            .unwrap()
            .unwrap()
            .id,
        "loc-s13"
    );
    assert!(
        !get_location_profile_scoped(&ctx, &read, "default")
            .await
            .unwrap()
            .unwrap()
            .is_primary
    );
    set_primary_location_scoped(&ctx, &edit, "default")
        .await
        .unwrap();
    assert_eq!(
        get_primary_location_scoped(&ctx, &read)
            .await
            .unwrap()
            .unwrap()
            .id,
        "default"
    );

    // Scoped create door: succeeds only where the seeded row reaches a
    // paid tier (debug shim); otherwise the Free quota refuses and no
    // row appears — same guard as the existing create tests.
    let created =
        create_location_profile_scoped(&ctx, &edit, &slice13_create_args("loc-s13-new")).await;
    if seeded_row_reaches_a_paid_tier() {
        let dto = created.unwrap();
        assert_eq!(
            (
                dto.id.as_str(),
                dto.currency.as_str(),
                dto.timezone.as_str(),
                dto.is_primary
            ),
            ("loc-s13-new", "USD", "UTC", false)
        );
        delete_location_profile_scoped(&ctx, &edit, "loc-s13-new")
            .await
            .unwrap();
    } else {
        assert!(created.is_err(), "Free quota must refuse a second location");
        assert!(
            get_location_profile_scoped(&ctx, &read, "loc-s13-new")
                .await
                .unwrap()
                .is_none()
        );
    }

    delete_location_profile_scoped(&ctx, &edit, "loc-s13")
        .await
        .unwrap();
    assert!(
        get_location_profile_scoped(&ctx, &read, "loc-s13")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(list_locations_scoped(&ctx, &read).await.unwrap().len(), 1);
    assert!(
        delete_location_profile_scoped(&ctx, &edit, "loc-s13")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn slice13_locations_validation_refusals_preserve_state() {
    let (tb, read, edit) = slice13_bridge_seeded();
    let ctx = tb.ctx();
    slice13_seed_second(&tb, "loc-s13");
    set_location_ticket_prefix_scoped(&ctx, &edit, "default", "S13-DUP")
        .await
        .unwrap();

    let mut bad_currency = slice13_update_args("loc-s13", "Second", "Asia/Jakarta");
    bad_currency.currency = "US".into();
    let mut blank_currency = slice13_update_args("loc-s13", "Second", "Asia/Jakarta");
    blank_currency.currency = String::default();
    for args in [
        slice13_update_args("loc-s13", "Second", "Europe/Berlin"),
        slice13_update_args("loc-s13", "Second", ""),
        bad_currency,
        blank_currency,
        slice13_update_args("ghost", "Second", "Asia/Jakarta"),
        slice13_update_args("", "Second", "Asia/Jakarta"),
        slice13_update_args("  ", "Second", "Asia/Jakarta"),
    ] {
        assert!(
            update_location_profile_scoped(&ctx, &edit, &args)
                .await
                .is_err(),
            "invalid update must refuse: {args:?}"
        );
    }
    for id in ["ghost", "", "  "] {
        assert!(set_primary_location_scoped(&ctx, &edit, id).await.is_err());
        assert!(
            delete_location_profile_scoped(&ctx, &edit, id)
                .await
                .is_err()
        );
        assert!(
            set_location_ticket_prefix_scoped(&ctx, &edit, id, "S13-X")
                .await
                .is_err()
        );
    }
    // Primary is undeletable; duplicate normalized prefix refuses.
    assert!(
        delete_location_profile_scoped(&ctx, &edit, "default")
            .await
            .is_err()
    );
    assert!(
        set_location_ticket_prefix_scoped(&ctx, &edit, "loc-s13", " s13-dup ")
            .await
            .is_err(),
        "duplicate normalized prefix must refuse"
    );
    // Create refusals: duplicate id, blank id, malformed currency —
    // quota/signature may refuse first in release, either way no row.
    let mut bad_ccy = slice13_create_args("loc-s13-badccy");
    bad_ccy.currency = Some("US".into());
    for args in [
        slice13_create_args("default"),
        slice13_create_args(""),
        bad_ccy,
    ] {
        assert!(
            create_location_profile_scoped(&ctx, &edit, &args)
                .await
                .is_err(),
            "invalid create must refuse: {args:?}"
        );
    }

    // Nothing moved.
    let second = get_location_profile_scoped(&ctx, &read, "loc-s13")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            second.name.as_str(),
            second.currency.as_str(),
            second.timezone.as_str(),
            second.is_primary
        ),
        ("Second", "IDR", "Asia/Jakarta", false)
    );
    assert_eq!(
        get_primary_location_scoped(&ctx, &read)
            .await
            .unwrap()
            .unwrap()
            .id,
        "default"
    );
    assert_eq!(list_locations_scoped(&ctx, &read).await.unwrap().len(), 2);
    assert_eq!(
        get_location_ticket_prefix_scoped(&ctx, &read, "loc-s13")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        get_location_ticket_prefix_scoped(&ctx, &read, "default")
            .await
            .unwrap(),
        Some("S13-DUP".to_string())
    );
    assert!(
        get_location_profile_scoped(&ctx, &read, "loc-s13-badccy")
            .await
            .unwrap()
            .is_none()
    );
}

// ── Slice 29e: location fault doors ─────────────────────────────────
//
// The slice-13 sweep pinned gates and CRUD, but no fault ever reached
// a location door: the `store db lock` arm of all nine scoped doors,
// the query-error closing lines, and the delete door's
// database-file-removal failure arm were unexercised. A fault
// swallowed as an empty location list would present a broken store
// as a tenant with no branches.

/// Every scoped location door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all nine.
/// The session store is `default` (the slice13 shape), and every
/// write names the seeded primary so the resource gate passes and
/// the fault under test is the one that answers.
async fn s29e_all_location_doors(
    tb: &TestBridge,
    read: &str,
    edit: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = tb.ctx();
    vec![
        (
            "list_locations",
            list_locations_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "get_location_profile",
            get_location_profile_scoped(&ctx, read, "default")
                .await
                .map(|_| ()),
        ),
        (
            "get_primary_location_scoped",
            get_primary_location_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "create_location_profile",
            create_location_profile_scoped(&ctx, edit, &slice13_create_args("loc-s29e"))
                .await
                .map(|_| ()),
        ),
        (
            "update_location_profile",
            update_location_profile_scoped(
                &ctx,
                edit,
                &slice13_update_args("default", "S29E", "UTC"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "set_primary_location",
            set_primary_location_scoped(&ctx, edit, "default")
                .await
                .map(|_| ()),
        ),
        (
            "delete_location_profile",
            delete_location_profile_scoped(&ctx, edit, "default").await,
        ),
        (
            "get_location_ticket_prefix",
            get_location_ticket_prefix_scoped(&ctx, read, "default")
                .await
                .map(|_| ()),
        ),
        (
            "set_location_ticket_prefix",
            set_location_ticket_prefix_scoped(&ctx, edit, "default", "S29E")
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s29e_poisoned_store_lock_is_internal_for_every_location_door() {
    let (tb, read, edit) = slice13_bridge_seeded();
    // Control: the same setup answers before the poison.
    assert!(list_locations_scoped(&tb.ctx(), &read).await.is_ok());
    let store_conn = tb.db_manager().open_store("default").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let doors = s29e_all_location_doors(&tb, &read, &edit).await;
    assert_eq!(doors.len(), 9, "every scoped location door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_broken_store_tables_refuse_not_empty_for_every_location_door() {
    // With the location and subscription tables gone, every scoped
    // door faults as a Core (Db) error — never an empty branch list,
    // and the create door writes no profile behind the fault.
    let (tb, read, edit) = slice13_bridge_seeded();
    {
        let store_conn = tb.db_manager().open_store("default").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS locations;
             DROP TABLE IF EXISTS tenant_subscription;",
        )
        .unwrap();
    }
    let doors = s29e_all_location_doors(&tb, &read, &edit).await;
    assert_eq!(doors.len(), 9, "every scoped location door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_delete_profile_with_unsafe_id_deletes_row_and_touches_no_file() {
    // A profile row whose id cannot name a store database (hand-edited
    // or legacy data): the row delete stands, the database-file
    // removal refuses the unsafe id before any filesystem call, and
    // the door still answers Ok — the profile is gone either way, and
    // no file outside the data directory was ever a candidate.
    let (tb, read, edit) = slice13_bridge_seeded();
    let hostile_id = "loc..s29e";
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name) VALUES (?1, 'Hostile')",
            [hostile_id],
        )
        .unwrap();
    }
    delete_location_profile_scoped(&tb.ctx(), &edit, hostile_id)
        .await
        .expect("the row delete stands even when file removal refuses the id");
    let after = list_locations_scoped(&tb.ctx(), &read).await.unwrap();
    assert!(
        !after.iter().any(|l| l.id == hostile_id),
        "the hostile profile row must be gone: {after:?}"
    );
}

#[tokio::test]
async fn s29e_broken_global_db_is_core_not_none_for_primary_location() {
    // The unscoped primary read: a broken global DB faults as Core.
    // Ok(None) would present it as a tenant with no primary branch.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations;")
        .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    let result = get_primary_location(&tb.ctx()).await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "a broken global DB must fault as Core, not read as no primary: {result:?}"
    );
}

// ── Slice 35d: subscription, resource-gate and code-read fault doors ──
//
// The slice-34 ranking left locations.rs one line short, with the
// uncovered regions clustered on fault arms no pin had reached: the
// missing/forged subscription refusals on create, the ADR #47 resource
// gate on set-primary/delete/ticket-prefix (only update was pinned),
// and the DTO code-read fault on every door except list.

#[tokio::test]
async fn s35d_create_location_missing_and_forged_subscription_refuse_and_write_nothing() {
    // Missing row: a store whose tenant_subscription row is gone must
    // refuse Internal naming the missing row — never fall through to a
    // quota decision made without a subscription, and never write the
    // profile or its store database behind the refusal.
    let (tb, read, edit) = slice13_bridge_seeded();
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let err = create_location_profile_scoped(&tb.ctx(), &edit, &slice13_create_args("loc-s35d"))
        .await
        .expect_err("a missing subscription row must refuse the create");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("default tenant subscription not found")),
        "missing subscription must refuse Internal naming the row: {err:?}"
    );
    assert!(
        !tb.ctx().db_manager.store_db_exists("loc-s35d"),
        "no store database may be created behind the refusal"
    );
    assert!(
        !list_locations_scoped(&tb.ctx(), &read)
            .await
            .unwrap()
            .iter()
            .any(|l| l.id == "loc-s35d"),
        "no profile row may be written behind the refusal"
    );

    // Forged row: a signature that does not verify refuses as Core
    // before the quota gate can read a tier off the row.
    let (tb, read, edit) = slice13_bridge_seeded();
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE tenant_subscription SET signature = 's35d-forged' \
             WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let err = create_location_profile_scoped(&tb.ctx(), &edit, &slice13_create_args("loc-s35d"))
        .await
        .expect_err("a forged subscription signature must refuse the create");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "forged signature must refuse as Core: {err:?}"
    );
    assert!(!tb.ctx().db_manager.store_db_exists("loc-s35d"));
    assert!(
        !list_locations_scoped(&tb.ctx(), &read)
            .await
            .unwrap()
            .iter()
            .any(|l| l.id == "loc-s35d"),
        "no profile row may be written behind the forged-row refusal"
    );
}

#[tokio::test]
async fn s35d_manager_of_other_location_denied_set_primary_delete_and_ticket_prefix() {
    // ADR #47 on the three location-named writes the update pin does
    // not reach: a manager assigned to loc-a holds settings:edit, so
    // only the resource gate can deny these — and the denial must
    // leave the primary flag and the stored prefix untouched.
    let conn = crate::testing::temp_conn();
    seed_location_scoped_manager(&conn, "loc-a");
    let tb = TestBridge::new().with_conn(conn);
    manager_session(&tb, "mgr-tok");
    {
        let store_conn = tb.db_manager().open_store("default").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "UPDATE locations SET ticket_prefix = 'KEEP' WHERE id = 'default'",
            [],
        )
        .unwrap();
    }
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "set_primary",
            set_primary_location_scoped(&ctx, "mgr-tok", "loc-b")
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_location_profile_scoped(&ctx, "mgr-tok", "loc-b").await,
        ),
        (
            "set_ticket_prefix",
            set_location_ticket_prefix_scoped(&ctx, "mgr-tok", "loc-b", "HACK")
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} for another manager's location must deny: {result:?}"
        );
    }
    let store_conn = tb.db_manager().open_store("default").unwrap();
    let db = store_conn.lock().unwrap();
    let (is_primary, prefix): (i64, String) = db
        .query_row(
            "SELECT is_primary, ticket_prefix FROM locations WHERE id = 'default'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(is_primary, 1, "the primary flag must not move");
    assert_eq!(prefix, "KEEP", "the stored prefix must not move");
}

#[tokio::test]
async fn s35d_unreadable_location_code_faults_every_dto_door() {
    // A corrupt (non-integer) index_id makes the Base62 code read
    // fault while the profile row itself still reads. Every door that
    // enriches a DTO must surface that fault as Core — a blank code
    // would be indistinguishable from a location never assigned one.
    // The list door already has this pin; these are its twins.
    let (tb, read, edit) = slice13_bridge_seeded();
    slice13_seed_second(&tb, "loc-s35d");
    {
        // The unscoped primary read talks to the GLOBAL database.
        let db = tb.ctx().lock_global().await;
        db.execute(
            "UPDATE locations SET index_id = 's35d-corrupt-global' WHERE id = 'default'",
            [],
        )
        .unwrap();
    }
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE locations SET index_id = 's35d-corrupt' WHERE id = 'default'",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE locations SET index_id = 's35d-corrupt-2' WHERE id = 'loc-s35d'",
            [],
        )
        .unwrap();
    }
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "get_primary_location",
            get_primary_location(&ctx).await.map(|_| ()),
        ),
        (
            "get_location_profile_scoped",
            get_location_profile_scoped(&ctx, &read, "default")
                .await
                .map(|_| ()),
        ),
        (
            "get_primary_location_scoped",
            get_primary_location_scoped(&ctx, &read).await.map(|_| ()),
        ),
        (
            "update_location_profile_scoped",
            update_location_profile_scoped(
                &ctx,
                &edit,
                &slice13_update_args("default", "Renamed", "Asia/Jakarta"),
            )
            .await
            .map(|_| ()),
        ),
        (
            "set_primary_location_scoped",
            set_primary_location_scoped(&ctx, &edit, "loc-s35d")
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "{door} over an unreadable code must fault as Core, not blank it: {result:?}"
        );
    }
    // The two write doors report the enrichment fault after their
    // write lands; both writes are idempotent, so a retry once the
    // code is repaired converges instead of compounding. Pin that
    // the writes landed rather than pretending they were refused.
    let conn = tb.db_manager().open_store("default").unwrap();
    let db = conn.lock().unwrap();
    let (name, primary_id): (String, String) = (
        db.query_row(
            "SELECT name FROM locations WHERE id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap(),
        db.query_row("SELECT id FROM locations WHERE is_primary = 1", [], |row| {
            row.get(0)
        })
        .unwrap(),
    );
    assert_eq!(name, "Renamed", "the update write landed before the fault");
    assert_eq!(
        primary_id, "loc-s35d",
        "the promotion landed before the fault"
    );
}

#[tokio::test]
async fn s35d_create_location_code_read_fault_after_insert_refuses_not_blank_code() {
    // The create door's DTO enrichment runs after the insert, under
    // the same store lock, so the only writer that can corrupt the
    // freshly allocated index_id in between is one already inside
    // the database — modelled here with a trigger, the same fault
    // injection the dropped-table pins use. The door must fault as
    // Core rather than answer a created location with a blank code.
    let (tb, _read, edit) = slice13_bridge_seeded();
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s35d_corrupt_index AFTER INSERT ON locations \
             WHEN NEW.id = 'loc-s35d-create' \
             BEGIN UPDATE locations SET index_id = 's35d-corrupt' \
             WHERE id = NEW.id; END;",
        )
        .unwrap();
    }
    let result =
        create_location_profile_scoped(&tb.ctx(), &edit, &slice13_create_args("loc-s35d-create"))
            .await;
    let conn = tb.db_manager().open_store("default").unwrap();
    let rows: i64 = {
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM locations WHERE id = 'loc-s35d-create'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    if !seeded_row_reaches_a_paid_tier() {
        // Release profile: the Free quota refuses before the insert,
        // so the trigger never fires and no row exists.
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "release Free quota must refuse the create: {result:?}"
        );
        assert_eq!(rows, 0, "quota refusal writes no row");
        return;
    }
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "a code that cannot be read after insert must fault as Core: {result:?}"
    );
    assert_eq!(
        rows, 1,
        "the insert landed; the fault is the enrichment, reported not hidden"
    );
}

#[tokio::test]
async fn s35d_ticket_prefix_read_back_fault_refuses_not_a_guessed_prefix() {
    // The set door returns the prefix AS STORED by reading it back.
    // If that read faults — here a trigger rewrites the column to a
    // blob the String read cannot decode, standing in for a corrupt
    // stored value — the door must fault as Core rather than echo
    // the caller's spelling as if it were stored.
    let (tb, read, edit) = slice13_bridge_seeded();
    let ctx = tb.ctx();
    assert_eq!(
        set_location_ticket_prefix_scoped(&ctx, &edit, "default", " keep ")
            .await
            .unwrap()
            .as_deref(),
        Some("KEEP"),
        "control: the stored prefix is normalized and read back"
    );
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s35d_blob_prefix AFTER UPDATE OF ticket_prefix \
             ON locations WHEN NEW.id = 'default' \
             BEGIN UPDATE locations SET ticket_prefix = X'FFFE' \
             WHERE id = NEW.id; END;",
        )
        .unwrap();
    }
    let err = set_location_ticket_prefix_scoped(&ctx, &edit, "default", "NEW")
        .await
        .expect_err("an unreadable stored prefix must refuse, not echo the input");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "read-back fault must surface as Core: {err:?}"
    );
    assert!(
        matches!(
            get_location_ticket_prefix_scoped(&ctx, &read, "default").await,
            Err(BridgeError::Core { .. })
        ),
        "the corrupt stored prefix must not read back as a guessed value"
    );
}

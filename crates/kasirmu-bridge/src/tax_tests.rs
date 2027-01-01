//! Unit tests for the tax-rate command doors.
//!
//! Mounted at the foot of `tax.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the re-exported DTOs, the delegating `run_*`
//! wrappers and the session-scoped operations directly. The DTO and
//! pure-body tests moved with the bodies to
//! `modules_tax::commands` (bridge ceiling bank, 2026-12-28); what
//! stays here is the door behaviour: permission gates, store
//! isolation, scoped CRUD/refusals, poisoned-lock and broken-table
//! faults, plus the wrapper error-mapping pin below.

use super::*;
use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;

// ── Scoped-command permission + isolation (Phase 5) ─────────────────

/// Seed the GLOBAL identity DB with an owner user (all permissions).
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

/// Unique per-test directory for the store sqlite files, returned with the
/// `ScratchDir` guard that owns it. Mirrors the harness's per-instance store
/// root (`testing.rs` builds one for the default `TestBridge` manager); a handle
/// is needed here only where a test must pre-seed a store database before
/// driving the scoped ops.
///
/// The guard travels with the path (the `(PathBuf, ScratchDir)` shape
/// `testing::unique_store_dir` established): the caller hands the manager both
/// and then keeps reading the databases it opens, so a guard bound here would
/// drop on return. Rooted under `target/test-scratch` rather than
/// `std::env::temp_dir()`, which on this project's Windows machines is the
/// MACHINE-level `C:\WINDOWS\TEMP` -- a directory an ordinary user can create
/// in but not delete from, so a stale entry made the create itself fail with
/// `os error 5`. `ScratchDir::new`'s per-call UUID replaces the
/// pid/nanos/counter triple, and its `Drop` removes what the bare
/// `scratch_dir` path leaked.
fn store_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-tax-tests");
    (scratch.path().to_path_buf(), scratch)
}

#[tokio::test]
async fn require_tax_permission_uses_global_identity_db() {
    // Users/roles are GLOBAL authentication records (ADR #4/#7); the
    // store-scoped DBs have no users, so a permission check against the
    // global DB must succeed for an owner while the store DB alone
    // would report "user not found".
    let conn = temp_conn();
    seed_owner_user(&conn);
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();

    assert!(
        require_tax_permission(&ctx, "user-owner", kasirmu_core::permissions::SETTINGS_READ)
            .await
            .is_ok()
    );
    assert!(
        require_tax_permission(&ctx, "user-owner", kasirmu_core::permissions::SETTINGS_EDIT)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn require_tax_permission_rejects_missing_user() {
    let conn = temp_conn();
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();

    assert!(matches!(
        require_tax_permission(
            &ctx,
            "missing-user",
            kasirmu_core::permissions::SETTINGS_READ
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn scoped_tax_command_rejects_invalid_session() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();

    let result = list_rates_scoped(&ctx, "missing-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_tax_command_denies_user_without_permission() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "store-cashier".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = bridge.ctx();

    // Cashier role lacks SETTINGS_READ → PermissionDenied from the
    // GLOBAL identity DB (not "user not found" from an empty store DB).
    let result = list_rates_scoped(&ctx, "cashier-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_tax_command_reads_only_the_session_store() {
    let conn = temp_conn();
    seed_owner_user(&conn);

    let (dir, _scratch) = store_dir();
    let db_manager = StoreDatabaseManager::new(dir, kasirmu_core::migrations::ALL);
    let bridge = TestBridge::new()
        .with_conn(conn)
        .with_db_manager(db_manager.clone());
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

    // Seed a tax rate ONLY into store A's database. The guard is
    // scoped to a block so it drops before the async commands below.
    {
        let store_a_conn = db_manager.open_store("store-a").unwrap();
        let store_a_db = store_a_conn.lock().unwrap();
        Store::new(&store_a_db)
            .create_tax_rate("Store A VAT", 1000, true, false)
            .unwrap();
    }

    let ctx = bridge.ctx();
    let store_a_rates = list_rates_scoped(&ctx, "store-a-token").await.unwrap();
    let store_b_rates = list_rates_scoped(&ctx, "store-b-token").await.unwrap();
    assert_eq!(store_a_rates.len(), 1);
    assert_eq!(store_a_rates[0].name, "Store A VAT");
    assert!(
        store_b_rates.is_empty(),
        "store B must not see store A tax data"
    );
}

#[tokio::test]
async fn scoped_tax_write_command_targets_only_the_session_store() {
    let conn = temp_conn();
    seed_owner_user(&conn);

    let bridge = TestBridge::new().with_conn(conn);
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
    let ctx = bridge.ctx();

    let created = create_rate_scoped(
        &ctx,
        "store-a-token",
        &CreateTaxRateArgs {
            name: "A-only".into(),
            rate_bps: 500,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(created.name, "A-only");

    let store_b_rates = list_rates_scoped(&ctx, "store-b-token").await.unwrap();
    assert!(
        store_b_rates.is_empty(),
        "writes scoped to store A must not leak into store B"
    );
}

// ── Slice 13: scoped tax doors (exact gates + refusal + CRUD) ───────

fn slice13_create_args(name: &str, rate_bps: i64) -> CreateTaxRateArgs {
    CreateTaxRateArgs {
        name: name.into(),
        rate_bps,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
    }
}

fn slice13_update_args(id: &str, name: &str, rate_bps: i64) -> UpdateTaxRateArgs {
    UpdateTaxRateArgs {
        id: id.into(),
        name: name.into(),
        rate_bps,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
    }
}

#[tokio::test]
async fn slice13_tax_invalid_session_refuses_every_door() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    for token in ["bogus", ""] {
        let doors: Vec<Result<(), BridgeError>> = vec![
            list_rates_scoped(&ctx, token).await.map(|_| ()),
            create_rate_scoped(&ctx, token, &slice13_create_args("VAT", 1100))
                .await
                .map(|_| ()),
            update_rate_scoped(&ctx, token, &slice13_update_args("x", "VAT", 1100))
                .await
                .map(|_| ()),
            delete_rate_scoped(&ctx, token, "x").await,
            dependency_counts_scoped(&ctx, token, "x").await.map(|_| ()),
            list_category_rates_scoped(&ctx, token).await.map(|_| ()),
            set_category_rates_scoped(
                &ctx,
                token,
                &SetCategoryTaxRatesArgs {
                    category_id: "cat".into(),
                    tax_rate_ids: vec![],
                },
            )
            .await,
            rounding_modes_scoped(&ctx, token, &["x".to_string()])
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
}

#[tokio::test]
async fn slice13_tax_exact_permission_gates() {
    let bridge = TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();

    // READ-only: every read door answers, every write door denies.
    assert!(list_rates_scoped(&ctx, &read).await.unwrap().is_empty());
    // 516ec660b routed this door through modules_tax, which REFUSES an unknown
    // id with a typed NotFound instead of answering zeros for a rate that does
    // not exist (the pre-refactor bridge-local helper answered zeros). The gate
    // is what this test pins: a READ-only session reaches the door and gets the
    // module's answer -- here, the honest NotFound.
    assert!(matches!(
        dependency_counts_scoped(&ctx, &read, "ghost").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(
        list_category_rates_scoped(&ctx, &read)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        rounding_modes_scoped(&ctx, &read, &["ghost".to_string()])
            .await
            .unwrap()
            .get("ghost"),
        Some(&None)
    );
    for door in [
        create_rate_scoped(&ctx, &read, &slice13_create_args("Nope", 100))
            .await
            .map(|_| ()),
        update_rate_scoped(&ctx, &read, &slice13_update_args("x", "Nope", 100))
            .await
            .map(|_| ()),
        delete_rate_scoped(&ctx, &read, "x").await,
        set_category_rates_scoped(
            &ctx,
            &read,
            &SetCategoryTaxRatesArgs {
                category_id: "cat".into(),
                tax_rate_ids: vec![],
            },
        )
        .await,
    ] {
        assert!(
            matches!(door, Err(BridgeError::PermissionDenied(_))),
            "read token write door: {door:?}"
        );
    }
    assert!(
        list_rates_scoped(&ctx, &read).await.unwrap().is_empty(),
        "denied writes must not create state"
    );

    // EDIT-only: the write door answers, every read door denies — the
    // gates are exact, not a read/write hierarchy.
    let made = create_rate_scoped(&ctx, &edit, &slice13_create_args("Edit VAT", 1100))
        .await
        .unwrap();
    assert_eq!(made.name, "Edit VAT");
    for door in [
        list_rates_scoped(&ctx, &edit).await.map(|_| ()),
        dependency_counts_scoped(&ctx, &edit, &made.id)
            .await
            .map(|_| ()),
        list_category_rates_scoped(&ctx, &edit).await.map(|_| ()),
        rounding_modes_scoped(&ctx, &edit, std::slice::from_ref(&made.id))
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
async fn slice13_tax_crud_round_trip_and_category_assignment() {
    let bridge = TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();

    let mut a_args = slice13_create_args("Alpha", 1100);
    a_args.is_default = true;
    let a = create_rate_scoped(&ctx, &edit, &a_args).await.unwrap();
    let b = create_rate_scoped(&ctx, &edit, &slice13_create_args("Beta", 500))
        .await
        .unwrap();
    assert_eq!(list_rates_scoped(&ctx, &read).await.unwrap().len(), 2);

    let mut upd = slice13_update_args(&a.id, "Alpha Renamed", 1200);
    upd.is_inclusive = true;
    let updated = update_rate_scoped(&ctx, &edit, &upd).await.unwrap();
    assert_eq!(
        (
            updated.name.as_str(),
            updated.rate_bps,
            updated.is_inclusive
        ),
        ("Alpha Renamed", 1200, true)
    );

    // Category assignment round-trip (category seeded in the session store).
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_category("cat-s13", "Slice13", "#000000", "tag")
            .unwrap();
        db.execute(
            "UPDATE tax_rates SET rounding_mode = 'truncate' WHERE id = ?1",
            [&a.id],
        )
        .unwrap();
    }
    set_category_rates_scoped(
        &ctx,
        &edit,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-s13".into(),
            tax_rate_ids: vec![a.id.clone(), b.id.clone()],
        },
    )
    .await
    .unwrap();
    let rows = list_category_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].category_id, "cat-s13");
    let mut assigned = rows[0].tax_rate_ids.clone();
    assigned.sort();
    let mut want = vec![a.id.clone(), b.id.clone()];
    want.sort();
    assert_eq!(assigned, want);
    let counts = dependency_counts_scoped(&ctx, &read, &a.id).await.unwrap();
    assert_eq!(
        (counts.products, counts.categories, counts.sale_lines),
        (0, 1, 0)
    );

    // Replace semantics: assigning only B detaches A.
    set_category_rates_scoped(
        &ctx,
        &edit,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-s13".into(),
            tax_rate_ids: vec![b.id.clone()],
        },
    )
    .await
    .unwrap();
    let rows = list_category_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(rows[0].tax_rate_ids, vec![b.id.clone()]);

    // 516ec660b / the module-level `refuse_garbled_id` ruling: a BLANK id in a
    // rate-id list is a Validation refusal, not a silent None. A well-formed but
    // unknown id still answers None (nothing to round).
    let modes = rounding_modes_scoped(&ctx, &read, &[a.id.clone(), "ghost".to_string()])
        .await
        .unwrap();
    assert_eq!(
        modes.get(&a.id),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::Truncate))
    );
    assert_eq!(modes.get("ghost"), Some(&None));
    assert!(matches!(
        rounding_modes_scoped(&ctx, &read, &[String::default()]).await,
        Err(BridgeError::Core { .. })
    ));
    // A blank id is not an unknown id: modules_tax refuses garbled
    // spellings for the whole batch, so a misspelled rate carrying a
    // statutory directive cannot silently read as "preference applies".
    let err = rounding_modes_scoped(&ctx, &read, &[a.id.clone(), String::default()])
        .await
        .expect_err("blank rate id must refuse the whole batch");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                message,
            } if message.contains("rate_ids")
        ),
        "blank rate id must be Core/Validation naming rate_ids: {err:?}"
    );

    // Delete archives: gone from list, junction cleaned, second delete and
    // update of the archived row refuse like an unknown id.
    delete_rate_scoped(&ctx, &edit, &b.id).await.unwrap();
    let left = list_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, a.id);
    assert!(
        list_category_rates_scoped(&ctx, &read)
            .await
            .unwrap()
            .is_empty(),
        "archiving detaches category assignments"
    );
    assert!(delete_rate_scoped(&ctx, &edit, &b.id).await.is_err());
    assert!(
        update_rate_scoped(&ctx, &edit, &slice13_update_args(&b.id, "Zombie", 1))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn slice13_tax_validation_refusals_preserve_state() {
    let bridge = TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();
    let seed = create_rate_scoped(&ctx, &edit, &slice13_create_args("Seed", 1100))
        .await
        .unwrap();
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_category("cat-s13", "Slice13", "#000000", "tag")
            .unwrap();
    }
    set_category_rates_scoped(
        &ctx,
        &edit,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-s13".into(),
            tax_rate_ids: vec![seed.id.clone()],
        },
    )
    .await
    .unwrap();

    let mut both_scopes = slice13_create_args("Both", 100);
    both_scopes.legal_entity_id = Some("ent".into());
    both_scopes.location_id = Some("default".into());
    let mut ghost_location = slice13_create_args("GhostLoc", 100);
    ghost_location.location_id = Some("ghost-location".into());
    let mut bad_window = slice13_create_args("Window", 100);
    bad_window.effective_from = Some("2026-12-31".into());
    bad_window.effective_to = Some("2026-01-01".into());
    let mut malformed_window = slice13_create_args("Window2", 100);
    malformed_window.effective_from = Some("31-12-2026".into());
    for args in [
        slice13_create_args("", 100),
        slice13_create_args("   ", 100),
        slice13_create_args("Neg", -1),
        slice13_create_args("Huge", 1_000_001),
        both_scopes,
        ghost_location,
        bad_window,
        malformed_window,
    ] {
        assert!(
            create_rate_scoped(&ctx, &edit, &args).await.is_err(),
            "invalid create must refuse: {args:?}"
        );
    }

    for args in [
        slice13_update_args(&seed.id, "", 100),
        slice13_update_args(&seed.id, "Seed", -5),
        slice13_update_args(&seed.id, "Seed", 1_000_001),
        slice13_update_args("ghost", "Seed", 100),
        slice13_update_args("", "Seed", 100),
        slice13_update_args("  ", "Seed", 100),
    ] {
        assert!(
            update_rate_scoped(&ctx, &edit, &args).await.is_err(),
            "invalid update must refuse: {args:?}"
        );
    }
    for id in ["ghost", "", "  "] {
        assert!(delete_rate_scoped(&ctx, &edit, id).await.is_err());
        // 516ec660b: dependency counts are a REFUSAL for an unknown id, not a
        // zero read -- the door now routes through modules_tax, which answers a
        // typed NotFound rather than zeros for a rate that does not exist. A
        // blank or padded id is a Validation refusal; both are errors, and the
        // point of the row is that the READ door does not fabricate a count.
        assert!(
            dependency_counts_scoped(&ctx, &read, id).await.is_err(),
            "dependency counts must refuse {id:?} rather than answer zeros"
        );
    }
    for ids in [
        vec!["ghost".to_string()],
        vec![String::default()],
        vec![seed.id.clone(), "ghost".to_string()],
    ] {
        assert!(
            set_category_rates_scoped(
                &ctx,
                &edit,
                &SetCategoryTaxRatesArgs {
                    category_id: "cat-s13".into(),
                    tax_rate_ids: ids,
                },
            )
            .await
            .is_err(),
            "unknown/blank rate id must refuse the whole assignment"
        );
    }

    // Nothing moved: one seed row, original fields, original assignment.
    let rows = list_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].name.as_str(), rows[0].rate_bps), ("Seed", 1100));
    let cat_rows = list_category_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(cat_rows.len(), 1);
    assert_eq!(cat_rows[0].tax_rate_ids, vec![seed.id.clone()]);
}

/// Argument-trust residual: the scope arm is caller-supplied, so create
/// and update must resource-gate it — a location-scoped `settings:edit`
/// holder may author only their own location's rates, not another
/// location's, another entity's, or the tenant-global arm (which is
/// org-wide and requires organization coverage).
#[tokio::test]
async fn tax_create_update_refuse_scope_arm_outside_assignment() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    let tb = TestBridge::new();
    let edit = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        Store::new(&global)
            .set_assignment(
                "user-pin-settings:edit",
                "role-pin-settings:edit",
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
    // The session store DB needs the caller's location row for the
    // control create to pass core scope-target validation.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-pin', 'Pin', '', '', 'USD', 'UTC', 0, 'x', 'x'),
                    ('other-location', 'Other', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    let create = |legal_entity_id: Option<&str>, location_id: Option<&str>| CreateTaxRateArgs {
        name: "Scoped VAT".into(),
        rate_bps: 1100,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: legal_entity_id.map(str::to_string),
        location_id: location_id.map(str::to_string),
        effective_from: None,
        effective_to: None,
    };

    // Control: the caller's own location arm lands.
    let made = create_rate_scoped(&ctx, &edit, &create(None, Some("store-pin")))
        .await
        .unwrap();
    // Another location, another entity, and the global arm all refuse.
    for args in [
        create(None, Some("other-location")),
        create(Some("other-entity"), None),
        create(None, None),
    ] {
        assert!(
            matches!(
                create_rate_scoped(&ctx, &edit, &args).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "create scope arm outside assignment must refuse: {:?} {:?}",
            args.legal_entity_id,
            args.location_id
        );
    }
    let update = |legal_entity_id: Option<&str>, location_id: Option<&str>| UpdateTaxRateArgs {
        id: made.id.clone(),
        name: "Scoped VAT 2".into(),
        rate_bps: 1200,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: legal_entity_id.map(str::to_string),
        location_id: location_id.map(str::to_string),
        effective_from: None,
        effective_to: None,
    };
    for args in [
        update(None, Some("other-location")),
        update(Some("other-entity"), None),
        update(None, None),
    ] {
        assert!(
            matches!(
                update_rate_scoped(&ctx, &edit, &args).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "update scope arm outside assignment must refuse: {:?} {:?}",
            args.legal_entity_id,
            args.location_id
        );
    }
    // Moving ANOTHER location's rate into the caller's arm is still a
    // write to that location's rate: the stored arm is gated too.
    let foreign = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let foreign = Store::new(&db)
            .create_tax_rate_scoped(
                "Foreign VAT",
                900,
                false,
                false,
                &kasirmu_core::db::tax::TaxRateScope::Location("other-location".into()),
                &kasirmu_core::db::tax::TaxRateWindow::default(),
            )
            .unwrap();
        // A second foreign rate, so deleting the first is not stopped
        // by the last-covering-rate guard: only the scope gate may refuse.
        Store::new(&db)
            .create_tax_rate_scoped(
                "Foreign VAT spare",
                900,
                false,
                false,
                &kasirmu_core::db::tax::TaxRateScope::Location("other-location".into()),
                &kasirmu_core::db::tax::TaxRateWindow::default(),
            )
            .unwrap();
        foreign
    };
    let mut steal = update(None, Some("store-pin"));
    steal.id = foreign.id.clone();
    assert!(
        matches!(
            update_rate_scoped(&ctx, &edit, &steal).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "update must gate the rate's stored scope arm, not only the new one"
    );
    // Control: staying in the caller's location arm still updates.
    update_rate_scoped(&ctx, &edit, &update(None, Some("store-pin")))
        .await
        .unwrap();
    // Delete gates the stored arm too: archiving another location's
    // rate is refused even though a spare keeps that tier covered.
    assert!(
        matches!(
            delete_rate_scoped(&ctx, &edit, &foreign.id).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "delete must gate the rate's stored scope arm"
    );
    // Deleting a rate inside the caller's arm still works.
    let mut spare = create(None, Some("store-pin"));
    spare.name = "Spare VAT".into();
    create_rate_scoped(&ctx, &edit, &spare).await.unwrap();
    delete_rate_scoped(&ctx, &edit, &made.id).await.unwrap();
}

// ── Slice 29e: tax fault doors ──────────────────────────────────────
//
// The slice-13 sweep pinned gates and CRUD, but no fault ever reached a
// tax door: the `store db lock` arm of all eight scoped doors and the
// query-error closing lines were unexercised. A fault swallowed as an
// empty rate list (or misreported as a denial) would present a broken
// store as a store with no tax configured.

/// Every scoped tax door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all eight.
async fn s29e_all_tax_doors(
    bridge: &TestBridge,
    read: &str,
    edit: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "list_rates",
            list_rates_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "create_rate",
            create_rate_scoped(&ctx, edit, &slice13_create_args("S29E VAT", 1100))
                .await
                .map(|_| ()),
        ),
        (
            "update_rate",
            update_rate_scoped(&ctx, edit, &slice13_update_args("rate-x", "S29E", 1100))
                .await
                .map(|_| ()),
        ),
        (
            "delete_rate",
            delete_rate_scoped(&ctx, edit, "rate-x").await,
        ),
        (
            "dependency_counts",
            dependency_counts_scoped(&ctx, read, "rate-x")
                .await
                .map(|_| ()),
        ),
        (
            "list_category_rates",
            list_category_rates_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "set_category_rates",
            set_category_rates_scoped(
                &ctx,
                edit,
                &SetCategoryTaxRatesArgs {
                    category_id: "cat-x".into(),
                    tax_rate_ids: vec![],
                },
            )
            .await,
        ),
        (
            "rounding_modes",
            rounding_modes_scoped(&ctx, read, &["rate-x".to_string()])
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s29e_poisoned_store_lock_is_internal_for_every_tax_door() {
    let bridge = TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    // Control: the same setup answers before the poison.
    assert!(list_rates_scoped(&bridge.ctx(), &read).await.is_ok());
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let doors = s29e_all_tax_doors(&bridge, &read, &edit).await;
    assert_eq!(doors.len(), 8, "every scoped tax door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_broken_store_tables_refuse_not_empty_for_every_tax_door() {
    // With the tax tables gone, every scoped door faults as a Core (Db)
    // error. An Ok(empty) here would present a broken store DB as a
    // store with no tax rates configured.
    let bridge = TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS tax_rates;
             DROP TABLE IF EXISTS categories;
             DROP TABLE IF EXISTS product_taxes;
             DROP TABLE IF EXISTS category_taxes;
             DROP TABLE IF EXISTS sale_lines;",
        )
        .unwrap();
    }
    let doors = s29e_all_tax_doors(&bridge, &read, &edit).await;
    assert_eq!(doors.len(), 8, "every scoped tax door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_broken_identity_db_is_core_not_a_denial_at_the_tax_gate() {
    // The gate distinguishes "no grant" (PermissionDenied) from "the
    // identity DB cannot answer" (Core): collapsing the second into
    // the first would tell an operator to fix permissions when the
    // database is broken.
    let conn = temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let result = require_tax_permission(
        &bridge.ctx(),
        "user-x",
        kasirmu_core::permissions::SETTINGS_READ,
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "a broken identity DB must fault as Core, not deny: {result:?}"
    );
}

// ── slice 34a: window-only routing, unassigned categories, both-set update ──

/// Both scope ids on UPDATE refuse as mutually exclusive through the
/// scoped door (not only on create), and the stored rate is untouched.
#[tokio::test]
async fn s34a_update_with_both_scope_ids_refuses_and_preserves_the_rate() {
    let bridge = TestBridge::new();
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let ctx = bridge.ctx();
    let seed = create_rate_scoped(&ctx, &edit, &slice13_create_args("Seed", 1100))
        .await
        .unwrap();
    // Scope the caller to one location after seeding: if the both-set
    // arm let the write through to the stored-scope gate, the global
    // seed would refuse as PermissionDenied instead — so the
    // mutual-exclusion error below pins the authorize layer itself.
    {
        use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
        let global = ctx.lock_global().await;
        Store::new(&global)
            .set_assignment(
                "user-pin-settings:edit",
                "role-pin-settings:edit",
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

    let mut both = slice13_update_args(&seed.id, "Both", 100);
    both.legal_entity_id = Some("ent".into());
    both.location_id = Some("default".into());
    let err = update_rate_scoped(&ctx, &edit, &both)
        .await
        .expect_err("both scope ids must refuse");
    assert!(
        matches!(&err, BridgeError::Core { message, .. }
            if message.contains("mutually exclusive")),
        "both-set update must name the mutual exclusion: {err:?}"
    );

    let rows = list_rates_scoped(&ctx, &read).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].name.as_str(), rows[0].rate_bps), ("Seed", 1100));
}

// ── Bridge wrapper: module CoreError -> wire variant ────────────────

/// The delegating `run_*` wrappers map the module's typed `CoreError`
/// onto the exact `BridgeError::Core` variant — same discriminator,
/// same message — the bodies produced before they moved to
/// `modules_tax::commands`.
#[test]
fn tax_bridge_wrapper_maps_validation_to_core_with_discriminator() {
    let conn = temp_conn();
    let mut both = slice13_create_args("Bad", 100);
    both.legal_entity_id = Some("ent-1".into());
    both.location_id = Some("default".into());
    let err = run_create_tax_rate(&conn, &both).unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                message,
            } if message.contains("mutually exclusive")
        ),
        "both-set create must stay Core/Validation on the wire: {err:?}"
    );
}

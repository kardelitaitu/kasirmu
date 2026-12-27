//! Unit tests for the tax-rate command bodies (Wave-A test relocation:
//! moved out of `apps/desktop-client/src/commands/tax_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `tax.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs, the five `run_*` bodies and the
//! session-scoped operations directly. The desktop file exercised the
//! same behaviour through `AppState` + a Tauri mock app; here the scoped
//! calls go straight to the bridge fns over a `TestBridge` context (the
//! crate's `testing` harness), the permission-gate tests seed the global
//! identity DB exactly as before, and the store-isolation tests use the
//! harness's per-instance store directory instead of a tempdir handle.
//! Error assertions are the 1:1 `AppError` -> `BridgeError` rename.

use super::*;
use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;

// ── TaxRateDto ──────────────────────────────────────────────────────

#[test]
fn tax_rate_dto_debug() {
    let dto = TaxRateDto {
        id: "t1".into(),
        name: "VAT".into(),
        rate_bps: 1100,
        is_default: true,
        is_inclusive: false,
        display_rate: "11.00%".into(),
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
        scope: None,
        window: None,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("VAT"));
    assert!(d.contains("1100"));
}

#[test]
fn tax_rate_dto_serialize() {
    let dto = TaxRateDto {
        id: "t2".into(),
        name: "GST".into(),
        rate_bps: 1000,
        is_default: false,
        is_inclusive: true,
        display_rate: "10.00%".into(),
        created_at: "2025-02-01".into(),
        updated_at: "2025-02-01".into(),
        scope: None,
        window: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "GST");
    assert_eq!(json["is_inclusive"].as_bool(), Some(true));
}

// ── CreateTaxRateArgs ───────────────────────────────────────────────

#[test]
fn create_tax_rate_args_deserialize_camel_case() {
    // Wire contract is camelCase (frontend sends rateBps/isDefault/...).
    let json = r##"{"name":"VAT","rateBps":1100,"isDefault":true,"isInclusive":false}"##;
    let args: CreateTaxRateArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "VAT");
    assert_eq!(args.rate_bps, 1100);
    assert!(args.is_default);
    assert!(!args.is_inclusive);
}

#[test]
fn create_tax_rate_args_debug() {
    let args = CreateTaxRateArgs {
        name: "T".into(),
        rate_bps: 500,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('T'));
}

// ── UpdateTaxRateArgs ───────────────────────────────────────────────

#[test]
fn update_tax_rate_args_deserialize_camel_case() {
    let json =
        r##"{"id":"t1","name":"VAT Updated","rateBps":1200,"isDefault":false,"isInclusive":true}"##;
    let args: UpdateTaxRateArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "t1");
    assert_eq!(args.rate_bps, 1200);
    assert!(args.is_inclusive);
}

#[test]
fn update_tax_rate_args_debug() {
    let args = UpdateTaxRateArgs {
        id: "x".into(),
        name: "N".into(),
        rate_bps: 0,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('N'));
}

// ── SetCategoryTaxRatesArgs ─────────────────────────────────────────

#[test]
fn set_category_tax_rates_args_deserialize() {
    let json = r##"{"category_id":"cat1","tax_rate_ids":["t1","t2"]}"##;
    let args: SetCategoryTaxRatesArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.category_id, "cat1");
    assert_eq!(args.tax_rate_ids, vec!["t1", "t2"]);
}

#[test]
fn set_category_tax_rates_args_deserialize_empty() {
    let json = r##"{"category_id":"cat2","tax_rate_ids":[]}"##;
    let args: SetCategoryTaxRatesArgs = serde_json::from_str(json).unwrap();
    assert!(args.tax_rate_ids.is_empty());
}

#[test]
fn set_category_tax_rates_args_debug() {
    let args = SetCategoryTaxRatesArgs {
        category_id: "c".into(),
        tax_rate_ids: vec!["t1".into()],
    };
    let d = format!("{args:?}");
    assert!(d.contains('c'));
}

// ── CategoryTaxRateRow ──────────────────────────────────────────────

#[test]
fn category_tax_rate_row_debug() {
    let row = CategoryTaxRateRow {
        category_id: "cat1".into(),
        tax_rate_ids: vec!["t1".into()],
    };
    let d = format!("{row:?}");
    assert!(d.contains("cat1"));
}

#[test]
fn category_tax_rate_row_serialize() {
    let row = CategoryTaxRateRow {
        category_id: "cat2".into(),
        tax_rate_ids: vec![],
    };
    let json = serde_json::to_value(&row).unwrap();
    assert_eq!(json["category_id"], "cat2");
    assert!(json["tax_rate_ids"].as_array().unwrap().is_empty());
}

// -- scoped tax authoring + DTO join (B1, Option B side-channel) ------

#[test]
fn create_tax_rate_args_deserialize_scope_fields() {
    let json = r##"{"name":"PBJT","rateBps":1100,"isDefault":false,"isInclusive":false,"legalEntityId":"ent-1","effectiveFrom":"2026-01-01","effectiveTo":"2026-12-31"}"##;
    let args: CreateTaxRateArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.legal_entity_id.as_deref(), Some("ent-1"));
    assert!(args.location_id.is_none());
    assert_eq!(args.effective_from.as_deref(), Some("2026-01-01"));
    assert_eq!(args.effective_to.as_deref(), Some("2026-12-31"));
}

#[test]
fn create_tax_rate_args_without_scope_fields_stay_none() {
    // Legacy callers send no scope keys; they must keep working unchanged.
    let json = r##"{"name":"VAT","rateBps":1100,"isDefault":true,"isInclusive":false}"##;
    let args: CreateTaxRateArgs = serde_json::from_str(json).unwrap();
    assert!(
        args.legal_entity_id.is_none()
            && args.location_id.is_none()
            && args.effective_from.is_none()
            && args.effective_to.is_none()
    );
}

#[test]
fn scoped_create_round_trips_scope_and_window() {
    let conn = temp_conn();
    // The migration seed provides location 'default' and (20260908
    // backfill) the entity 'default:default-legal-entity' the scope
    // target validation checks against.
    let created = run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "PBJT Loc".into(),
            rate_bps: 1100,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: Some("default".into()),
            effective_from: Some("2026-01-01".into()),
            effective_to: Some("2026-12-31".into()),
        },
    )
    .unwrap();
    let scope = created.scope.as_ref().expect("scoped create carries scope");
    assert_eq!(scope.scope, "location");
    assert_eq!(scope.location_id.as_deref(), Some("default"));
    let window = created.window.as_ref().unwrap();
    assert_eq!(window.effective_from.as_deref(), Some("2026-01-01"));
    assert_eq!(window.effective_to.as_deref(), Some("2026-12-31"));
    // The stored row agrees with the DTO (the core scoped fn round-trips).
    let store = Store::new(&conn);
    let stored = store
        .tax_rate_scope(&created.id)
        .unwrap()
        .expect("active scoped row carries a scope");
    assert!(matches!(
        stored,
        kasirmu_core::db::tax::TaxRateScope::Location(_)
    ));
}

#[test]
fn create_tax_rate_args_reject_both_scope_targets() {
    let conn = temp_conn();
    let err = run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "Bad".into(),
            rate_bps: 100,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: Some("ent-1".into()),
            location_id: Some("default".into()),
            effective_from: None,
            effective_to: None,
        },
    )
    .unwrap_err();
    match err {
        BridgeError::Core { message, .. } => {
            assert!(message.contains("mutually exclusive"), "got: {message}");
        }
        other => panic!("expected a typed validation error, got {other:?}"),
    }
}

#[test]
fn legacy_create_without_scope_fields_writes_the_global_arm() {
    let conn = temp_conn();
    let created = run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "VAT".into(),
            rate_bps: 500,
            is_default: true,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
        },
    )
    .unwrap();
    assert_eq!(created.scope.as_ref().unwrap().scope, "global");
    assert!(created.window.as_ref().unwrap().effective_from.is_none());
}

#[test]
fn list_tax_rates_dto_joins_scope_and_window() {
    let conn = temp_conn();
    run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "Ent".into(),
            rate_bps: 900,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: Some("default:default-legal-entity".into()),
            location_id: None,
            effective_from: Some("2026-02-01".into()),
            effective_to: None,
        },
    )
    .unwrap();
    run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "Glob".into(),
            rate_bps: 100,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
        },
    )
    .unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 2);
    let ent = rows.iter().find(|r| r.name == "Ent").unwrap();
    assert_eq!(ent.scope.as_ref().unwrap().scope, "legal_entity");
    assert_eq!(
        ent.scope.as_ref().unwrap().legal_entity_id.as_deref(),
        Some("default:default-legal-entity")
    );
    assert_eq!(
        ent.window.as_ref().unwrap().effective_from.as_deref(),
        Some("2026-02-01")
    );
    let glob = rows.iter().find(|r| r.name == "Glob").unwrap();
    assert_eq!(glob.scope.as_ref().unwrap().scope, "global");
    assert!(glob.window.as_ref().unwrap().effective_from.is_none());
}

#[test]
fn scoped_update_moves_tier_and_window() {
    let conn = temp_conn();
    let created = run_create_tax_rate(
        &conn,
        &CreateTaxRateArgs {
            name: "Loc".into(),
            rate_bps: 700,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: Some("default".into()),
            effective_from: None,
            effective_to: None,
        },
    )
    .unwrap();
    // Tier move: location -> legal entity. The vacated location tier's
    // default silently empties (documented F1 surfacing debt).
    let updated = run_update_tax_rate(
        &conn,
        &UpdateTaxRateArgs {
            id: created.id.clone(),
            name: "Loc moved".into(),
            rate_bps: 800,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: Some("default:default-legal-entity".into()),
            location_id: None,
            effective_from: Some("2026-03-01".into()),
            effective_to: None,
        },
    )
    .unwrap();
    assert_eq!(updated.scope.as_ref().unwrap().scope, "legal_entity");
    assert_eq!(
        updated.window.as_ref().unwrap().effective_from.as_deref(),
        Some("2026-03-01")
    );
    let store = Store::new(&conn);
    let stored = store
        .tax_rate_scope(&created.id)
        .unwrap()
        .expect("row still active");
    assert!(matches!(
        stored,
        kasirmu_core::db::tax::TaxRateScope::LegalEntity(_)
    ));
}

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

// ── E1-5: statutory rounding-mode read surface ────────────────────────

/// The exact seeding of the core alphabet pin: truncate / half_up / ''
/// (the 20260929 CHECK constrains the column to this alphabet).
fn seed_rounding_rows(conn: &rusqlite::Connection) {
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, rounding_mode) VALUES
         ('r-trunc', 'Trunc', 1000, 'truncate'),
         ('r-half', 'Half', 1000, 'half_up'),
         ('r-plain', 'Plain', 1000, '')",
        [],
    )
    .unwrap();
}

#[test]
fn run_list_tax_rate_rounding_modes_maps_the_statutory_alphabet() {
    // E1-5 over the E1-2 door: the two statutory spellings map to their
    // modes; '' and unknown ids read as None (the preference applies —
    // unknown and absent read identically, so the batch read is never a
    // second failure mode beside the resolver that produced the ids).
    let conn = temp_conn();
    seed_rounding_rows(&conn);
    let modes =
        run_list_tax_rate_rounding_modes(&conn, &["r-trunc", "r-half", "r-plain", "r-ghost"])
            .unwrap();
    assert_eq!(
        modes.get("r-trunc"),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::Truncate)),
    );
    assert_eq!(
        modes.get("r-half"),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::HalfUp)),
    );
    assert_eq!(
        modes.get("r-plain"),
        Some(&None),
        "'' = the preference applies"
    );
    assert_eq!(
        modes.get("r-ghost"),
        Some(&None),
        "unknown id = the preference applies"
    );
}

#[test]
fn run_list_tax_rate_rounding_modes_ignores_archived_rows() {
    // Archived rows must not leak a directive: is_active = 0 reads as
    // "the preference applies", exactly like the core door's contract.
    let conn = temp_conn();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, rounding_mode, is_active)
         VALUES ('r-arch', 'Archived', 1000, 'truncate', 0)",
        [],
    )
    .unwrap();
    let modes = run_list_tax_rate_rounding_modes(&conn, &["r-arch"]).unwrap();
    assert_eq!(
        modes.get("r-arch"),
        Some(&None),
        "archived rows must not leak a directive",
    );
}

#[test]
fn rounding_mode_wire_is_the_core_serde_snake_case() {
    // The IPC value IS the core enum's serde snake_case name, passed
    // through verbatim; null = preference. The ui contract test pins the
    // JS half of this contract; this pins the Rust half.
    assert_eq!(
        serde_json::to_value(kasirmu_core::tax_rate::RoundingMode::HalfUp).unwrap(),
        serde_json::json!("half_up"),
    );
    assert_eq!(
        serde_json::to_value(kasirmu_core::tax_rate::RoundingMode::Truncate).unwrap(),
        serde_json::json!("truncate"),
    );
    let map = run_list_tax_rate_rounding_modes(&temp_conn(), &["r-none"]).unwrap();
    assert_eq!(
        serde_json::to_value(map).unwrap(),
        serde_json::json!({ "r-none": null }),
    );
}

#[test]
fn tax_rate_dependency_counts_wire_is_the_key_the_delete_guard_reads() {
    // The whole point of these counts is the delete confirmations on the tax
    // configuration screen, and the load-bearing read is that screen's own
    // `disabled={(pendingDeleteCounts?.sale_lines ?? 0) > 0}` guard.
    // The key it names is declared at `ui/src/api/tax.ts:114` as `sale_lines`,
    // but this type carried `#[serde(rename_all = "camelCase")]`, so the wire
    // said `saleLines` and the guard read `undefined`. `undefined > 0` is
    // `false`, so a rate referenced by historical sale lines was offered for
    // deletion with no warning and a live Confirm button.
    //
    // Nothing caught it because the failure is one-directional and quiet:
    // `products` and `categories` are single words, so they are spelled the
    // same in either convention and only the third key moved; the dev-mock
    // (`ui/src/dev-mock/handlers/catalog.ts:609`) answers `sale_lines`, so the
    // screen looked right in mock mode; and the backend refuses the delete
    // anyway (`crates/kasirmu-core/src/db/tax/rates.rs:359`), so no data was ever
    // lost — the loss was the warning. And `saleLines` appears ZERO times in
    // the repository, i.e. no consumer on the emitted side existed to break.
    //
    // Pinned against the renderer's declaration rather than against this file's
    // own derives, which is the mistake that let it ship.
    let dto = TaxRateDependencyCountsDto {
        products: 1,
        categories: 2,
        sale_lines: 3,
    };
    let value = serde_json::to_value(&dto).unwrap();
    let keys = value
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(
        keys, "categories,products,sale_lines",
        "the dependency-counts wire drifted from ui/src/api/tax.ts:114"
    );
    assert_eq!(value["sale_lines"], serde_json::json!(3));
    assert!(
        value.get("saleLines").is_none(),
        "the camelCase alias nobody reads must not be emitted"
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
    let counts = dependency_counts_scoped(&ctx, &read, "ghost")
        .await
        .unwrap();
    assert_eq!(
        (counts.products, counts.categories, counts.sale_lines),
        (0, 0, 0)
    );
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

    let modes = rounding_modes_scoped(
        &ctx,
        &read,
        &[a.id.clone(), "ghost".to_string(), String::default()],
    )
    .await
    .unwrap();
    assert_eq!(
        modes.get(&a.id),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::Truncate))
    );
    assert_eq!(modes.get("ghost"), Some(&None));
    assert_eq!(modes.get(""), Some(&None));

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
        // Dependency counts are a read miss (zeros), never an error.
        let counts = dependency_counts_scoped(&ctx, &read, id).await.unwrap();
        assert_eq!(
            (counts.products, counts.categories, counts.sale_lines),
            (0, 0, 0)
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
        Store::new(&db)
            .create_tax_rate_scoped(
                "Foreign VAT",
                900,
                false,
                false,
                &kasirmu_core::db::tax::TaxRateScope::Location("other-location".into()),
                &kasirmu_core::db::tax::TaxRateWindow::default(),
            )
            .unwrap()
    };
    let mut steal = update(None, Some("store-pin"));
    steal.id = foreign.id;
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

/// Window args alone (no scope ids) still route to the tier-scoped
/// write under the tenant-global arm: the window is stored, not
/// dropped by the legacy global-arm path.
#[test]
fn s34a_window_only_create_and_update_keep_the_window() {
    let conn = temp_conn();
    let mut create = slice13_create_args("Windowed VAT", 1100);
    create.effective_from = Some("2026-01-01".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();
    assert_eq!(created.scope.as_ref().unwrap().scope, "global");
    let window = created.window.as_ref().unwrap();
    assert_eq!(window.effective_from.as_deref(), Some("2026-01-01"));
    assert!(window.effective_to.is_none());

    let mut update = slice13_update_args(&created.id, "Windowed VAT 2", 1200);
    update.effective_to = Some("2027-01-01".into());
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    assert_eq!(updated.scope.as_ref().unwrap().scope, "global");
    let window = updated.window.as_ref().unwrap();
    assert!(window.effective_from.is_none());
    assert_eq!(window.effective_to.as_deref(), Some("2027-01-01"));

    // The stored row agrees: the list join reports the same window.
    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].window.as_ref().unwrap().effective_to.as_deref(),
        Some("2027-01-01")
    );
}

/// A category with no tax assignment is omitted from the category
/// list (not reported with an empty rate list), while an assigned
/// neighbour is reported with exactly its rates.
#[test]
fn s34a_unassigned_category_is_omitted_from_category_rates() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    store
        .create_category("cat-assigned", "Assigned", "#000000", "tag")
        .unwrap();
    store
        .create_category("cat-bare", "Bare", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &slice13_create_args("VAT", 1100)).unwrap();
    store
        .set_category_tax_rates("cat-assigned", std::slice::from_ref(&rate.id))
        .unwrap();

    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "only the assigned category is reported");
    assert_eq!(rows[0].category_id, "cat-assigned");
    assert_eq!(rows[0].tax_rate_ids, vec![rate.id]);
}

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

// ── slice 35e: scoped-update refusal propagation ─────────────────────

/// A tier-scoped UPDATE that the core refuses (an inverted validity
/// window, or a rate id that does not exist) faults as Core through
/// the bridge door and leaves the stored rate untouched — the
/// scoped arm must not swallow the refusal into an Ok DTO carrying
/// the requested (unwritten) values.
#[test]
fn s35e_scoped_update_refusals_fault_and_preserve_the_rate() {
    let conn = temp_conn();
    let seed = run_create_tax_rate(&conn, &slice13_create_args("Seed", 1100)).unwrap();

    // Inverted window on the scoped arm.
    let mut inverted = slice13_update_args(&seed.id, "Inverted", 1200);
    inverted.effective_from = Some("2027-01-01".into());
    inverted.effective_to = Some("2026-01-01".into());
    let err = run_update_tax_rate(&conn, &inverted)
        .expect_err("an inverted window must refuse the scoped update");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "inverted-window refusal must fault as Core: {err:?}"
    );

    // Window args route a missing id to the scoped arm too: not-found
    // there is a Core fault, not a fabricated row.
    let mut missing = slice13_update_args("s35e-no-such-rate", "Ghost", 100);
    missing.effective_from = Some("2026-01-01".into());
    let err = run_update_tax_rate(&conn, &missing)
        .expect_err("a missing rate must refuse the scoped update");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "missing-rate refusal must fault as Core: {err:?}"
    );

    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "no ghost rate was written");
    assert_eq!((rows[0].name.as_str(), rows[0].rate_bps), ("Seed", 1100));
    assert!(
        rows[0]
            .window
            .as_ref()
            .is_some_and(|w| w.effective_from.is_none() && w.effective_to.is_none()),
        "the refused window was not stored"
    );
}

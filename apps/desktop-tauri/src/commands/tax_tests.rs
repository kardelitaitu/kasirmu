use super::test_adapters::{
    require_tax_permission, run_create_tax_rate, run_list_category_tax_rates, run_list_tax_rates,
    run_update_tax_rate,
};
use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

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
    assert_eq!(json["rate_bps"], 1000);
    assert_eq!(json["is_default"], false);
    assert_eq!(json["is_inclusive"], true);
    assert_eq!(json["display_rate"], "10.00%");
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
    assert!(d.contains("T"));
    assert!(d.contains("500"));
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
    assert!(d.contains("N"));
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
fn set_category_tax_rates_args_deserialize_empty_ids() {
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
    assert!(d.contains("c"));
}

// ── CategoryTaxRateRow ──────────────────────────────────────────────

#[test]
fn category_tax_rate_row_debug() {
    let row = CategoryTaxRateRow {
        category_id: "cat1".into(),
        tax_rate_ids: vec!["t1".into(), "t2".into()],
    };
    let d = format!("{row:?}");
    assert!(d.contains("cat1"));
    assert!(d.contains("t1"));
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
    let json = r##"{"name":"PBJT","rateBps":1100,"isDefault":false,"isInclusive":false,"locationId":"default","effectiveFrom":"2026-01-01"}"##;
    let args: CreateTaxRateArgs = serde_json::from_str(json).unwrap();
    assert!(args.legal_entity_id.is_none());
    assert_eq!(args.location_id.as_deref(), Some("default"));
    assert_eq!(args.effective_from.as_deref(), Some("2026-01-01"));
}

#[test]
fn create_tax_rate_args_without_scope_fields_stay_none() {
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
    let conn = kasirmu_core::migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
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
    let conn = kasirmu_core::migrations::fresh_db();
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
        AppError::Core { message, .. } => {
            assert!(message.contains("mutually exclusive"), "got: {message}");
        }
        other => panic!("expected a typed validation error, got {other:?}"),
    }
}

#[test]
fn legacy_create_without_scope_fields_writes_the_global_arm() {
    let conn = kasirmu_core::migrations::fresh_db();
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
    let conn = kasirmu_core::migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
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
        ent.window.as_ref().unwrap().effective_from.as_deref(),
        Some("2026-02-01")
    );
    let glob = rows.iter().find(|r| r.name == "Glob").unwrap();
    assert_eq!(glob.scope.as_ref().unwrap().scope, "global");
    assert!(glob.window.as_ref().unwrap().effective_from.is_none());
}

#[test]
fn scoped_update_moves_tier_and_window() {
    let conn = kasirmu_core::migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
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

/// The tax door's gate is the SHARED scope-aware session gate, and it still resolves
/// against the GLOBAL identity db.
///
/// **R10 gate-KIND + gate-ORDER, 2026-09-25.** These two tests used to call the
/// module-local `require_tax_permission(&state, user_id, permission)`, which was
/// deleted when the seven tax bodies moved to `require_permission_for_session`. The
/// subject of the tests was never the private wrapper — it was "does a tax door find
/// the user's role in the GLOBAL db" — so they now drive the shared helper the
/// commands actually call, and the subject is preserved rather than the spelling.
#[tokio::test]
async fn tax_gate_uses_global_identity_db() {
    use kasirmu_core::session::SessionContext;
    let conn = kasirmu_core::migrations::fresh_db();
    seed_owner_user(&conn);
    let state = AppState::for_test_with_conn(conn);
    let session = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "terminal-1".into(),
        "store-tax".into(),
        "instance-1".into(),
        "pos".into(),
        None,
        0,
    );

    assert!(
        crate::commands::authz::require_permission_for_session(
            &state,
            &session,
            kasirmu_core::permissions::SETTINGS_READ
        )
        .await
        .is_ok()
    );
    assert!(
        crate::commands::authz::require_permission_for_session(
            &state,
            &session,
            kasirmu_core::permissions::SETTINGS_EDIT
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn tax_gate_rejects_missing_user() {
    use kasirmu_core::session::SessionContext;
    let conn = kasirmu_core::migrations::fresh_db();
    let state = AppState::for_test_with_conn(conn);
    let session = SessionContext::new(
        "missing-user".into(),
        "role-owner".into(),
        "terminal-1".into(),
        "store-tax".into(),
        "instance-1".into(),
        "pos".into(),
        None,
        0,
    );

    assert!(matches!(
        crate::commands::authz::require_permission_for_session(
            &state,
            &session,
            kasirmu_core::permissions::SETTINGS_READ
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn scoped_tax_command_rejects_invalid_session() {
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = list_tax_rates_scoped("missing-token".into(), app.state()).await;
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn scoped_tax_command_denies_user_without_permission() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    state.session_store.write().unwrap().insert(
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
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = list_tax_rates_scoped("cashier-token".into(), app.state()).await;
    assert!(matches!(result, Err(AppError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_tax_command_reads_only_the_session_store() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_owner_user(&conn);

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.session_store.write().unwrap().insert(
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
        let store_a_conn = state.db_manager.open_store("store-a").unwrap();
        let store_a_db = store_a_conn.lock().unwrap();
        Store::new(&store_a_db)
            .create_tax_rate("Store A VAT", 1000, true, false)
            .unwrap();
    }

    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let store_a_rates = list_tax_rates_scoped("store-a-token".into(), app.state())
        .await
        .unwrap();
    let store_b_rates = list_tax_rates_scoped("store-b-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(store_a_rates.len(), 1);
    assert_eq!(store_a_rates[0].name, "Store A VAT");
    assert!(
        store_b_rates.is_empty(),
        "store B must not see store A tax data"
    );
}

#[tokio::test]
async fn scoped_tax_write_command_targets_only_the_session_store() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_owner_user(&conn);

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.session_store.write().unwrap().insert(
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
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let created = create_tax_rate_scoped(
        "store-a-token".into(),
        CreateTaxRateArgs {
            name: "A-only".into(),
            rate_bps: 500,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(created.name, "A-only");

    let store_b_rates = list_tax_rates_scoped("store-b-token".into(), app.state())
        .await
        .unwrap();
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
    let conn = kasirmu_core::migrations::fresh_db();
    seed_rounding_rows(&conn);
    let modes = kasirmu_bridge::tax::run_list_tax_rate_rounding_modes(
        &conn,
        &["r-trunc", "r-half", "r-plain", "r-ghost"],
    )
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
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, rounding_mode, is_active)
         VALUES ('r-arch', 'Archived', 1000, 'truncate', 0)",
        [],
    )
    .unwrap();
    let modes = kasirmu_bridge::tax::run_list_tax_rate_rounding_modes(&conn, &["r-arch"]).unwrap();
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
    let map = kasirmu_bridge::tax::run_list_tax_rate_rounding_modes(
        &kasirmu_core::migrations::fresh_db(),
        &["r-none"],
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(map).unwrap(),
        serde_json::json!({ "r-none": null }),
    );
}

/// Tablet twin of the bridge tax scope-arm gate: a location-scoped
/// `settings:edit` holder may author only their own location's rates —
/// not another location's, another entity's, or the tenant-global arm.
#[tokio::test]
async fn tax_create_update_refuse_scope_arm_outside_assignment() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-branch-edit', 'BranchEdit', 'Branch settings editor', '[\"settings:edit\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-branch-edit', 'branch-edit', 'hash', 'Branch Edit', 'role-branch-edit', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    Store::new(&conn)
        .set_assignment(
            "user-branch-edit",
            "role-branch-edit",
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

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    let foreign_id = {
        let conn = state.db_manager.open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-pin', 'Pin', '', '', 'USD', 'UTC', 0, 'x', 'x'),
                    ('other-location', 'Other', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
        let foreign = Store::new(&db)
            .create_tax_rate_scoped(
                "Foreign VAT",
                900,
                false,
                false,
                &kasirmu_core::db::tax::TaxRateScope::Location("other-location".into()),
                &kasirmu_core::db::tax::TaxRateWindow::default(),
            )
            .unwrap()
            .id;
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
    state.session_store.write().unwrap().insert(
        "branch-token".into(),
        SessionContext::new(
            "user-branch-edit".into(),
            "role-branch-edit".into(),
            "terminal-1".into(),
            "store-pin".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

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
    let made = create_tax_rate_scoped(
        "branch-token".into(),
        create(None, Some("store-pin")),
        app.state(),
    )
    .await
    .unwrap();
    for args in [
        create(None, Some("other-location")),
        create(Some("other-entity"), None),
        create(None, None),
    ] {
        assert!(
            matches!(
                create_tax_rate_scoped("branch-token".into(), args, app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "create scope arm outside assignment must refuse"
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
                update_tax_rate_scoped("branch-token".into(), args, app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "update scope arm outside assignment must refuse"
        );
    }
    // Moving another location's rate into the caller's arm gates the
    // stored arm too.
    let mut steal = update(None, Some("store-pin"));
    steal.id = foreign_id.clone();
    assert!(
        matches!(
            update_tax_rate_scoped("branch-token".into(), steal, app.state()).await,
            Err(AppError::PermissionDenied(_))
        ),
        "update must gate the rate's stored scope arm, not only the new one"
    );
    update_tax_rate_scoped(
        "branch-token".into(),
        update(None, Some("store-pin")),
        app.state(),
    )
    .await
    .unwrap();
    // Delete gates the stored arm too: archiving another location's
    // rate is refused even though a spare keeps that tier covered.
    assert!(
        matches!(
            delete_tax_rate_scoped("branch-token".into(), foreign_id, app.state()).await,
            Err(AppError::PermissionDenied(_))
        ),
        "delete must gate the rate's stored scope arm"
    );
    // Deleting a rate inside the caller's arm still works.
    let mut spare = create(None, Some("store-pin"));
    spare.name = "Spare VAT".into();
    create_tax_rate_scoped("branch-token".into(), spare, app.state())
        .await
        .unwrap();
    delete_tax_rate_scoped("branch-token".into(), made.id, app.state())
        .await
        .unwrap();
}

mod doors {
    use super::*;

    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;

    const OWNER: &str = "tok-tax-owner";
    const VIEWER: &str = "tok-tax-viewer";
    const STORE: &str = "default";

    fn tax_door_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
        let dir = tempdir();
        let conn = migrations::fresh_db();
        migrations::seed_provisioned_baseline(&conn);
        {
            let store = Store::new(&conn);
            store.seed_default_roles().unwrap();
            conn.execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-tax-viewer', 'Tax Viewer', '[\"reports:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-tax-owner', 'tax-owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('user-tax-viewer', 'tax-viewer', 'hash', 'Viewer', 'role-tax-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        }
        let mut state = AppState::for_test_with_conn(conn);
        state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
        {
            let conn = state.db_manager.open_store(STORE).unwrap();
            let db = conn.lock().unwrap();
            migrations::seed_provisioned_baseline(&db);
            Store::new(&db).seed_default_roles().unwrap();
            db.execute_batch("INSERT INTO categories (id, name) VALUES ('cat-drinks', 'Drinks');")
                .unwrap();
        }
        {
            let mut sessions = state.session_store.write().unwrap();
            for (token, user, role) in [
                (OWNER, "user-tax-owner", "role-owner"),
                (VIEWER, "user-tax-viewer", "role-tax-viewer"),
            ] {
                sessions.insert(
                    token.to_string(),
                    SessionContext::new(
                        user.to_string(),
                        role.to_string(),
                        "term-tax".to_string(),
                        STORE.to_string(),
                        "inst-tax".to_string(),
                        "pos".to_string(),
                        None,
                        0,
                    ),
                );
            }
        }
        let app = tauri::test::mock_builder()
            .manage(state)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        (app, dir)
    }

    fn door_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
        match result {
            Ok(value) => value,
            Err(error) => panic!("{door} failed: {error:?}"),
        }
    }

    fn new_rate(name: &str, bps: i64) -> CreateTaxRateArgs {
        CreateTaxRateArgs {
            name: name.into(),
            rate_bps: bps,
            is_default: bps == 1100,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
        }
    }

    #[tokio::test]
    async fn the_rate_doors_create_read_update_and_delete() {
        let (app, _dir) = tax_door_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let empty = door_ok(
            "list_tax_rates_scoped",
            list_tax_rates_scoped(token.clone(), state.clone()).await,
        );
        assert!(empty.is_empty(), "a fresh store carries no tax rates");

        let created = door_ok(
            "create_tax_rate_scoped",
            create_tax_rate_scoped(token.clone(), new_rate("VAT", 1100), state.clone()).await,
        );
        assert_eq!(created.name, "VAT");
        assert_eq!(created.rate_bps, 1100);
        assert!(created.is_default);

        let listed = door_ok(
            "list after create",
            list_tax_rates_scoped(token.clone(), state.clone()).await,
        );
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);

        let updated = door_ok(
            "update_tax_rate_scoped",
            update_tax_rate_scoped(
                token.clone(),
                UpdateTaxRateArgs {
                    id: created.id.clone(),
                    name: "VAT 11%".into(),
                    rate_bps: 1100,
                    is_default: true,
                    is_inclusive: true,
                    legal_entity_id: None,
                    location_id: None,
                    effective_from: None,
                    effective_to: None,
                },
                state.clone(),
            )
            .await,
        );
        assert_eq!(updated.name, "VAT 11%");
        assert!(updated.is_inclusive);

        door_ok(
            "delete_tax_rate_scoped",
            delete_tax_rate_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        let after = door_ok(
            "list after delete",
            list_tax_rates_scoped(token.clone(), state.clone()).await,
        );
        assert!(after.is_empty(), "the deleted rate leaves the listing");

        let ghost = delete_tax_rate_scoped(token, "ghost-rate".into(), state.clone()).await;
        assert!(ghost.is_err(), "deleting an unknown rate must refuse");
    }

    #[tokio::test]
    async fn the_category_and_dependency_doors_report_the_assignment() {
        let (app, _dir) = tax_door_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let rate = door_ok(
            "create_tax_rate_scoped",
            create_tax_rate_scoped(token.clone(), new_rate("PBJT", 1000), state.clone()).await,
        );
        let before = door_ok(
            "get_tax_rate_dependency_counts_scoped",
            get_tax_rate_dependency_counts_scoped(token.clone(), rate.id.clone(), state.clone())
                .await,
        );
        assert_eq!(before.categories, 0);
        assert_eq!(before.products, 0);

        door_ok(
            "set_category_tax_rates_scoped",
            set_category_tax_rates_scoped(
                token.clone(),
                SetCategoryTaxRatesArgs {
                    category_id: "cat-drinks".into(),
                    tax_rate_ids: vec![rate.id.clone()],
                },
                state.clone(),
            )
            .await,
        );
        let rows = door_ok(
            "list_category_tax_rates_scoped",
            list_category_tax_rates_scoped(token.clone(), state.clone()).await,
        );
        let drinks = rows
            .iter()
            .find(|row| row.category_id == "cat-drinks")
            .expect("the drinks assignment is listed");
        assert_eq!(drinks.tax_rate_ids, vec![rate.id.clone()]);

        let after = door_ok(
            "dependency counts after assignment",
            get_tax_rate_dependency_counts_scoped(token.clone(), rate.id.clone(), state.clone())
                .await,
        );
        assert_eq!(after.categories, 1, "one category now references the rate");

        // The retained adapter the sibling suite reaches through super::*.
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        let direct = door_ok(
            "run_list_category_tax_rates",
            run_list_category_tax_rates(&db),
        );
        assert_eq!(direct.len(), 1, "the adapter answers the same store row");
        drop(db);
    }

    #[tokio::test]
    async fn the_rounding_door_answers_known_unknown_and_empty_batches() {
        let (app, _dir) = tax_door_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let rate = door_ok(
            "create_tax_rate_scoped",
            create_tax_rate_scoped(token.clone(), new_rate("Truncating", 250), state.clone()).await,
        );
        let modes = door_ok(
            "list_tax_rate_rounding_modes_scoped",
            list_tax_rate_rounding_modes_scoped(
                token.clone(),
                vec![rate.id.clone(), "ghost-rate".into()],
                state.clone(),
            )
            .await,
        );
        assert!(modes.contains_key(&rate.id), "a live row answers a key");
        assert!(
            modes.get(&rate.id).copied().flatten().is_none(),
            "an unset column means the store preference applies"
        );
        assert_eq!(
            modes.get("ghost-rate").copied(),
            Some(None),
            "an unknown id reads exactly like an unset column"
        );

        let empty = door_ok(
            "empty batch",
            list_tax_rate_rounding_modes_scoped(token, vec![], state.clone()).await,
        );
        assert!(empty.is_empty());
    }

    #[tokio::test]
    async fn every_tax_door_refuses_a_viewer() {
        let (app, _dir) = tax_door_state();
        let state = app.state::<AppState>();
        let viewer = VIEWER.to_string();

        require_tax_permission(
            &state,
            "user-tax-owner",
            kasirmu_core::permissions::SETTINGS_READ,
        )
        .await
        .expect("the owner clears the global-identity gate");
        let denied = require_tax_permission(
            &state,
            "user-tax-viewer",
            kasirmu_core::permissions::SETTINGS_READ,
        )
        .await;
        assert!(
            matches!(denied, Err(AppError::PermissionDenied(_))),
            "the retained adapter denies the viewer on the same gate"
        );

        let refused = [
            list_tax_rates_scoped(viewer.clone(), state.clone())
                .await
                .map(|_| ()),
            create_tax_rate_scoped(viewer.clone(), new_rate("Nope", 100), state.clone())
                .await
                .map(|_| ()),
            get_tax_rate_dependency_counts_scoped(viewer.clone(), "any".into(), state.clone())
                .await
                .map(|_| ()),
            list_category_tax_rates_scoped(viewer.clone(), state.clone())
                .await
                .map(|_| ()),
            list_tax_rate_rounding_modes_scoped(viewer.clone(), vec![], state.clone())
                .await
                .map(|_| ()),
        ];
        for (index, result) in refused.into_iter().enumerate() {
            assert!(
                matches!(result, Err(AppError::PermissionDenied(_))),
                "tax door {index} must refuse a reports:view viewer"
            );
        }
    }
}

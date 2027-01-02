//! Unit tests for the tax-rate command DTOs and pure bodies.
//!
//! Moved from `kasirmu_bridge::tax_tests` with the bodies (bridge
//! ceiling bank, 2026-12-28); the bridge keeps the scoped-door tests
//! and the wrapper error-mapping pin. `temp_conn` mirrors the bridge
//! harness fixture: a fully migrated store DB with the provisioned
//! baseline seeded. Error assertions name the `CoreError` variants the
//! bridge maps onto `BridgeError::Core`.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;

fn temp_conn() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn create_args(name: &str, rate_bps: i64) -> CreateTaxRateArgs {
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

fn update_args(id: &str, name: &str, rate_bps: i64) -> UpdateTaxRateArgs {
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
    assert_eq!(args.tax_rate_ids, Vec::<String>::new());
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
    assert_eq!(
        json["tax_rate_ids"].as_array().unwrap(),
        &Vec::<serde_json::Value>::new()
    );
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
        CoreError::Validation { message, .. } => {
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

/// A blank, padded, or control-bearing rate id in the batch faults
/// as a typed `Validation` naming `rate_ids`, refusing the whole
/// batch: without the boundary check a garbled spelling of a rate
/// that DOES carry a statutory directive reads as `None` ("the
/// preference applies"), silently dropping the directive that
/// outranks the preference. A well-formed unknown id keeps the
/// documented batch contract (`None`), so the refusal is only for
/// spellings that could never name a row.
#[test]
fn run_list_tax_rate_rounding_modes_refuses_garbled_ids() {
    let conn = temp_conn();
    seed_rounding_rows(&conn);
    let garbled = [
        String::default(),
        "   ".into(),
        " r-trunc ".into(),
        "r-trunc\u{7}".into(),
        "r-trunc\n".into(),
        // Interior whitespace: a minted id never carries a gap, so
        // the strict seam refuses it too (tab classifies as
        // whitespace there, not control) with the same message.
        "r trunc".into(),
        "r\ttrunc".into(),
    ];
    for id in &garbled {
        for batch in [vec![id.as_str()], vec!["r-half", id.as_str()]] {
            match run_list_tax_rate_rounding_modes(&conn, &batch) {
                Err(CoreError::Validation { field, .. }) => {
                    assert_eq!(
                        field, "rate_ids",
                        "rounding refusal must name the garbled field"
                    );
                }
                other => {
                    panic!("expected Validation on rate_ids for batch {batch:?}, got {other:?}")
                }
            }
        }
    }
    // The well-formed unknown contract is unchanged, and the real
    // directive still reads through after every refusal.
    let modes = run_list_tax_rate_rounding_modes(&conn, &["r-trunc", "r-ghost"]).unwrap();
    assert_eq!(
        modes.get("r-trunc"),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::Truncate)),
    );
    assert_eq!(modes.get("r-ghost"), Some(&None));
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

// ── slice 34a: window-only routing, unassigned categories ───────────

/// Window args alone (no scope ids) still route to the tier-scoped
/// write under the tenant-global arm: the window is stored, not
/// dropped by the legacy global-arm path.
#[test]
fn s34a_window_only_create_and_update_keep_the_window() {
    let conn = temp_conn();
    let mut create = create_args("Windowed VAT", 1100);
    create.effective_from = Some("2026-01-01".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();
    assert_eq!(created.scope.as_ref().unwrap().scope, "global");
    let window = created.window.as_ref().unwrap();
    assert_eq!(window.effective_from.as_deref(), Some("2026-01-01"));
    assert!(window.effective_to.is_none());

    let mut update = update_args(&created.id, "Windowed VAT 2", 1200);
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
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    store
        .set_category_tax_rates("cat-assigned", std::slice::from_ref(&rate.id))
        .unwrap();

    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "only the assigned category is reported");
    assert_eq!(rows[0].category_id, "cat-assigned");
    assert_eq!(rows[0].tax_rate_ids, vec![rate.id]);
}

// ── slice 35e: scoped-update refusal propagation ─────────────────────

/// A tier-scoped UPDATE that the core refuses (an inverted validity
/// window, or a rate id that does not exist) faults typed and
/// leaves the stored rate untouched — the scoped arm must not
/// swallow the refusal into an Ok DTO carrying
/// the requested (unwritten) values.
#[test]
fn s35e_scoped_update_refusals_fault_and_preserve_the_rate() {
    let conn = temp_conn();
    let seed = run_create_tax_rate(&conn, &create_args("Seed", 1100)).unwrap();

    // Inverted window on the scoped arm.
    let mut inverted = update_args(&seed.id, "Inverted", 1200);
    inverted.effective_from = Some("2027-01-01".into());
    inverted.effective_to = Some("2026-01-01".into());
    let err = run_update_tax_rate(&conn, &inverted)
        .expect_err("an inverted window must refuse the scoped update");
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "inverted-window refusal must fault as Validation: {err:?}"
    );

    // Window args route a missing id to the scoped arm too: not-found
    // there is a Core fault, not a fabricated row.
    let mut missing = update_args("s35e-no-such-rate", "Ghost", 100);
    missing.effective_from = Some("2026-01-01".into());
    let err = run_update_tax_rate(&conn, &missing)
        .expect_err("a missing rate must refuse the scoped update");
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "missing-rate refusal must fault as NotFound: {err:?}"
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

// ── Legacy update arm + delete / dependency counts / category set ───

/// The all-absent update keeps the legacy global-arm write (the
/// create-side twin is `legacy_create_without_scope_fields_*` above).
#[test]
fn legacy_update_without_scope_fields_writes_the_global_arm() {
    let conn = temp_conn();
    let created = run_create_tax_rate(&conn, &create_args("VAT", 500)).unwrap();
    let updated = run_update_tax_rate(&conn, &update_args(&created.id, "VAT 2", 600)).unwrap();
    assert_eq!((updated.name.as_str(), updated.rate_bps), ("VAT 2", 600));
    assert_eq!(updated.scope.as_ref().unwrap().scope, "global");
    assert!(updated.window.as_ref().unwrap().effective_from.is_none());
}

/// Twin parity: the scoped update arm returns the row's stored
/// `created_at`, but the legacy global arm rides the core writer
/// that returns an empty one. The DTO must not vend a blank
/// creation stamp for a row that has one — a consumer sorting or
/// displaying by it would treat the just-updated rate as
/// unstamped, and the list door beside this one reports the real
/// value for the same row.
#[test]
fn legacy_update_dto_carries_the_stored_created_at() {
    let conn = temp_conn();
    let created = run_create_tax_rate(&conn, &create_args("VAT", 500)).unwrap();
    assert!(!created.created_at.is_empty());
    let updated = run_update_tax_rate(&conn, &update_args(&created.id, "VAT 2", 600)).unwrap();
    assert_eq!(updated.created_at, created.created_at);
    let listed = run_list_tax_rates(&conn).unwrap();
    let row = listed.iter().find(|r| r.id == created.id).unwrap();
    assert_eq!(updated.created_at, row.created_at);
    assert_eq!(updated.updated_at, row.updated_at);
}

/// Category assignment, dependency counts and delete round-trip over
/// the pure bodies the scoped doors delegate to.
#[test]
fn category_set_counts_and_delete_round_trip() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();

    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();
    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tax_rate_ids, vec![rate.id.clone()]);

    let counts = run_tax_rate_dependency_counts(&conn, &rate.id).unwrap();
    assert_eq!(
        (counts.products, counts.categories, counts.sale_lines),
        (0, 1, 0)
    );
    // An unknown id refuses as a typed `NotFound` rather than
    // reading all-zero, which would mask a real rate's
    // dependencies from the delete-confirmation guard.
    assert!(matches!(
        run_tax_rate_dependency_counts(&conn, "no-such-rate"),
        Err(CoreError::NotFound { .. })
    ));

    // An unknown rate id refuses the category set, leaving the
    // assignment above untouched.
    assert!(
        run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: "cat-1".into(),
                tax_rate_ids: vec!["no-such-rate".into()],
            },
        )
        .is_err()
    );
    assert_eq!(
        run_list_category_tax_rates(&conn).unwrap()[0].tax_rate_ids,
        vec![rate.id.clone()]
    );

    run_delete_tax_rate(&conn, &rate.id).unwrap();
    assert!(run_list_tax_rates(&conn).unwrap().is_empty());
    assert!(matches!(
        run_delete_tax_rate(&conn, &rate.id),
        Err(CoreError::NotFound { .. })
    ));
}

// ── Create-side refusal matrix ──────────────────────────────────────

/// Garbled create input faults as a typed `Validation` naming the
/// field, on both arms, and writes nothing: a blank name, a rate
/// outside the bounded bps range, a blank or padded scope id (a
/// present-but-blank id is not "unscoped", and a padded id is not
/// trimmed into the seeded `default` location), and a blank or
/// padded window date (present routes to the scoped arm, where the
/// strict business-date parse refuses it rather than reading it as
/// "no lower bound").
#[test]
fn create_refusals_fault_as_validation_and_write_nothing() {
    let conn = temp_conn();
    let refuse = |args: &CreateTaxRateArgs, field: &str| {
        let err = run_create_tax_rate(&conn, args).expect_err("garbled create input must refuse");
        match err {
            CoreError::Validation { field: got, .. } => {
                assert_eq!(got, field, "refusal must name the garbled field");
            }
            other => panic!("expected Validation on {field}, got {other:?}"),
        }
    };

    refuse(&create_args("   ", 1100), "name");
    refuse(&create_args("Neg", -1), "rate_bps");
    // One past the core's MAX_TAX_RATE_BPS bound (1_000_000).
    refuse(&create_args("Huge", 1_000_001), "rate_bps");

    // The scoped arm validates the same invariants, not just scope.
    let mut scoped_neg = create_args("ScopedNeg", -1);
    scoped_neg.location_id = Some("default".into());
    refuse(&scoped_neg, "rate_bps");

    let mut blank_loc = create_args("BlankLoc", 1100);
    blank_loc.location_id = Some("  ".into());
    refuse(&blank_loc, "location_id");

    let mut padded_loc = create_args("PaddedLoc", 1100);
    padded_loc.location_id = Some(" default ".into());
    refuse(&padded_loc, "location_id");

    let mut blank_ent = create_args("BlankEnt", 1100);
    blank_ent.legal_entity_id = Some(String::default());
    refuse(&blank_ent, "legal_entity_id");

    let mut blank_from = create_args("BlankFrom", 1100);
    blank_from.effective_from = Some(String::default());
    refuse(&blank_from, "effective_from");

    let mut padded_from = create_args("PaddedFrom", 1100);
    padded_from.effective_from = Some(" 2026-01-01".into());
    refuse(&padded_from, "effective_from");

    assert!(
        run_list_tax_rates(&conn).unwrap().is_empty(),
        "no refused create wrote a rate"
    );
}

// ── Update-side refusal matrix ──────────────────────────────────────

/// Garbled update input faults as a typed `Validation` naming the
/// field, on both arms, and preserves the stored rate: a blank or
/// padded rate id (a padded spelling of a real id is not trimmed
/// into that row), a blank name, a rate outside the bounded bps
/// range, both scope targets at once, a blank or padded scope id,
/// and a blank or padded window date.
#[test]
fn update_refusals_fault_as_validation_and_preserve_the_rate() {
    let conn = temp_conn();
    let seed = run_create_tax_rate(&conn, &create_args("Seed", 1100)).unwrap();
    let refuse = |args: &UpdateTaxRateArgs, field: &str| {
        let err = run_update_tax_rate(&conn, args).expect_err("garbled update input must refuse");
        match err {
            CoreError::Validation { field: got, .. } => {
                assert_eq!(got, field, "refusal must name the garbled field");
            }
            other => panic!("expected Validation on {field}, got {other:?}"),
        }
    };

    refuse(&update_args("", "Renamed", 1200), "id");
    refuse(&update_args("   ", "Renamed", 1200), "id");
    refuse(
        &update_args(&format!(" {} ", seed.id), "Renamed", 1200),
        "id",
    );

    refuse(&update_args(&seed.id, "   ", 1200), "name");
    refuse(&update_args(&seed.id, "Neg", -1), "rate_bps");
    // One past the core's MAX_TAX_RATE_BPS bound (1_000_000).
    refuse(&update_args(&seed.id, "Huge", 1_000_001), "rate_bps");

    // The scoped arm validates the same invariants, not just scope.
    let mut scoped_neg = update_args(&seed.id, "ScopedNeg", -1);
    scoped_neg.location_id = Some("default".into());
    refuse(&scoped_neg, "rate_bps");

    let mut both = update_args(&seed.id, "Both", 1200);
    both.legal_entity_id = Some("default:default-legal-entity".into());
    both.location_id = Some("default".into());
    refuse(&both, "legal_entity_id");

    let mut blank_loc = update_args(&seed.id, "BlankLoc", 1200);
    blank_loc.location_id = Some("  ".into());
    refuse(&blank_loc, "location_id");

    let mut padded_loc = update_args(&seed.id, "PaddedLoc", 1200);
    padded_loc.location_id = Some(" default ".into());
    refuse(&padded_loc, "location_id");

    let mut blank_ent = update_args(&seed.id, "BlankEnt", 1200);
    blank_ent.legal_entity_id = Some(String::default());
    refuse(&blank_ent, "legal_entity_id");

    let mut padded_ent = update_args(&seed.id, "PaddedEnt", 1200);
    padded_ent.legal_entity_id = Some(" default:default-legal-entity ".into());
    refuse(&padded_ent, "legal_entity_id");

    let mut blank_from = update_args(&seed.id, "BlankFrom", 1200);
    blank_from.effective_from = Some(String::default());
    refuse(&blank_from, "effective_from");

    let mut blank_to = update_args(&seed.id, "BlankTo", 1200);
    blank_to.effective_to = Some("  ".into());
    refuse(&blank_to, "effective_to");

    let mut padded_to = update_args(&seed.id, "PaddedTo", 1200);
    padded_to.effective_to = Some("2027-01-01 ".into());
    refuse(&padded_to, "effective_to");

    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "no refused update wrote a rate");
    assert_eq!((rows[0].name.as_str(), rows[0].rate_bps), ("Seed", 1100));
    assert_eq!(rows[0].scope.as_ref().unwrap().scope, "global");
    assert!(
        rows[0]
            .window
            .as_ref()
            .is_some_and(|w| w.effective_from.is_none() && w.effective_to.is_none()),
        "the refused window was not stored"
    );
}

// ── Category-rate id refusal matrix ─────────────────────────────────

/// A blank or padded category id, or a blank or padded rate id in
/// the assignment list, faults as a typed `Validation` naming the
/// field and writes nothing: the existing assignment survives every
/// refusal and no orphan junction row is left under a garbled
/// category spelling.
#[test]
fn category_rate_garbled_ids_fault_as_validation_and_write_nothing() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();

    let refuse = |category_id: &str, tax_rate_ids: Vec<String>, field: &str| {
        let err = run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: category_id.into(),
                tax_rate_ids,
            },
        )
        .expect_err("garbled category-rate input must refuse");
        match err {
            CoreError::Validation { field: got, .. } => {
                assert_eq!(got, field, "refusal must name the garbled field");
            }
            other => panic!("expected Validation on {field}, got {other:?}"),
        }
    };

    refuse("", vec![rate.id.clone()], "category_id");
    refuse("   ", vec![rate.id.clone()], "category_id");
    refuse(" cat-1 ", vec![rate.id.clone()], "category_id");
    refuse("cat-1", vec![String::default()], "tax_rate_ids");
    refuse("cat-1", vec!["  ".into()], "tax_rate_ids");
    refuse("cat-1", vec![format!(" {} ", rate.id)], "tax_rate_ids");
    refuse("cat 1", vec![rate.id.clone()], "category_id");
    refuse("cat-1", vec!["rate 1".into()], "tax_rate_ids");
    // One garbled id refuses the whole set, valid neighbour included.
    refuse(
        "cat-1",
        vec![rate.id.clone(), String::default()],
        "tax_rate_ids",
    );

    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "no garbled category was assigned");
    assert_eq!(rows[0].category_id, "cat-1");
    assert_eq!(rows[0].tax_rate_ids, vec![rate.id]);
    let orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM category_taxes WHERE category_id != 'cat-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0, "no orphan junction row was written");
}

// ── Unknown-category existence refusal ───────────────────────────────

/// A well-formed but nonexistent category id faults as a typed
/// `NotFound` naming the category, with rates assigned or with an
/// empty list alike, and writes nothing: without the existence
/// check the rates arm surfaces a bare foreign-key `Db` error and
/// the empty arm silently succeeds (a clear of a category that
/// does not exist reads as done), while the seeded neighbour's
/// assignment must survive both refusals untouched.
#[test]
fn category_rate_unknown_category_faults_as_not_found_and_writes_nothing() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();

    for tax_rate_ids in [vec![rate.id.clone()], Vec::new()] {
        let err = run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: "cat-ghost".into(),
                tax_rate_ids,
            },
        )
        .expect_err("an unknown category must refuse the assignment");
        match err {
            CoreError::NotFound { entity, id } => {
                assert_eq!(entity, "category", "refusal must name the missing entity");
                assert_eq!(id, "cat-ghost", "refusal must name the missing id");
            }
            other => panic!("expected NotFound on category, got {other:?}"),
        }
    }

    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "no ghost category was assigned");
    assert_eq!(rows[0].category_id, "cat-1");
    assert_eq!(rows[0].tax_rate_ids, vec![rate.id]);
    let orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM category_taxes WHERE category_id != 'cat-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0, "no orphan junction row was written");
}

// ── Delete-side / dependency-count id refusal matrix ────────────────

/// A blank, padded, or control-bearing rate id faults as a typed
/// `Validation` naming `id` on BOTH the delete door and the
/// dependency-count query, and a well-formed but unknown id faults
/// as a typed `NotFound` naming the tax rate on both: without the
/// boundary check the delete door answers garbled ids with
/// `NotFound` (indistinguishable from a genuinely missing row) and
/// the counts query silently reads all-zero, so a garbled spelling
/// of a rate that DOES have dependencies masks them from the
/// delete-confirmation guard. The seeded rate and its category
/// assignment must survive every refusal untouched.
#[test]
fn delete_and_counts_garbled_or_unknown_ids_refuse_and_preserve_the_rate() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();

    let garbled = [
        String::default(),
        "   ".into(),
        format!(" {} ", rate.id),
        format!("{}\u{7}", rate.id),
        format!("{}\n", rate.id),
        format!("{} x", rate.id),
        format!("{}\tx", rate.id),
    ];
    for id in &garbled {
        match run_delete_tax_rate(&conn, id) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "id", "delete refusal must name the garbled field");
                assert_eq!(
                    message,
                    "id must not be blank, padded with whitespace, or contain control characters",
                    "delete refusal message is the pinned wire wording"
                );
            }
            other => panic!("expected Validation on id for delete of {id:?}, got {other:?}"),
        }
        match run_tax_rate_dependency_counts(&conn, id) {
            Err(CoreError::Validation { field, .. }) => {
                assert_eq!(field, "id", "counts refusal must name the garbled field");
            }
            other => panic!("expected Validation on id for counts of {id:?}, got {other:?}"),
        }
    }

    for (door, err) in [
        (
            "delete",
            run_delete_tax_rate(&conn, "no-such-rate").unwrap_err(),
        ),
        (
            "counts",
            run_tax_rate_dependency_counts(&conn, "no-such-rate").unwrap_err(),
        ),
    ] {
        match err {
            CoreError::NotFound { entity, id } => {
                assert_eq!(entity, "tax_rate", "{door} refusal must name the entity");
                assert_eq!(
                    id, "no-such-rate",
                    "{door} refusal must name the missing id"
                );
            }
            other => panic!("expected NotFound on tax_rate for {door}, got {other:?}"),
        }
    }

    // Seed preservation: the rate is still listed, its assignment is
    // intact, and its real counts still read through the same door.
    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "no refused delete archived the rate");
    assert_eq!(rows[0].id, rate.id);
    let counts = run_tax_rate_dependency_counts(&conn, &rate.id).unwrap();
    assert_eq!(
        (counts.products, counts.categories, counts.sale_lines),
        (0, 1, 0),
        "the real dependency was not masked or detached"
    );
    let orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM category_taxes WHERE tax_rate_id != ?1",
            rusqlite::params![rate.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0, "no orphan junction row was written");
}

// ── Mutation pins: flag projection, scope exclusivity, window routing ─

/// `is_default` and `is_inclusive` are distinct money flags (the
/// inclusive flag drives tax extraction from the shelf price), so
/// every arm must forward and project them unswapped: legacy and
/// scoped create, legacy and scoped update, and the list DTO.
/// Mutation-proven: swapping the pair in `to_dto` or in either
/// legacy forwarding call previously survived the whole crate.
#[test]
fn default_and_inclusive_flags_round_trip_unswapped_on_every_arm() {
    let conn = temp_conn();

    let mut create = create_args("Legacy flags", 1100);
    create.is_default = true;
    create.is_inclusive = false;
    let created = run_create_tax_rate(&conn, &create).unwrap();
    assert!(
        created.is_default && !created.is_inclusive,
        "legacy create DTO swapped the flags"
    );
    let stored = Store::new(&conn)
        .get_tax_rate(&created.id)
        .unwrap()
        .unwrap();
    assert!(
        stored.is_default && !stored.is_inclusive,
        "legacy create stored swapped flags"
    );

    let mut update = update_args(&created.id, "Legacy flags 2", 1100);
    update.is_default = false;
    update.is_inclusive = true;
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    assert!(
        !updated.is_default && updated.is_inclusive,
        "legacy update DTO swapped the flags"
    );
    let stored = Store::new(&conn)
        .get_tax_rate(&created.id)
        .unwrap()
        .unwrap();
    assert!(
        !stored.is_default && stored.is_inclusive,
        "legacy update stored swapped flags"
    );

    let mut scoped = create_args("Scoped flags", 900);
    scoped.is_default = true;
    scoped.is_inclusive = false;
    scoped.location_id = Some("default".into());
    let scoped = run_create_tax_rate(&conn, &scoped).unwrap();
    assert!(
        scoped.is_default && !scoped.is_inclusive,
        "scoped create DTO swapped the flags"
    );

    let mut scoped_update = update_args(&scoped.id, "Scoped flags 2", 900);
    scoped_update.is_default = false;
    scoped_update.is_inclusive = true;
    scoped_update.location_id = Some("default".into());
    let scoped_updated = run_update_tax_rate(&conn, &scoped_update).unwrap();
    assert!(
        !scoped_updated.is_default && scoped_updated.is_inclusive,
        "scoped update DTO swapped the flags"
    );

    let rows = run_list_tax_rates(&conn).unwrap();
    let legacy = rows.iter().find(|r| r.id == created.id).unwrap();
    assert!(!legacy.is_default && legacy.is_inclusive);
    let scoped_row = rows.iter().find(|r| r.id == scoped.id).unwrap();
    assert!(!scoped_row.is_default && scoped_row.is_inclusive);
}

/// A scoped DTO names exactly one scope target: the opposite
/// field stays `None`, so a consumer routing on whichever field
/// is present can never read a location rate as entity-scoped
/// (or the reverse). Mutation-proven: populating both fields in
/// either `scope_dto` arm previously survived.
#[test]
fn scoped_dto_names_exactly_one_scope_target() {
    let conn = temp_conn();

    let mut loc = create_args("Loc only", 700);
    loc.location_id = Some("default".into());
    let loc = run_create_tax_rate(&conn, &loc).unwrap();
    let scope = loc.scope.as_ref().unwrap();
    assert_eq!(scope.location_id.as_deref(), Some("default"));
    assert!(
        scope.legal_entity_id.is_none(),
        "location scope must not also name a legal entity"
    );

    let mut ent = create_args("Ent only", 700);
    ent.legal_entity_id = Some("default:default-legal-entity".into());
    let ent = run_create_tax_rate(&conn, &ent).unwrap();
    let scope = ent.scope.as_ref().unwrap();
    assert_eq!(
        scope.legal_entity_id.as_deref(),
        Some("default:default-legal-entity")
    );
    assert!(
        scope.location_id.is_none(),
        "entity scope must not also name a location"
    );

    for row in run_list_tax_rates(&conn).unwrap() {
        let scope = row.scope.as_ref().unwrap();
        assert!(
            scope.legal_entity_id.is_none() || scope.location_id.is_none(),
            "listed scope for {} names both targets",
            row.name
        );
    }
}

/// Window-only routing is symmetric: an `effective_to`-only
/// create and an `effective_from`-only update both take the
/// scoped arm and store the window, instead of falling into the
/// legacy arm that drops it. Mutation-proven: dropping
/// `effective_to` from the create routing predicate survived
/// (the update twin was already pinned by the refusal matrix).
#[test]
fn window_only_create_to_and_update_from_keep_the_window() {
    let conn = temp_conn();

    let mut create = create_args("To only", 1100);
    create.effective_to = Some("2027-01-01".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();
    assert_eq!(created.scope.as_ref().unwrap().scope, "global");
    let window = created.window.as_ref().unwrap();
    assert!(window.effective_from.is_none());
    assert_eq!(window.effective_to.as_deref(), Some("2027-01-01"));

    let mut update = update_args(&created.id, "From only", 1100);
    update.effective_from = Some("2026-06-01".into());
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    let window = updated.window.as_ref().unwrap();
    assert_eq!(window.effective_from.as_deref(), Some("2026-06-01"));
    assert!(window.effective_to.is_none());

    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].window.as_ref().unwrap().effective_from.as_deref(),
        Some("2026-06-01"),
        "the stored window agrees with the update DTO"
    );
}

/// The garbled-id refusal covers EVERY id in a batch, not only
/// the last: a garbled first id with a valid neighbour behind it
/// refuses the whole rounding-mode read (a padded spelling of a
/// directive-carrying rate must not read as "preference applies")
/// and the whole category assignment (no partial write).
/// Mutation-proven: checking only the last id in either loop
/// previously survived.
#[test]
fn garbled_first_id_refuses_the_whole_batch() {
    let conn = temp_conn();
    seed_rounding_rows(&conn);
    match run_list_tax_rate_rounding_modes(&conn, &[" r-trunc", "r-half"]) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "rate_ids"),
        other => panic!("expected Validation on rate_ids, got {other:?}"),
    }

    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();
    match run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![format!(" {} ", rate.id), rate.id.clone()],
        },
    ) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "tax_rate_ids"),
        other => panic!("expected Validation on tax_rate_ids, got {other:?}"),
    }
    assert_eq!(
        run_list_category_tax_rates(&conn).unwrap()[0].tax_rate_ids,
        vec![rate.id],
        "the refused set left the existing assignment untouched"
    );
}

/// Dependency counts project each reference kind onto its own
/// field: with one product, two categories and no sale lines
/// the tuple is exactly (1, 2, 0), so any pairwise field swap
/// in the DTO projection is visible. Mutation-proven: swapping
/// products/sale_lines previously survived on (0, 1, 0) counts.
#[test]
fn dependency_counts_project_each_kind_onto_its_own_field() {
    use std::str::FromStr;

    let conn = temp_conn();
    let store = Store::new(&conn);
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();

    store
        .create_product(
            "SKU-DEP",
            "Counted Product",
            kasirmu_core::Money {
                minor_units: 1000,
                currency: foundation::Currency::from_str("USD").unwrap(),
            },
            None,
            None,
            0,
            None,
        )
        .unwrap();
    store
        .set_product_tax_rates("SKU-DEP", std::slice::from_ref(&rate.id))
        .unwrap();
    for cat in ["cat-a", "cat-b"] {
        store.create_category(cat, cat, "#000000", "tag").unwrap();
        run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: cat.into(),
                tax_rate_ids: vec![rate.id.clone()],
            },
        )
        .unwrap();
    }

    let counts = run_tax_rate_dependency_counts(&conn, &rate.id).unwrap();
    assert_eq!(
        (counts.products, counts.categories, counts.sale_lines),
        (1, 2, 0)
    );
}

/// The category row preserves the core batch order (assignment
/// `created_at` order) instead of reversing or re-sorting it:
/// the junction rows are seeded with distinct timestamps so the
/// expected order is deterministic. Mutation-proven: reversing
/// the ids in the row projection previously survived.
#[test]
fn category_row_preserves_assignment_order() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let first = run_create_tax_rate(&conn, &create_args("First", 500)).unwrap();
    let second = run_create_tax_rate(&conn, &create_args("Second", 700)).unwrap();
    // Seed in reverse creation order with explicit timestamps:
    // `second` was assigned first, so it must list first.
    conn.execute(
        "INSERT INTO category_taxes (category_id, tax_rate_id, created_at) VALUES
         ('cat-1', ?1, '2026-01-01T00:00:01Z'),
         ('cat-1', ?2, '2026-01-01T00:00:02Z')",
        rusqlite::params![second.id, first.id],
    )
    .unwrap();

    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tax_rate_ids, vec![second.id, first.id]);
}

/// The DTO projection carries the rate's display string and its
/// timestamps onto their own fields: a seeded row with distinct
/// created/updated stamps lists with exactly those stamps (not
/// swapped), and the display rate is the exact percentage for the
/// stored bps, on the list path and the create path alike.
/// Mutation-proven: emptying `display_rate` in `to_dto` and
/// swapping `created_at`/`updated_at` there both previously
/// survived (no run_* fixture asserted either field).
#[test]
fn dto_projects_display_rate_and_timestamps_unswapped() {
    let conn = temp_conn();
    conn.execute(
        "INSERT INTO tax_rates
             (id, name, rate_bps, is_default, is_inclusive, is_active,
              created_at, updated_at)
         VALUES ('t-stamps', 'Stamped', 825, 0, 1, 1,
                 '2026-01-02T03:04:05Z', '2026-11-12T13:14:15Z')",
        [],
    )
    .unwrap();

    let rows = run_list_tax_rates(&conn).unwrap();
    let row = rows.iter().find(|r| r.id == "t-stamps").unwrap();
    assert_eq!(
        (
            row.rate_bps,
            row.display_rate.as_str(),
            row.created_at.as_str(),
            row.updated_at.as_str(),
        ),
        (825, "8.25%", "2026-01-02T03:04:05Z", "2026-11-12T13:14:15Z"),
        "listed DTO must project bps, display rate and stamps unswapped"
    );

    let created = run_create_tax_rate(&conn, &create_args("Small", 150)).unwrap();
    assert_eq!(created.display_rate, "1.50%");
}

/// Category rows follow the category list order (the order
/// `list_categories` returns), with unassigned categories omitted:
/// two assigned neighbours list in category order, each carrying
/// exactly its own rate. Mutation-proven: reversing the projected
/// rows previously survived (every earlier fixture listed at most
/// one assigned category).
#[test]
fn category_rows_follow_category_list_order() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    store
        .create_category("cat-a", "Alpha", "#000000", "tag")
        .unwrap();
    store
        .create_category("cat-b", "Beta", "#000000", "tag")
        .unwrap();
    let rate_a = run_create_tax_rate(&conn, &create_args("Rate A", 500)).unwrap();
    let rate_b = run_create_tax_rate(&conn, &create_args("Rate B", 700)).unwrap();
    for (category_id, rate_id) in [("cat-a", &rate_a.id), ("cat-b", &rate_b.id)] {
        run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: category_id.into(),
                tax_rate_ids: vec![rate_id.clone()],
            },
        )
        .unwrap();
    }

    let rows = run_list_category_tax_rates(&conn).unwrap();
    let projected: Vec<(&str, Vec<&str>)> = rows
        .iter()
        .map(|r| {
            (
                r.category_id.as_str(),
                r.tax_rate_ids.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        projected,
        vec![
            ("cat-a", vec![rate_a.id.as_str()]),
            ("cat-b", vec![rate_b.id.as_str()]),
        ],
        "category rows must keep category list order, rates attached"
    );
}

// ── Mutation survivors (2026-12-29 slice C): scope/window projection ──

/// A tenant-global rate names NO scope target and NO window bound on
/// every arm — legacy create, legacy update, and the list join.
/// Mutation-proven: populating `legal_entity_id` on the global scope
/// arm, or an `effective_to` bound on either legacy arm's window,
/// previously survived (earlier fixtures asserted only the `global`
/// label and the absent `effective_from`).
#[test]
fn global_scope_and_legacy_window_name_no_target_and_no_bounds() {
    let conn = temp_conn();
    let created = run_create_tax_rate(&conn, &create_args("Global VAT", 1100)).unwrap();
    let scope = created.scope.as_ref().unwrap();
    assert_eq!(scope.scope, "global");
    assert!(
        scope.legal_entity_id.is_none() && scope.location_id.is_none(),
        "global scope must name neither target"
    );
    let window = created.window.as_ref().unwrap();
    assert!(
        window.effective_from.is_none() && window.effective_to.is_none(),
        "legacy create window must carry no bound"
    );
    let updated =
        run_update_tax_rate(&conn, &update_args(&created.id, "Global VAT 2", 1200)).unwrap();
    let scope = updated.scope.as_ref().unwrap();
    assert_eq!(scope.scope, "global");
    assert!(scope.legal_entity_id.is_none() && scope.location_id.is_none());
    let window = updated.window.as_ref().unwrap();
    assert!(
        window.effective_from.is_none() && window.effective_to.is_none(),
        "legacy update window must carry no bound"
    );

    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    let scope = rows[0].scope.as_ref().unwrap();
    assert_eq!(scope.scope, "global");
    assert!(scope.legal_entity_id.is_none() && scope.location_id.is_none());
    let window = rows[0].window.as_ref().unwrap();
    assert!(window.effective_from.is_none() && window.effective_to.is_none());
}

/// The list DTO preserves the core listing order (by name), so the
/// configuration screen order is stable and not insertion order.
/// Mutation-proven: reversing the projected rows previously survived
/// (every earlier multi-row fixture looked rows up by name or id).
#[test]
fn list_tax_rates_preserves_name_order() {
    let conn = temp_conn();
    for name in ["Zebra VAT", "Alpha VAT", "Middle VAT"] {
        run_create_tax_rate(&conn, &create_args(name, 1100)).unwrap();
    }
    let names: Vec<String> = run_list_tax_rates(&conn)
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["Alpha VAT", "Middle VAT", "Zebra VAT"]);
}

/// A scoped update forwards the requested name verbatim: the DTO and
/// the stored row both carry it. Mutation-proven: substituting a
/// constant name in the scoped-update forwarding call previously
/// survived (earlier scoped-update fixtures asserted scope/window/
/// flags, never the name).
#[test]
fn scoped_update_forwards_name_verbatim() {
    let conn = temp_conn();
    let mut create = create_args("Scoped before", 700);
    create.location_id = Some("default".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();

    let mut update = update_args(&created.id, "Scoped after rename", 800);
    update.location_id = Some("default".into());
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    assert_eq!(updated.name, "Scoped after rename");
    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Scoped after rename");
}

/// The scope/window DTOs serialize camelCase — the keys the tax
/// configuration screen reads (`r.scope?.legalEntityId`,
/// `r.window?.effectiveFrom`). Mutation-proven: dropping either
/// `rename_all = "camelCase"` previously survived (no fixture
/// serialized these DTOs, so snake_case keys would have silently
/// blanked the scope/window form fields).
#[test]
fn scope_and_window_dto_wire_is_camel_case() {
    let scope = TaxRateScopeDto {
        scope: "legal_entity".into(),
        legal_entity_id: Some("ent-1".into()),
        location_id: None,
    };
    let value = serde_json::to_value(&scope).unwrap();
    assert_eq!(value["legalEntityId"], "ent-1");
    assert!(value.get("locationId").is_some_and(|v| v.is_null()));
    assert!(value.get("legal_entity_id").is_none());
    assert!(value.get("location_id").is_none());

    let window = TaxRateWindowDto {
        effective_from: Some("2026-01-01".into()),
        effective_to: Some("2027-01-01".into()),
    };
    let value = serde_json::to_value(&window).unwrap();
    assert_eq!(value["effectiveFrom"], "2026-01-01");
    assert_eq!(value["effectiveTo"], "2027-01-01");
    assert!(value.get("effective_from").is_none());
    assert!(value.get("effective_to").is_none());
}

/// An all-absent (legacy-shape) update of a rate that is stored
/// location-scoped and windowed must preserve that scope and window:
/// the returned DTO reports the stored tier, and claiming the
/// default flag clears only the location tier, never the
/// tenant-global default other locations price on.
#[test]
fn legacy_update_of_scoped_rate_preserves_scope_window_and_global_default() {
    let conn = temp_conn();
    let mut global = create_args("Global VAT", 1100);
    global.is_default = true;
    let global = run_create_tax_rate(&conn, &global).unwrap();

    let mut scoped = create_args("Loc VAT", 700);
    scoped.is_default = true;
    scoped.location_id = Some("default".into());
    scoped.effective_from = Some("2026-01-01".into());
    let scoped = run_create_tax_rate(&conn, &scoped).unwrap();

    // Legacy shape: no scope/window fields at all, default claimed.
    let mut update = update_args(&scoped.id, "Loc VAT 2", 800);
    update.is_default = true;
    let updated = run_update_tax_rate(&conn, &update).unwrap();

    let scope = updated.scope.as_ref().expect("scope reported");
    assert_eq!(scope.scope, "location");
    assert_eq!(scope.location_id.as_deref(), Some("default"));
    let window = updated.window.as_ref().expect("window reported");
    assert_eq!(window.effective_from.as_deref(), Some("2026-01-01"));
    assert!(window.effective_to.is_none());

    let rows = run_list_tax_rates(&conn).unwrap();
    let global_row = rows.iter().find(|r| r.id == global.id).unwrap();
    assert!(
        global_row.is_default,
        "global default must survive a location-tier default claim"
    );
    let scoped_row = rows.iter().find(|r| r.id == scoped.id).unwrap();
    assert!(scoped_row.is_default);
    assert_eq!(scoped_row.scope.as_ref().unwrap().scope, "location");
    assert_eq!(
        scoped_row
            .window
            .as_ref()
            .unwrap()
            .effective_from
            .as_deref(),
        Some("2026-01-01")
    );
}

/// Each legacy-preserve trigger stands alone: a scoped rate with NO
/// window and a windowed rate with NO scope must both route through
/// the scoped writer on an all-absent update. The combined fixture
/// above (location scope AND a window) cannot see either trigger
/// being dropped: scope-only routing sends a window-only rate down
/// the legacy arm, whose DTO reports no window; window-only routing
/// sends a scope-only rate down the legacy arm, whose default claim
/// clears the GLOBAL tier default and reprices unscoped sales.
/// Mutation-proven both ways (2026-12-30): deleting the window
/// disjuncts fails the window arms, deleting the scope disjunct
/// fails the scope arms.
#[test]
fn legacy_update_preserve_triggers_each_stand_alone() {
    // Scope-only arms (location, then legal entity), no window.
    for (label, entity, location) in [
        ("location", None, Some("default")),
        ("legal_entity", Some("default:default-legal-entity"), None),
    ] {
        let conn = temp_conn();
        let mut global = create_args("Global VAT", 1100);
        global.is_default = true;
        let global = run_create_tax_rate(&conn, &global).unwrap();

        let mut scoped = create_args("Scoped VAT", 700);
        scoped.is_default = true;
        scoped.legal_entity_id = entity.map(str::to_owned);
        scoped.location_id = location.map(str::to_owned);
        let scoped = run_create_tax_rate(&conn, &scoped).unwrap();

        let mut update = update_args(&scoped.id, "Scoped VAT 2", 800);
        update.is_default = true;
        let updated = run_update_tax_rate(&conn, &update).unwrap();
        assert_eq!(
            updated.scope.as_ref().unwrap().scope,
            label,
            "{label}-only rate must keep its tier on a legacy update"
        );
        assert!(
            updated.window.as_ref().unwrap().effective_from.is_none()
                && updated.window.as_ref().unwrap().effective_to.is_none(),
            "{label}-only rate has no window to report"
        );
        let rows = run_list_tax_rates(&conn).unwrap();
        let global_row = rows.iter().find(|r| r.id == global.id).unwrap();
        assert!(
            global_row.is_default,
            "{label}-tier default claim must not clear the global default"
        );
        let scoped_row = rows.iter().find(|r| r.id == scoped.id).unwrap();
        assert!(scoped_row.is_default);
        assert_eq!(scoped_row.scope.as_ref().unwrap().scope, label);
    }

    // Window-only arms (from-only, then to-only), global scope.
    for (from, to) in [(Some("2026-01-01"), None), (None, Some("2027-01-01"))] {
        let conn = temp_conn();
        let mut global = create_args("Global VAT", 1100);
        global.is_default = true;
        let global = run_create_tax_rate(&conn, &global).unwrap();

        let mut windowed = create_args("Windowed VAT", 700);
        windowed.effective_from = from.map(str::to_owned);
        windowed.effective_to = to.map(str::to_owned);
        let windowed = run_create_tax_rate(&conn, &windowed).unwrap();

        let mut update = update_args(&windowed.id, "Windowed VAT 2", 800);
        update.is_default = true;
        let updated = run_update_tax_rate(&conn, &update).unwrap();
        assert_eq!(updated.scope.as_ref().unwrap().scope, "global");
        let window = updated.window.as_ref().unwrap();
        assert_eq!(
            window.effective_from.as_deref(),
            from,
            "from-only window must survive a legacy update"
        );
        assert_eq!(
            window.effective_to.as_deref(),
            to,
            "to-only window must survive a legacy update"
        );
        // The claim is on the global tier, so it DOES take the
        // global default from the unwindowed row.
        let rows = run_list_tax_rates(&conn).unwrap();
        let global_row = rows.iter().find(|r| r.id == global.id).unwrap();
        assert!(
            !global_row.is_default,
            "windowed global default claim clears the global tier"
        );
        let windowed_row = rows.iter().find(|r| r.id == windowed.id).unwrap();
        assert!(windowed_row.is_default);
        assert_eq!(
            windowed_row
                .window
                .as_ref()
                .unwrap()
                .effective_from
                .as_deref(),
            from
        );
        assert_eq!(
            windowed_row
                .window
                .as_ref()
                .unwrap()
                .effective_to
                .as_deref(),
            to
        );
    }
}

// ── Archived-rate and batch-edge mutation pins ──────────────────────

/// An archived (soft-deleted) rate stays hidden from every command
/// door, not just the list: dependency counts answer the typed
/// `NotFound` the door documents for "unknown (or archived)" instead
/// of reading the archived row's real counts, neither update arm
/// resurrects it, and assigning it to a category refuses while
/// leaving the category's live assignment untouched.
/// Mutation-proven: an existence check that counts archived rows
/// (`SELECT COUNT(*) ... WHERE id = ?1` without the active filter)
/// in `run_tax_rate_dependency_counts` previously survived the
/// whole crate — the unknown-id pin cannot see it, because a
/// never-existing id is absent under both checks.
#[test]
fn archived_rate_stays_hidden_from_counts_update_and_assignment() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let live = run_create_tax_rate(&conn, &create_args("Live", 500)).unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone()],
        },
    )
    .unwrap();
    run_delete_tax_rate(&conn, &rate.id).unwrap();

    match run_tax_rate_dependency_counts(&conn, &rate.id) {
        Err(CoreError::NotFound { entity, id }) => {
            assert_eq!(entity, "tax_rate");
            assert_eq!(id, rate.id);
        }
        other => panic!("archived counts must refuse as NotFound, got {other:?}"),
    }

    // Neither update arm resurrects the archived row.
    let mut scoped = update_args(&rate.id, "Zombie", 500);
    scoped.location_id = Some("default".into());
    for args in [update_args(&rate.id, "Zombie", 500), scoped] {
        assert!(
            matches!(
                run_update_tax_rate(&conn, &args),
                Err(CoreError::NotFound {
                    entity: "tax_rate",
                    ..
                })
            ),
            "updating an archived rate must refuse as NotFound"
        );
    }
    let rows = run_list_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1, "the archived rate was not resurrected");
    assert_eq!(rows[0].id, live.id);

    // Assigning the archived rate refuses and preserves the live
    // assignment seeded after the archive.
    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![live.id.clone()],
        },
    )
    .unwrap();
    assert!(
        matches!(
            run_set_category_tax_rates(
                &conn,
                &SetCategoryTaxRatesArgs {
                    category_id: "cat-1".into(),
                    tax_rate_ids: vec![rate.id.clone()],
                },
            ),
            Err(CoreError::NotFound {
                entity: "tax_rate",
                ..
            })
        ),
        "assigning an archived rate must refuse as NotFound"
    );
    assert_eq!(
        run_list_category_tax_rates(&conn).unwrap()[0].tax_rate_ids,
        vec![live.id],
        "the refused assignment left the live assignment untouched"
    );
}

/// The rounding-mode batch read is total over its input shape: an
/// empty batch is an empty map (not a refusal — a caller with no
/// rates to resolve has nothing to fault), and duplicate or unknown
/// ids collapse to one `None` entry each instead of erroring or
/// dropping the known neighbours. Mutation-proven: refusing an
/// empty batch in `run_list_tax_rate_rounding_modes` previously
/// survived the whole crate.
#[test]
fn rounding_mode_batch_empty_duplicate_and_unknown_ids_are_total() {
    let conn = temp_conn();
    assert!(
        run_list_tax_rate_rounding_modes(&conn, &[])
            .unwrap()
            .is_empty(),
        "an empty batch reads as an empty map"
    );

    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();
    let modes =
        run_list_tax_rate_rounding_modes(&conn, &[&rate.id, &rate.id, "ghost-rate"]).unwrap();
    assert_eq!(modes.len(), 2, "duplicates collapse to one entry");
    assert_eq!(modes.get(&rate.id), Some(&None));
    assert_eq!(modes.get("ghost-rate"), Some(&None));
}

/// A category assignment set is a set: naming the same rate twice
/// stores one junction row, and clearing the set removes the
/// category from the listing entirely rather than leaving an
/// empty-ids row a consumer would read as "assigned to nothing
/// yet still configured".
#[test]
fn category_assignment_dedupes_and_clear_omits_the_row() {
    let conn = temp_conn();
    Store::new(&conn)
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    let rate = run_create_tax_rate(&conn, &create_args("VAT", 1100)).unwrap();

    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: vec![rate.id.clone(), rate.id.clone()],
        },
    )
    .unwrap();
    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].tax_rate_ids,
        vec![rate.id],
        "a duplicated rate id stores exactly one assignment"
    );

    run_set_category_tax_rates(
        &conn,
        &SetCategoryTaxRatesArgs {
            category_id: "cat-1".into(),
            tax_rate_ids: Vec::new(),
        },
    )
    .unwrap();
    assert!(
        run_list_category_tax_rates(&conn).unwrap().is_empty(),
        "a cleared category is omitted, not listed with empty ids"
    );
}

/// A scoped update forwards the requested rate exactly: the DTO and
/// the stored row carry the new bps, not a neighbour. Mutation
/// round 2026-12-31 (agent3 slice B): forwarding `rate_bps - 1` on
/// the scoped-update arm survived — scoped fixtures asserted
/// scope/window/flags/name, never the rate value, so a one-bps
/// understatement of a location tier's tax would have shipped.
#[test]
fn scoped_update_forwards_rate_bps_exactly() {
    let conn = temp_conn();
    let mut create = create_args("Scoped rate", 700);
    create.location_id = Some("default".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();

    let mut update = update_args(&created.id, "Scoped rate", 801);
    update.location_id = Some("default".into());
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    assert_eq!(updated.rate_bps, 801);

    let rows = run_list_tax_rates(&conn).unwrap();
    let row = rows.iter().find(|r| r.id == created.id).unwrap();
    assert_eq!(row.rate_bps, 801);
}

/// The preserve arm (all-absent scope args on a stored scoped row)
/// forwards the requested name and rate exactly while keeping the
/// stored tier. Mutation round 2026-12-31 (agent3 slice B):
/// substituting a constant name and forwarding `rate_bps + 1` on
/// this arm both survived — preserve fixtures asserted the tier
/// and flags, so a legacy-shaped edit could have renamed the rate
/// and overstated its bps by one with no test noticing.
#[test]
fn legacy_update_of_scoped_rate_forwards_name_and_rate_exactly() {
    let conn = temp_conn();
    let mut create = create_args("Preserve before", 700);
    create.location_id = Some("default".into());
    let created = run_create_tax_rate(&conn, &create).unwrap();

    let update = update_args(&created.id, "Preserve after rename", 901);
    let updated = run_update_tax_rate(&conn, &update).unwrap();
    assert_eq!(updated.name, "Preserve after rename");
    assert_eq!(updated.rate_bps, 901);
    assert_eq!(
        updated.scope.as_ref().unwrap().location_id.as_deref(),
        Some("default")
    );

    let rows = run_list_tax_rates(&conn).unwrap();
    let row = rows.iter().find(|r| r.id == created.id).unwrap();
    assert_eq!(row.name, "Preserve after rename");
    assert_eq!(row.rate_bps, 901);
}

/// When BOTH scope targets are set and one of them is blank, the
/// refusal names the blank field, not the mutual-exclusion fault:
/// the blank check used to run only when at most one target was
/// set, so `legal_entity_id = "ent-1", location_id = ""` reported
/// a mutual-exclusion error on `legal_entity_id` — sending the
/// operator to a field they filled in correctly while the garbled
/// field went unnamed. Both targets blank names the first field;
/// both targets well-formed keeps the mutual-exclusion refusal.
#[test]
fn scoped_scope_names_the_blank_target_when_both_are_set() {
    let refuse = |legal: Option<&str>, location: Option<&str>| match scoped_scope(legal, location) {
        Err(CoreError::Validation { field, message }) => (field, message),
        other => panic!("expected Validation for {legal:?}/{location:?}, got {other:?}"),
    };

    let (field, message) = refuse(Some("ent-1"), Some(""));
    assert_eq!(field, "location_id", "blank location must be named");
    assert!(
        message.contains("must not be empty"),
        "blank refusal, not mutual exclusion: {message}"
    );

    let (field, message) = refuse(Some("  "), Some("default"));
    assert_eq!(field, "legal_entity_id", "blank entity must be named");
    assert!(
        message.contains("must not be empty"),
        "blank refusal, not mutual exclusion: {message}"
    );

    let (field, _) = refuse(Some(""), Some(""));
    assert_eq!(field, "legal_entity_id", "both blank names the first field");

    let (field, message) = refuse(Some("ent-1"), Some("default"));
    assert_eq!(field, "legal_entity_id");
    assert!(
        message.contains("mutually exclusive"),
        "both well-formed keeps the mutual-exclusion refusal: {message}"
    );
}

// ── Property invariants over seeded authoring sequences ─────────────
//
// The tax arithmetic itself lives in foundation/core; what this crate
// owns is the authoring boundary. The money-relevant invariants at
// this boundary, checked after EVERY operation of a deterministic
// seeded sequence (valid and refused ops interleaved):
//
// 1. At most one default per scope tier among active rates — two
//    defaults in one tier would make the effective-rate answer
//    depend on row order, i.e. price sales from a rate nobody chose.
// 2. A refused op changes nothing: the full listed snapshot
//    (name/rate/flags/scope/window per row) is identical before and
//    after. A partial write on refusal (e.g. clearing a tier default
//    before a later validation fails) silently reprices the tier.
// 3. Every listed row carries a scope and window join, the scope
//    names at most one target, and the scope word matches the
//    target present.
// 4. Every listed rate is inside the authoring bound
//    0..=1_000_000 bps and its display_rate parses back to exactly
//    its rate_bps (the operator reads the display; the till charges
//    the bps — they must be the same number).
// 5. A successful default claim makes that row the sole default of
//    its tier; create/delete move the active count by exactly one.

type PropSnapshotRow = (
    String,
    String,
    i64,
    bool,
    bool,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn prop_snapshot(conn: &rusqlite::Connection) -> Vec<PropSnapshotRow> {
    let mut rows: Vec<PropSnapshotRow> = run_list_tax_rates(conn)
        .unwrap()
        .into_iter()
        .map(|dto| {
            let scope = dto.scope.expect("listed row carries its scope join");
            let window = dto.window.expect("listed row carries its window join");
            (
                dto.id,
                dto.name,
                dto.rate_bps,
                dto.is_default,
                dto.is_inclusive,
                scope.scope,
                scope.legal_entity_id,
                scope.location_id,
                window.effective_from,
                window.effective_to,
            )
        })
        .collect();
    rows.sort();
    rows
}

fn prop_parse_display_bps(display: &str) -> i64 {
    let body = display.strip_suffix('%').expect("display_rate ends in %");
    match body.split_once('.') {
        Some((major, frac)) => {
            assert_eq!(frac.len(), 2, "fraction is exactly two digits: {display}");
            major.parse::<i64>().unwrap() * 100 + frac.parse::<i64>().unwrap()
        }
        None => body.parse::<i64>().unwrap() * 100,
    }
}

fn prop_assert_invariants(conn: &rusqlite::Connection, ctx: &str) {
    let rows = run_list_tax_rates(conn).unwrap();
    let mut defaults_per_tier: HashMap<(String, Option<String>, Option<String>), usize> =
        HashMap::new();
    for dto in &rows {
        assert!(
            (0..=1_000_000).contains(&dto.rate_bps),
            "{ctx}: listed rate {} bps outside authoring bound",
            dto.rate_bps
        );
        assert_eq!(
            prop_parse_display_bps(&dto.display_rate),
            dto.rate_bps,
            "{ctx}: display_rate {} does not parse back to {} bps",
            dto.display_rate,
            dto.rate_bps
        );
        let scope = dto.scope.as_ref().expect("scope join present");
        assert!(dto.window.is_some(), "{ctx}: window join present");
        match scope.scope.as_str() {
            "global" => assert!(
                scope.legal_entity_id.is_none() && scope.location_id.is_none(),
                "{ctx}: global scope names no target"
            ),
            "legal_entity" => assert!(
                scope.legal_entity_id.is_some() && scope.location_id.is_none(),
                "{ctx}: entity scope names exactly the entity"
            ),
            "location" => assert!(
                scope.location_id.is_some() && scope.legal_entity_id.is_none(),
                "{ctx}: location scope names exactly the location"
            ),
            other => panic!("{ctx}: unknown scope word {other}"),
        }
        if let (Some(from), Some(to)) = (
            dto.window.as_ref().unwrap().effective_from.as_deref(),
            dto.window.as_ref().unwrap().effective_to.as_deref(),
        ) {
            assert!(from < to, "{ctx}: window {from}..{to} is non-empty");
        }
        if dto.is_default {
            *defaults_per_tier
                .entry((
                    scope.scope.clone(),
                    scope.legal_entity_id.clone(),
                    scope.location_id.clone(),
                ))
                .or_default() += 1;
        }
    }
    for (tier, count) in &defaults_per_tier {
        assert_eq!(*count, 1, "{ctx}: tier {tier:?} holds {count} defaults");
    }
}

#[test]
fn seeded_authoring_sequence_preserves_tier_default_and_refusal_invariants() {
    let conn = temp_conn();
    // Deterministic LCG; no proptest dev-dependency in this crate.
    let mut state: u64 = 0x5eed_0608_2026_1231;
    let mut next = move |bound: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % bound
    };
    let bps_choices: [i64; 10] = [
        0,
        1,
        550,
        1100,
        10000,
        12345,
        1_000_000,
        -1,
        1_000_001,
        i64::MAX,
    ];
    let windows: [(Option<&str>, Option<&str>); 6] = [
        (None, None),
        (Some("2026-01-01"), None),
        (None, Some("2027-01-01")),
        (Some("2026-06-01"), Some("2026-12-01")),
        (Some("2026-12-01"), Some("2026-06-01")), // inverted: refuse
        (Some("2026-13-01"), None),               // not a date: refuse
    ];

    for step in 0..240u64 {
        let before = prop_snapshot(&conn);
        let live_ids: Vec<String> = before.iter().map(|r| r.0.clone()).collect();
        let op = next(10);
        let ctx = format!("step {step} op {op}");
        // (result-is-ok, claimed-default row id, expected count delta)
        let outcome: (bool, Option<String>, i64) = match op {
            // Create in a random tier (0 global, 1 location, 2 entity,
            // 3 window-only global), sometimes invalid.
            0..=3 => {
                let mut args = create_args(&format!("Prop{step}"), bps_choices[next(10) as usize]);
                args.is_default = next(2) == 0;
                args.is_inclusive = next(2) == 0;
                match next(6) {
                    1 => args.location_id = Some("default".into()),
                    2 => args.legal_entity_id = Some("default:default-legal-entity".into()),
                    3 => {
                        // Both targets: mutual-exclusion refusal.
                        args.location_id = Some("default".into());
                        args.legal_entity_id = Some("default:default-legal-entity".into());
                    }
                    4 => args.location_id = Some("no-such-location".into()),
                    5 => args.location_id = Some("  ".into()),
                    _ => {}
                }
                let (from, to) = windows[next(6) as usize];
                args.effective_from = from.map(str::to_owned);
                args.effective_to = to.map(str::to_owned);
                let claimed = args.is_default;
                match run_create_tax_rate(&conn, &args) {
                    Ok(dto) => {
                        assert_eq!(dto.rate_bps, args.rate_bps, "{ctx}: create forwards bps");
                        assert_eq!(
                            dto.window.as_ref().unwrap().effective_from,
                            args.effective_from,
                            "{ctx}: create DTO window from"
                        );
                        assert_eq!(
                            dto.window.as_ref().unwrap().effective_to,
                            args.effective_to,
                            "{ctx}: create DTO window to"
                        );
                        (true, claimed.then_some(dto.id), 1)
                    }
                    Err(_) => (false, None, 0),
                }
            }
            // Update a live or unknown row; tier move, preserve-arm
            // (all-absent), or invalid shapes.
            4..=7 => {
                let id = if live_ids.is_empty() || next(5) == 0 {
                    format!("missing-{step}")
                } else {
                    live_ids[next(live_ids.len() as u64) as usize].clone()
                };
                let prior = before.iter().find(|r| r.0 == id).cloned();
                let mut args = update_args(
                    &id,
                    &format!("PropUp{step}"),
                    bps_choices[next(10) as usize],
                );
                args.is_default = next(2) == 0;
                args.is_inclusive = next(2) == 0;
                let preserve = next(3) == 0;
                if !preserve {
                    match next(4) {
                        1 => args.location_id = Some("default".into()),
                        2 => args.legal_entity_id = Some("default:default-legal-entity".into()),
                        3 => {
                            let (from, to) = windows[next(6) as usize];
                            args.effective_from = from.map(str::to_owned);
                            args.effective_to = to.map(str::to_owned);
                        }
                        _ => {}
                    }
                }
                let claimed = args.is_default;
                match run_update_tax_rate(&conn, &args) {
                    Ok(dto) => {
                        assert_eq!(dto.rate_bps, args.rate_bps, "{ctx}: update forwards bps");
                        if preserve {
                            let prior = prior.expect("successful update had a prior row");
                            let scope = dto.scope.as_ref().unwrap();
                            assert_eq!(scope.scope, prior.5, "{ctx}: preserve-arm scope word");
                            assert_eq!(
                                scope.legal_entity_id, prior.6,
                                "{ctx}: preserve-arm entity"
                            );
                            assert_eq!(scope.location_id, prior.7, "{ctx}: preserve-arm location");
                            let window = dto.window.as_ref().unwrap();
                            assert_eq!(
                                window.effective_from, prior.8,
                                "{ctx}: preserve-arm window from"
                            );
                            assert_eq!(
                                window.effective_to, prior.9,
                                "{ctx}: preserve-arm window to"
                            );
                        }
                        (true, claimed.then_some(dto.id), 0)
                    }
                    Err(_) => (false, None, 0),
                }
            }
            // Delete a live, unknown, or garbled id.
            _ => {
                let id = match next(4) {
                    0 => format!("missing-{step}"),
                    1 => " padded ".to_owned(),
                    _ if !live_ids.is_empty() => {
                        live_ids[next(live_ids.len() as u64) as usize].clone()
                    }
                    _ => format!("missing-{step}"),
                };
                match run_delete_tax_rate(&conn, &id) {
                    Ok(()) => (true, None, -1),
                    Err(err) => {
                        if id == " padded " {
                            assert!(
                                matches!(err, CoreError::Validation { field: "id", .. }),
                                "{ctx}: garbled delete id is Validation, got {err:?}"
                            );
                        }
                        (false, None, 0)
                    }
                }
            }
        };

        let after = prop_snapshot(&conn);
        if outcome.0 {
            assert_eq!(
                after.len() as i64,
                before.len() as i64 + outcome.2,
                "{ctx}: active count moves by exactly the op delta"
            );
        } else {
            assert_eq!(
                after, before,
                "{ctx}: refused op must leave every listed row unchanged"
            );
        }
        if let Some(claimed_id) = &outcome.1 {
            let claimed = after
                .iter()
                .find(|r| &r.0 == claimed_id)
                .expect("claimed row is listed");
            assert!(claimed.3, "{ctx}: claimed row holds the default flag");
            let tier_defaults = after
                .iter()
                .filter(|r| r.3 && r.5 == claimed.5 && r.6 == claimed.6 && r.7 == claimed.7)
                .count();
            assert_eq!(
                tier_defaults, 1,
                "{ctx}: successful claim is the sole default of its tier"
            );
        }
        prop_assert_invariants(&conn, &ctx);
    }
}

#[test]
fn rate_bound_boundary_sweep_refuses_outside_and_displays_exactly_inside() {
    let conn = temp_conn();
    let inside: [i64; 14] = [
        0, 1, 9, 10, 99, 100, 101, 1100, 9999, 10000, 10001, 123456, 999_999, 1_000_000,
    ];
    let mut previous_display_bps = -1;
    for bps in inside {
        let dto = run_create_tax_rate(&conn, &create_args(&format!("Bound{bps}"), bps)).unwrap();
        assert_eq!(dto.rate_bps, bps);
        let displayed = prop_parse_display_bps(&dto.display_rate);
        assert_eq!(displayed, bps, "display parses back at {bps} bps");
        assert!(
            displayed > previous_display_bps,
            "displayed rate is strictly monotone in bps"
        );
        previous_display_bps = displayed;
    }
    let count_before = run_list_tax_rates(&conn).unwrap().len();
    for bps in [-1, 1_000_001, i64::MIN, i64::MAX] {
        // Both arms: legacy (all-absent) and scoped (window present).
        let mut legacy = create_args("BoundRefused", bps);
        assert!(
            matches!(
                run_create_tax_rate(&conn, &legacy),
                Err(CoreError::Validation { .. })
            ),
            "legacy create refuses {bps} bps as Validation"
        );
        legacy.effective_from = Some("2026-01-01".into());
        assert!(
            matches!(
                run_create_tax_rate(&conn, &legacy),
                Err(CoreError::Validation { .. })
            ),
            "scoped create refuses {bps} bps as Validation"
        );
    }
    assert_eq!(
        run_list_tax_rates(&conn).unwrap().len(),
        count_before,
        "refused boundary creates write nothing"
    );
    prop_assert_invariants(&conn, "boundary sweep");
}

/// The refusal MESSAGE names the garbled field, not a constant: the
/// operator reads the message, so a blank `location_id` whose
/// message blames `legal_entity_id` (or a garbled `category_id`
/// whose message blames `id`) sends them to a field they filled in
/// correctly while the garbled field goes unnamed — the exact
/// misdirection `scoped_scope`'s blank-first ordering exists to
/// prevent. Mutation round 2027-01-01 (agent3 slice C): replacing
/// the interpolated field in both refusal messages with a constant
/// survived — every earlier fixture asserted the typed `field`
/// variant and a message substring, never that the message itself
/// names the same field.
#[test]
fn refusal_messages_name_the_garbled_field_not_a_constant() {
    let message_of = |err: CoreError| match err {
        CoreError::Validation { field, message } => (field, message),
        other => panic!("expected Validation, got {other:?}"),
    };

    let (field, message) = message_of(scoped_scope(Some("ent-1"), Some("")).unwrap_err());
    assert_eq!(field, "location_id");
    assert!(
        message.starts_with("location_id must not be empty"),
        "blank-location message must name location_id: {message}"
    );

    let (field, message) = message_of(scoped_scope(Some(""), Some("default")).unwrap_err());
    assert_eq!(field, "legal_entity_id");
    assert!(
        message.starts_with("legal_entity_id must not be empty"),
        "blank-entity message must name legal_entity_id: {message}"
    );

    let conn = temp_conn();
    let (field, message) = message_of(
        run_set_category_tax_rates(
            &conn,
            &SetCategoryTaxRatesArgs {
                category_id: " cat-1".into(),
                tax_rate_ids: vec![],
            },
        )
        .unwrap_err(),
    );
    assert_eq!(field, "category_id");
    assert!(
        message.starts_with("category_id must not be blank"),
        "garbled-category message must name category_id: {message}"
    );

    let (field, message) =
        message_of(run_list_tax_rate_rounding_modes(&conn, &[" r-1"]).unwrap_err());
    assert_eq!(field, "rate_ids");
    assert!(
        message.starts_with("rate_ids must not be blank"),
        "garbled-batch message must name rate_ids: {message}"
    );
}

/// The command list door projects a stored rate exactly, like the
/// repository door beside it (`bounded_rate_bps` in
/// `repository.rs`): a stored `rate_bps` outside the authoring
/// bound `0..=MAX_TAX_RATE_BPS` (TAX-04) refuses the listing
/// instead of vending a DTO the authoring door would reject. The
/// schema CHECK only floors the column at 0, so an over-ceiling
/// rate arrives constraint-clean from a foreign writer and a
/// negative rate via tampered/restored material; presented as a
/// normal row it looks editable (saving it back refuses on the
/// bound) while pricing from it charges tax nobody authored, or
/// negates it. Garbage parked on an archived row stays hidden and
/// must not block the live listing, and the bound endpoints are
/// legal rates that still list exactly.
#[test]
fn list_refuses_stored_out_of_bound_rate_bps_like_the_repository() {
    let conn = temp_conn();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active)
         VALUES ('t-corrupt', 'Corrupt VAT', 1100, 0, 0, 1),
                ('t-arch', 'Archived VAT', 9999999, 0, 0, 0)",
        [],
    )
    .unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert!(rows.iter().any(|r| r.id == "t-corrupt"));
    assert!(
        rows.iter().all(|r| r.id != "t-arch"),
        "archived garbage must not block or enter the live listing"
    );

    // The schema CHECK (rate_bps >= 0) refuses planting a negative
    // row; bypass it to prove the door still refuses a tampered one.
    // The over-ceiling values need no bypass: no CHECK caps them.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [-1_i64, 1_000_001, i64::MAX] {
        conn.execute(
            "UPDATE tax_rates SET rate_bps = ?1 WHERE id = 't-corrupt'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = run_list_tax_rates(&conn).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "rate_bps"),
            "stored rate_bps={bad} must refuse the list, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    for legal in [0_i64, 1_000_000] {
        conn.execute(
            "UPDATE tax_rates SET rate_bps = ?1 WHERE id = 't-corrupt'",
            rusqlite::params![legal],
        )
        .unwrap();
        let rows = run_list_tax_rates(&conn).unwrap();
        let row = rows.iter().find(|r| r.id == "t-corrupt").unwrap();
        assert_eq!(row.rate_bps, legal);
    }
}

/// The command list door projects stored `is_active` exactly, like
/// the repository door beside it (`project_row` in
/// `repository.rs`): only 0 (archived, hidden) and 1 (live) are
/// booleans. The core list filters `is_active = 1` in SQL, so a
/// tampered/restored 2 or -1 on the default rate used to vanish
/// from the configuration listing with no error anywhere — the
/// operator sees no default while sales fall back untaxed or to
/// another tier. Garbage parked on an archived row (is_active = 0)
/// stays hidden and must not block the live listing.
#[test]
fn list_refuses_non_boolean_stored_is_active_like_the_repository() {
    let conn = temp_conn();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active)
         VALUES ('t-corrupt', 'Corrupt VAT', 1100, 1, 0, 1),
                ('t-arch', 'Archived VAT', 9999999, 0, 0, 0)",
        [],
    )
    .unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert!(rows.iter().any(|r| r.id == "t-corrupt"));
    assert!(
        rows.iter().all(|r| r.id != "t-arch"),
        "archived garbage must not block or enter the live listing"
    );

    // The 20261229 boolean CHECK refuses planting a corrupt row;
    // bypass it to prove the door still refuses a tampered one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE tax_rates SET is_active = ?1 WHERE id = 't-corrupt'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = run_list_tax_rates(&conn).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, message }
                if *field == "is_active" && message.contains("t-corrupt")),
            "stored is_active={bad} must refuse the list naming the rate, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute(
        "UPDATE tax_rates SET is_active = 1 WHERE id = 't-corrupt'",
        [],
    )
    .unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert!(
        rows.iter().any(|r| r.id == "t-corrupt"),
        "restored boolean lists again"
    );
}

/// The command list door refuses a stored garbled scope id, naming
/// the garbled column. NULL means unscoped, so a present-but-blank
/// `location_id` / `legal_entity_id` names no tier, and a padded or
/// control-bearing spelling can never exact-match the tier row it
/// almost names: the scoped resolver matches scope columns exactly,
/// so such a rate silently never prices its tier while this listing
/// vended it as scoped (or, for the blank spelling, core's scope
/// list refused it as "scoped to both", sending the operator to a
/// mutual-exclusion fault that does not exist). The authoring door
/// already names the blank target (`scoped_scope`); the stored
/// door must name the same field. Garbage on an archived row stays
/// hidden and must not block the live listing.
#[test]
fn list_refuses_stored_garbled_scope_id_naming_the_column() {
    let conn = temp_conn();
    // FK enforcement would refuse planting the corrupt spellings;
    // a tampered/restored row is exactly the material under test.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active,
                                location_id)
         VALUES ('t-scope', 'Scoped VAT', 1100, 0, 0, 1, NULL),
                ('t-arch-scope', 'Archived VAT', 1100, 0, 0, 0, ' default ')",
        [],
    )
    .unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert!(rows.iter().any(|r| r.id == "t-scope"));
    assert!(
        rows.iter().all(|r| r.id != "t-arch-scope"),
        "archived garbage must not block or enter the live listing"
    );

    for (column, bad) in [
        ("location_id", ""),
        ("location_id", " default "),
        ("legal_entity_id", "  "),
        ("legal_entity_id", "ent\u{1}1"),
    ] {
        conn.execute(
            &format!("UPDATE tax_rates SET {column} = ?1 WHERE id = 't-scope'"),
            rusqlite::params![bad],
        )
        .unwrap();
        let err = run_list_tax_rates(&conn).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, message }
                if *field == column && message.contains("t-scope")),
            "stored {column}={bad:?} must refuse the list naming the column, got {err:?}"
        );
        conn.execute(
            &format!("UPDATE tax_rates SET {column} = NULL WHERE id = 't-scope'"),
            [],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    let rows = run_list_tax_rates(&conn).unwrap();
    assert!(
        rows.iter().any(|r| r.id == "t-scope"),
        "restored unscoped row lists again"
    );
}

/// The rounding-mode batch read projects a requested row's stored
/// `is_active` exactly, like the list door beside it
/// (`run_list_tax_rates`): only 0 (archived, directive hidden) and
/// 1 (live) are booleans. The core batch filters `is_active = 1`
/// in SQL, so a tampered/restored 2 or -1 on a rate carrying
/// a statutory directive used to read as `None` ("the preference
/// applies") — silently dropping the directive that outranks the
/// preference and rounding tax by the wrong rule, the same silent
/// drop the garbled-id refusal above exists to prevent. A corrupt
/// flag on a row the batch did not request must not block the read,
/// and archived/unknown ids keep the documented `None` contract.
#[test]
fn rounding_modes_refuse_non_boolean_stored_is_active_on_requested_rate() {
    let conn = temp_conn();
    seed_rounding_rows(&conn);
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, rounding_mode, is_active)
         VALUES ('r-arch', 'Archived', 1000, 'truncate', 0)",
        [],
    )
    .unwrap();

    // The boolean CHECK refuses planting a corrupt flag; bypass it
    // to prove the door still refuses a tampered one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in ["2", "-1"] {
        conn.execute(
            &format!("UPDATE tax_rates SET is_active = {bad} WHERE id = 'r-trunc'"),
            [],
        )
        .unwrap();
        let err = run_list_tax_rate_rounding_modes(&conn, &["r-half", "r-trunc"]).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, message }
                if *field == "is_active" && message.contains("r-trunc")),
            "stored is_active={bad} must refuse the batch naming the rate, got {err:?}"
        );
        // A corrupt flag on an unrequested row does not block reads
        // of other rates, and archived/unknown still read `None`.
        let modes =
            run_list_tax_rate_rounding_modes(&conn, &["r-half", "r-arch", "r-ghost"]).unwrap();
        assert_eq!(
            modes.get("r-half"),
            Some(&Some(kasirmu_core::tax_rate::RoundingMode::HalfUp)),
        );
        assert_eq!(modes.get("r-arch"), Some(&None));
        assert_eq!(modes.get("r-ghost"), Some(&None));
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute(
        "UPDATE tax_rates SET is_active = 1 WHERE id = 'r-trunc'",
        [],
    )
    .unwrap();
    let modes = run_list_tax_rate_rounding_modes(&conn, &["r-trunc"]).unwrap();
    assert_eq!(
        modes.get("r-trunc"),
        Some(&Some(kasirmu_core::tax_rate::RoundingMode::Truncate)),
        "restored boolean reads its directive again"
    );
}

/// The targeted command doors project a stored `is_active` exactly,
/// like the list and rounding-mode doors beside them: only 0
/// (archived) and 1 (live) are booleans. Every core door behind
/// update/delete/dependency-counts/category-assignment filters
/// `is_active = 1` in SQL, so a tampered/restored 2, -1, or a
/// type-variant flag (`'active'` TEXT, 1.5 REAL, a BLOB — none of
/// which the column affinity normalises) used to answer `NotFound`
/// on all of them: indistinguishable from a rate that does not
/// exist, so the operator cannot tell a vanished default rate from
/// a typo, and no door names the corrupt field to repair. The
/// list/rounding doors already refuse the integer spellings; the
/// type variants reached them as an opaque `Db` conversion error
/// instead of the typed refusal. Archived (0) and genuinely
/// unknown ids keep their `NotFound` contract, and a refused door
/// writes nothing.
#[test]
fn targeted_doors_refuse_corrupt_is_active_instead_of_not_found() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    store
        .create_category("cat-1", "Food", "#000000", "tag")
        .unwrap();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active)
         VALUES ('t-live', 'Live VAT', 1100, 0, 0, 1),
                ('t-corrupt', 'Corrupt VAT', 1100, 0, 0, 1)",
        [],
    )
    .unwrap();
    let assign = |ids: Vec<String>| SetCategoryTaxRatesArgs {
        category_id: "cat-1".into(),
        tax_rate_ids: ids,
    };
    run_set_category_tax_rates(&conn, &assign(vec!["t-live".into()])).unwrap();

    // The boolean CHECK refuses planting a corrupt flag; bypass it
    // to prove the doors still refuse a tampered one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in ["2", "-1", "'active'", "1.5", "x'01'"] {
        conn.execute(
            &format!("UPDATE tax_rates SET is_active = {bad} WHERE id = 't-corrupt'"),
            [],
        )
        .unwrap();
        let doors: Vec<(&str, Result<(), CoreError>)> = vec![
            (
                "dependency counts",
                run_tax_rate_dependency_counts(&conn, "t-corrupt").map(|_| ()),
            ),
            ("delete", run_delete_tax_rate(&conn, "t-corrupt")),
            (
                "update",
                run_update_tax_rate(&conn, &update_args("t-corrupt", "Renamed", 1200)).map(|_| ()),
            ),
            (
                "category assignment",
                run_set_category_tax_rates(&conn, &assign(vec!["t-corrupt".into()])),
            ),
            ("list", run_list_tax_rates(&conn).map(|_| ())),
            (
                "rounding modes",
                run_list_tax_rate_rounding_modes(&conn, &["t-corrupt"]).map(|_| ()),
            ),
        ];
        for (door, result) in doors {
            let err = result.unwrap_err();
            assert!(
                matches!(&err, CoreError::Validation { field, message }
                    if *field == "is_active" && message.contains("t-corrupt")),
                "stored is_active={bad} must refuse {door} naming the rate, got {err:?}"
            );
        }
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    // Nothing was written through a refused door: the name, the
    // assignment, and the row itself survive, and restoring the
    // boolean makes every door answer normally again.
    let name: String = conn
        .query_row(
            "SELECT name FROM tax_rates WHERE id = 't-corrupt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Corrupt VAT", "refused update must not rename");
    let rows = run_list_category_tax_rates(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].tax_rate_ids,
        vec!["t-live"],
        "refused assignment must not replace the stored one"
    );
    conn.execute(
        "UPDATE tax_rates SET is_active = 1 WHERE id = 't-corrupt'",
        [],
    )
    .unwrap();
    run_tax_rate_dependency_counts(&conn, "t-corrupt").unwrap();
    assert!(
        run_list_tax_rates(&conn)
            .unwrap()
            .iter()
            .any(|r| r.id == "t-corrupt"),
        "restored boolean lists again"
    );

    // Archived and unknown keep the documented NotFound contract.
    conn.execute(
        "UPDATE tax_rates SET is_active = 0 WHERE id = 't-corrupt'",
        [],
    )
    .unwrap();
    for (door, result) in [
        (
            "dependency counts",
            run_tax_rate_dependency_counts(&conn, "t-corrupt").map(|_| ()),
        ),
        ("delete", run_delete_tax_rate(&conn, "t-corrupt")),
        (
            "update",
            run_update_tax_rate(&conn, &update_args("t-corrupt", "Renamed", 1200)).map(|_| ()),
        ),
        (
            "category assignment",
            run_set_category_tax_rates(&conn, &assign(vec!["t-corrupt".into()])),
        ),
    ] {
        let err = result.unwrap_err();
        assert!(
            matches!(err, CoreError::NotFound { .. }),
            "archived rate must keep NotFound on {door}, got {err:?}"
        );
    }
    let err = run_tax_rate_dependency_counts(&conn, "t-ghost").unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "unknown rate must keep NotFound, got {err:?}"
    );
}

//! Unit tests for the fiscal command bodies (Wave-A test relocation: moved
//! out of `apps/desktop-client/src/commands/fiscal_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `fiscal.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves `Store`, `run_upsert` and the write DTO. The desktop
//! file carried its own test-local `run_upsert` helper because the shell's
//! command body was not reachable headlessly; the bridge now exposes the real
//! `run_upsert` (and owns the RFC-3339 stamp itself), so every case below calls
//! the production function directly and the duplicate helper is gone. Database
//! handles come from the crate's own `testing::temp_conn` harness rather than
//! a direct `migrations::fresh_db` call — the same fully-migrated in-memory
//! database, reached through the shared seam.

use super::*;
use crate::testing::temp_conn;

fn upsert_args(
    entity: &str,
    kind: &str,
    padding: i64,
    reset: &str,
) -> UpsertDocumentNumberSequenceArgs {
    UpsertDocumentNumberSequenceArgs {
        legal_entity_id: entity.into(),
        document_kind: kind.into(),
        prefix: "INV/".into(),
        reset_period: reset.into(),
        padding,
    }
}

/// The entity id migration 20260908 seeds for the 'default' tenant — the
/// table's FK to legal_entities refuses any other value on a fresh db.
const SEEDED_ENTITY: &str = "default:default-legal-entity";

#[test]
fn upsert_then_read_round_trips_the_series() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    run_upsert(&conn, &upsert_args(SEEDED_ENTITY, "invoice", 4, "yearly")).unwrap();
    let seq = store
        .document_number_sequence(SEEDED_ENTITY, "invoice")
        .unwrap()
        .expect("a configured series must read back");
    assert_eq!(seq.prefix, "INV/");
    assert_eq!(seq.current_value, 0, "upsert never touches the counter");
    assert_eq!(seq.reset_period, "yearly");
    assert_eq!(seq.padding, 4);
}

#[test]
fn upsert_twice_reconfigures_without_resetting_the_counter() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    run_upsert(&conn, &upsert_args(SEEDED_ENTITY, "invoice", 4, "never")).unwrap();
    conn.execute(
        "UPDATE document_number_sequences SET current_value = 41 WHERE legal_entity_id = 'default:default-legal-entity'",
        [],
    )
    .unwrap();
    run_upsert(&conn, &upsert_args(SEEDED_ENTITY, "invoice", 2, "monthly")).unwrap();
    let seq = store
        .document_number_sequence(SEEDED_ENTITY, "invoice")
        .unwrap()
        .unwrap();
    assert_eq!(
        seq.current_value, 41,
        "reconfiguration must not gap a statutory series"
    );
    assert_eq!(seq.padding, 2);
    assert_eq!(seq.reset_period, "monthly");
}

#[test]
fn unknown_reset_period_is_refused() {
    let conn = temp_conn();
    let err = run_upsert(&conn, &upsert_args(SEEDED_ENTITY, "invoice", 0, "weekly")).unwrap_err();
    match err {
        BridgeError::Core { message, .. } => {
            assert!(message.contains("reset_period"), "got: {message}");
        }
        other => panic!("expected typed validation, got {other:?}"),
    }
}

#[test]
fn negative_padding_is_refused() {
    let conn = temp_conn();
    assert!(run_upsert(&conn, &upsert_args(SEEDED_ENTITY, "invoice", -1, "never")).is_err());
}

#[test]
fn unconfigured_entity_kind_reads_none() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    assert!(
        store
            .document_number_sequence("ent-x", "receipt")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn issue_tax_invoice_scoped_rejects_invalid_token() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let result = issue_tax_invoice_scoped(&ctx, "invalid-token", "sale-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn get_sale_statutory_number_scoped_rejects_invalid_token() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let result = get_sale_statutory_number_scoped(&ctx, "invalid-token", "sale-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Slice 10: scoped doors ──────────────────────────────────────────

#[tokio::test]
async fn fiscal_scoped_upsert_read_list_and_gates() {
    use kasirmu_core::permissions;

    let tb = crate::testing::TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    {
        // The session store DB is not the migration-seeded default tenant,
        // so the entity the sequence FK names must exist there explicitly.
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        guard
            .execute(
                "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name) VALUES (?1, 'default', 'Slice10 Entity')",
                [SEEDED_ENTITY],
            )
            .expect("seed legal entity in store db");
    }
    let ctx = tb.ctx();
    let args = upsert_args(SEEDED_ENTITY, "invoice", 4, "yearly");

    // Read-only cannot write; edit-only cannot read (exact-permission roles).
    assert!(matches!(
        upsert_document_number_sequence_scoped(&ctx, &read, &args).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_document_number_sequence_scoped(&ctx, &edit, SEEDED_ENTITY, "invoice").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_document_number_sequences_scoped(&ctx, &edit).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Invalid session on each door shape.
    assert!(matches!(
        get_document_number_sequence_scoped(&ctx, "bogus", SEEDED_ENTITY, "invoice").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        upsert_document_number_sequence_scoped(&ctx, "bogus", &args).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_document_number_sequences_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_document_number_sequences_for_entity_scoped(&ctx, "bogus", SEEDED_ENTITY).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_fiscal_schemes_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));

    // Unconfigured pair reads None before any upsert.
    assert!(
        get_document_number_sequence_scoped(&ctx, &read, SEEDED_ENTITY, "invoice")
            .await
            .expect("get unconfigured")
            .is_none()
    );

    upsert_document_number_sequence_scoped(&ctx, &edit, &args)
        .await
        .expect("scoped upsert");
    // Validation still refuses through the scoped door.
    assert!(
        upsert_document_number_sequence_scoped(
            &ctx,
            &edit,
            &upsert_args(SEEDED_ENTITY, "invoice", -1, "never"),
        )
        .await
        .is_err()
    );
    assert!(
        upsert_document_number_sequence_scoped(
            &ctx,
            &edit,
            &upsert_args(SEEDED_ENTITY, "invoice", 0, "weekly"),
        )
        .await
        .is_err()
    );

    let seq = get_document_number_sequence_scoped(&ctx, &read, SEEDED_ENTITY, "invoice")
        .await
        .expect("get configured")
        .expect("present");
    assert_eq!(seq.prefix, "INV/");
    assert_eq!(seq.padding, 4);
    assert_eq!(seq.current_value, 0);

    let all = list_document_number_sequences_scoped(&ctx, &read)
        .await
        .expect("list all");
    assert!(all.iter().any(|s| s.document_kind == "invoice"));
    let per_entity = list_document_number_sequences_for_entity_scoped(&ctx, &read, SEEDED_ENTITY)
        .await
        .expect("list per entity");
    assert_eq!(per_entity.len(), all.len());
    assert!(
        list_document_number_sequences_for_entity_scoped(&ctx, &read, "ghost-entity")
            .await
            .expect("list ghost entity")
            .is_empty()
    );

    // Schemes list is a read door; content depends on seeding, shape does not.
    let _schemes = list_fiscal_schemes_scoped(&ctx, &read)
        .await
        .expect("list schemes");
}

#[tokio::test]
async fn fiscal_tax_invoice_and_statutory_number_gates_and_unknown_sale() {
    use kasirmu_core::permissions;

    let tb = crate::testing::TestBridge::new();
    let process = tb.token_granting(permissions::SALES_PROCESS).await;
    let view = tb.token_granting(permissions::SALES_VIEW).await;
    let ctx = tb.ctx();

    // Exact-permission split between issuing and reading.
    assert!(matches!(
        issue_tax_invoice_scoped(&ctx, &view, "sale-ghost").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sale_statutory_number_scoped(&ctx, &process, "sale-ghost").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Authorized but unknown sale refuses / reads honestly, never panics.
    assert!(
        issue_tax_invoice_scoped(&ctx, &process, "sale-ghost")
            .await
            .is_err(),
        "issuing for a ghost sale must refuse"
    );
    match get_sale_statutory_number_scoped(&ctx, &view, "sale-ghost").await {
        Ok(None) => {}
        other => panic!("ghost sale statutory number must read None, got {other:?}"),
    }
}

#[tokio::test]
async fn fiscal_upsert_refuses_entity_outside_assignment_scope() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    use kasirmu_core::permissions;

    let tb = crate::testing::TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        guard
            .execute(
                "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name) VALUES (?1, 'default', 'Scoped Entity')",
                [SEEDED_ENTITY],
            )
            .expect("seed legal entity in store db");
    }
    let ctx = tb.ctx();
    {
        // Location-scoped to the session store, which does not belong to
        // SEEDED_ENTITY in the global identity DB: the entity resource is
        // outside this caller's assignment.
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
    let result = upsert_document_number_sequence_scoped(
        &ctx,
        &edit,
        &upsert_args(SEEDED_ENTITY, "invoice", 4, "never"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "settings:edit in one location must not reconfigure another entity's series: {result:?}"
    );
}

// ── Slice 29e: fiscal fault doors ───────────────────────────────────
//
// The slice-10 sweep pinned gates and the scoped CRUD, but no fault
// ever reached a fiscal door: the `store db lock` arm of all seven
// scoped doors and the query-error closing lines were unexercised.
// A fault swallowed as "no series configured" would present a
// broken store as one with no statutory numbering.

/// Every scoped fiscal door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all seven.
async fn s29e_all_fiscal_doors(
    tb: &crate::testing::TestBridge,
    read: &str,
    edit: &str,
    process: &str,
    view: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = tb.ctx();
    vec![
        (
            "get_document_number_sequence",
            get_document_number_sequence_scoped(&ctx, read, SEEDED_ENTITY, "invoice")
                .await
                .map(|_| ()),
        ),
        (
            "upsert_document_number_sequence",
            upsert_document_number_sequence_scoped(
                &ctx,
                edit,
                &upsert_args(SEEDED_ENTITY, "invoice", 4, "never"),
            )
            .await,
        ),
        (
            "list_document_number_sequences",
            list_document_number_sequences_scoped(&ctx, read)
                .await
                .map(|_| ()),
        ),
        (
            "list_document_number_sequences_for_entity",
            list_document_number_sequences_for_entity_scoped(&ctx, read, SEEDED_ENTITY)
                .await
                .map(|_| ()),
        ),
        (
            "list_fiscal_schemes",
            list_fiscal_schemes_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "issue_tax_invoice",
            issue_tax_invoice_scoped(&ctx, process, "sale-x")
                .await
                .map(|_| ()),
        ),
        (
            "get_sale_statutory_number",
            get_sale_statutory_number_scoped(&ctx, view, "sale-x")
                .await
                .map(|_| ()),
        ),
    ]
}

async fn s29e_fiscal_tokens(tb: &crate::testing::TestBridge) -> (String, String, String, String) {
    use kasirmu_core::permissions;
    (
        tb.token_granting(permissions::SETTINGS_READ).await,
        tb.token_granting(permissions::SETTINGS_EDIT).await,
        tb.token_granting(permissions::SALES_PROCESS).await,
        tb.token_granting(permissions::SALES_VIEW).await,
    )
}

#[tokio::test]
async fn s29e_poisoned_store_lock_is_internal_for_every_fiscal_door() {
    let tb = crate::testing::TestBridge::new();
    let (read, edit, process, view) = s29e_fiscal_tokens(&tb).await;
    // Control: the same setup answers before the poison.
    assert!(
        list_document_number_sequences_scoped(&tb.ctx(), &read)
            .await
            .is_ok()
    );
    let store_conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let doors = s29e_all_fiscal_doors(&tb, &read, &edit, &process, &view).await;
    assert_eq!(doors.len(), 7, "every scoped fiscal door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_broken_store_tables_refuse_not_empty_for_every_fiscal_door() {
    // With the fiscal tables gone, every scoped door faults as a Core
    // (Db) error. An Ok(None)/Ok(empty) here would present a broken
    // store DB as one with no statutory numbering configured.
    let tb = crate::testing::TestBridge::new();
    let (read, edit, process, view) = s29e_fiscal_tokens(&tb).await;
    {
        let store_conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS document_number_sequences;
             DROP TABLE IF EXISTS fiscal_schemes;
             DROP TABLE IF EXISTS sales;
             DROP TABLE IF EXISTS locations;",
        )
        .unwrap();
    }
    let doors = s29e_all_fiscal_doors(&tb, &read, &edit, &process, &view).await;
    assert_eq!(doors.len(), 7, "every scoped fiscal door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

// ── Slice 33d: tax-invoice success door + scheme content ────────────
//
// Slice 29e swept the fault doors, but the success arm of
// `issue_tax_invoice_scoped` (resolve primary location, claim, return
// the number) and a stamped `get_sale_statutory_number_scoped` read
// were never exercised through the bridge: only ghost/voided-shaped
// refusals were. A bridge that returned an empty or wrong-sale number
// would have passed every existing test.

#[tokio::test]
async fn s33d_issue_tax_invoice_scoped_issues_idempotently_and_reads_back() {
    use kasirmu_core::permissions;
    use kasirmu_core::session::SessionContext;

    let tb = crate::testing::TestBridge::new();
    // Seed the pin users/roles, then rebind them to a unique instance:
    // the location resolver caches per instance id for 30s, and the
    // shared `instance-pin` must not learn this test's binding (nor
    // this test learn another lane's).
    let _process = tb.token_granting(permissions::SALES_PROCESS).await;
    let _view = tb.token_granting(permissions::SALES_VIEW).await;
    for (token, slug) in [
        ("s33d-process", "sales:process"),
        ("s33d-view", "sales:view"),
    ] {
        tb.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                format!("user-pin-{slug}"),
                format!("role-pin-{slug}"),
                "terminal-s33d".into(),
                "store-pin".into(),
                "s33d-instance".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        for (label, sql) in [
            (
                "entity",
                "INSERT INTO legal_entities (id, tenant_id, name) VALUES ('s33d-ent', 'default', 'S33d Entity')",
            ),
            (
                "location",
                "INSERT INTO locations (id, name, is_primary, legal_entity_id) VALUES ('loc-s33d', 'S33d Store', 1, 's33d-ent')",
            ),
            (
                "inventory_location",
                "INSERT INTO inventory_locations (id, name, type) VALUES ('loc-s33d', 'S33d Store', 'store')",
            ),
            (
                "instance",
                "INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id) VALUES ('s33d-instance', 'store-pos', 'loc-s33d', 'S33d POS', 'loc-s33d')",
            ),
            (
                "sales",
                "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES ('s33d-sale-1', 1000, 'IDR', 1, 'completed', '2026-01-01T00:00:00.000Z'), ('s33d-sale-2', 2000, 'IDR', 1, 'completed', '2026-01-01T00:00:00.000Z'), ('s33d-sale-void', 3000, 'IDR', 1, 'voided', '2026-01-01T00:00:00.000Z')",
            ),
        ] {
            db.execute(sql, [])
                .unwrap_or_else(|e| panic!("seed {label}: {e}"));
        }
        run_upsert(&db, &upsert_args("s33d-ent", "invoice", 4, "never")).unwrap();
    }
    let ctx = tb.ctx();

    // A voided sale refuses and burns no ordinal.
    assert!(
        issue_tax_invoice_scoped(&ctx, "s33d-process", "s33d-sale-void")
            .await
            .is_err(),
        "voided sale must not receive a tax invoice number"
    );
    assert_eq!(
        get_sale_statutory_number_scoped(&ctx, "s33d-view", "s33d-sale-1")
            .await
            .unwrap(),
        None,
        "no number before issuance"
    );

    let first = issue_tax_invoice_scoped(&ctx, "s33d-process", "s33d-sale-1")
        .await
        .expect("issue first invoice");
    assert_eq!(first, "INV/0001", "first claim is ordinal 1, padded");
    assert_eq!(
        get_sale_statutory_number_scoped(&ctx, "s33d-view", "s33d-sale-1")
            .await
            .unwrap()
            .as_deref(),
        Some("INV/0001"),
        "the stamped number reads back on the same sale"
    );

    // Re-issue is idempotent: same number, counter untouched, so the
    // next sale continues at 0002 with no gap.
    let again = issue_tax_invoice_scoped(&ctx, "s33d-process", "s33d-sale-1")
        .await
        .expect("re-issue is idempotent");
    assert_eq!(again, "INV/0001");
    let second = issue_tax_invoice_scoped(&ctx, "s33d-process", "s33d-sale-2")
        .await
        .expect("issue second invoice");
    assert_eq!(second, "INV/0002", "no ordinal burned by void/re-issue");
    assert_eq!(
        get_sale_statutory_number_scoped(&ctx, "s33d-view", "s33d-sale-2")
            .await
            .unwrap()
            .as_deref(),
        Some("INV/0002")
    );
}

#[tokio::test]
async fn s33d_fiscal_schemes_list_includes_inactive_and_gates_readers() {
    use kasirmu_core::permissions;

    let tb = crate::testing::TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO legal_entities (id, tenant_id, name)
                 VALUES ('s33d-ent', 'default', 'S33d Entity');
             INSERT INTO fiscal_schemes
                 (id, tenant_id, legal_entity_id, scheme_code, name, parameters,
                  is_active, created_at, updated_at)
                 VALUES ('s33d-sch-off', 'default', 's33d-ent', 'b-retired', 'Retired',
                         '{}', 0, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                        ('s33d-sch-on', 'default', 's33d-ent', 'a-live', 'Live',
                         '{}', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let ctx = tb.ctx();

    // settings:edit alone is not a read grant on either list door.
    assert!(matches!(
        list_fiscal_schemes_scoped(&ctx, &edit).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_document_number_sequences_for_entity_scoped(&ctx, &edit, "s33d-ent").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    let schemes = list_fiscal_schemes_scoped(&ctx, &read)
        .await
        .expect("list schemes");
    let mine: Vec<(&str, bool)> = schemes
        .iter()
        .filter(|s| s.legal_entity_id == "s33d-ent")
        .map(|s| (s.scheme_code.as_str(), s.is_active))
        .collect();
    assert_eq!(
        mine,
        vec![("a-live", true), ("b-retired", false)],
        "inactive schemes are included, ordered by scheme code"
    );
}

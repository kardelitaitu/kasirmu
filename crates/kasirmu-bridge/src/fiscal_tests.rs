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

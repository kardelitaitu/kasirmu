//! Relocated legal-entity command tests (Wave-F test relocation: moved out
//! of `apps/desktop-client/src/commands/legal_entities_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `legal_entities.rs` with `#[cfg(test)] #[path]`,
//! so `use super::*` resolves `LegalEntityDto` and `CreateLegalEntityArgs`
//! (defined in this module) exactly as the desktop re-export did. Pure
//! serde wire-shape cases: no context, no harness, assertions unchanged.

use super::*;

#[test]
fn legal_entity_dto_uses_camel_case_wire_fields() {
    let dto = LegalEntityDto {
        id: "entity-1".into(),
        tenant_id: "default".into(),
        name: "Main Entity".into(),
        legal_name: "Main Entity LLC".into(),
        registration_number: "REG-1".into(),
        tax_id: "TAX-1".into(),
        status: "active".into(),
        created_at: "2026-09-06T00:00:00Z".into(),
        updated_at: "2026-09-06T00:00:00Z".into(),
    };
    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["tenantId"], "default");
    assert_eq!(json["legalName"], "Main Entity LLC");
    assert_eq!(json["registrationNumber"], "REG-1");
    assert!(json.get("tenant_id").is_none());
}

#[test]
fn create_args_deserialize_camel_case_fields() {
    let args: CreateLegalEntityArgs = serde_json::from_value(serde_json::json!({
        "id": "entity-2",
        "name": "Second Entity",
        "legalName": "Second Entity LLC",
        "registrationNumber": "REG-2",
        "taxId": "TAX-2",
        "status": "active"
    }))
    .unwrap();
    assert_eq!(args.legal_name, "Second Entity LLC");
    assert_eq!(args.registration_number, "REG-2");
    assert_eq!(args.tax_id, "TAX-2");
}

// ── Slice 7: scoped doors (0% before; refusal + CRUD) ─────────────

fn slice7_create_args(id: &str) -> CreateLegalEntityArgs {
    CreateLegalEntityArgs {
        id: id.into(),
        name: "Second".into(),
        legal_name: "Second LLC".into(),
        registration_number: "REG-2".into(),
        tax_id: "TAX-2".into(),
        status: "active".into(),
    }
}

#[tokio::test]
async fn slice7_legal_entity_crud_round_trip() {
    let bridge = crate::testing::TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();

    let before = list_legal_entities_scoped(&ctx, &read).await.unwrap();
    assert!(
        before.iter().all(|e| e.tenant_id == DEFAULT_TENANT_ID),
        "list is tenant-scoped"
    );
    assert!(
        get_legal_entity_scoped(&ctx, &read, "ghost")
            .await
            .unwrap()
            .is_none()
    );

    let made = create_legal_entity_scoped(&ctx, &edit, slice7_create_args("entity-2"))
        .await
        .unwrap();
    assert_eq!(made.id, "entity-2");
    assert_eq!(made.tenant_id, DEFAULT_TENANT_ID);
    assert_eq!(made.legal_name, "Second LLC");

    let got = get_legal_entity_scoped(&ctx, &read, "entity-2")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.registration_number, "REG-2");
    assert!(
        list_legal_entities_scoped(&ctx, &read)
            .await
            .unwrap()
            .iter()
            .any(|e| e.id == "entity-2")
    );

    let updated = update_legal_entity_scoped(
        &ctx,
        &edit,
        UpdateLegalEntityArgs {
            id: "entity-2".into(),
            name: "Renamed".into(),
            legal_name: "Renamed LLC".into(),
            registration_number: "REG-3".into(),
            tax_id: "TAX-3".into(),
            status: "inactive".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "Renamed");
    assert_eq!(updated.status, "inactive");
}

#[tokio::test]
async fn slice7_legal_entity_refusals() {
    let bridge = crate::testing::TestBridge::new();
    let read = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();

    // Read-only token refuses both write doors.
    assert!(matches!(
        create_legal_entity_scoped(&ctx, &read, slice7_create_args("entity-x")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_legal_entity_scoped(
            &ctx,
            &read,
            UpdateLegalEntityArgs {
                id: "entity-x".into(),
                name: "X".into(),
                legal_name: "X LLC".into(),
                registration_number: "R".into(),
                tax_id: "T".into(),
                status: "active".into(),
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Duplicate create and unknown update refuse.
    create_legal_entity_scoped(&ctx, &edit, slice7_create_args("entity-dup"))
        .await
        .unwrap();
    assert!(
        create_legal_entity_scoped(&ctx, &edit, slice7_create_args("entity-dup"))
            .await
            .is_err()
    );
    assert!(
        update_legal_entity_scoped(
            &ctx,
            &edit,
            UpdateLegalEntityArgs {
                id: "ghost".into(),
                name: "X".into(),
                legal_name: "X LLC".into(),
                registration_number: "R".into(),
                tax_id: "T".into(),
                status: "active".into(),
            },
        )
        .await
        .is_err()
    );
    // Invalid session refuses every door.
    assert!(matches!(
        list_legal_entities_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_legal_entity_scoped(&ctx, "bogus", "entity-dup").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_legal_entity_scoped(&ctx, "bogus", slice7_create_args("entity-y")).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn legal_entity_doors_refuse_blank_or_padded_id() {
    let bridge = crate::testing::TestBridge::new();
    let edit = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = bridge.ctx();
    for bad in ["", "   ", " entity-pad", "entity-pad "] {
        assert!(
            create_legal_entity_scoped(&ctx, &edit, slice7_create_args(bad))
                .await
                .is_err(),
            "create with id {bad:?} must be refused"
        );
        assert!(
            update_legal_entity_scoped(
                &ctx,
                &edit,
                UpdateLegalEntityArgs {
                    id: bad.into(),
                    name: "X".into(),
                    legal_name: "X LLC".into(),
                    registration_number: "R".into(),
                    tax_id: "T".into(),
                    status: "active".into(),
                },
            )
            .await
            .is_err(),
            "update with id {bad:?} must be refused"
        );
    }
}

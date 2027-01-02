use super::*;

/// The caller owns the connection, so this no longer `Box::leak`s a
/// database per test to manufacture a `'static` (O-T03).
fn store(db: &rusqlite::Connection) -> Store<'_> {
    Store::new(db)
}

#[test]
fn create_rejects_empty_tenant_or_name() {
    let store_db = crate::migrations::fresh_db();
    let store = store(&store_db);
    let entity = LegalEntity {
        id: "entity-invalid".into(),
        tenant_id: String::default(),
        name: "Entity".into(),
        legal_name: "Entity".into(),
        registration_number: String::default(),
        tax_id: String::default(),
        status: "active".into(),
        created_at: "2026-09-06T10:00:00Z".into(),
        updated_at: "2026-09-06T10:00:00Z".into(),
    };

    let error = store.create_legal_entity(&entity).unwrap_err();
    assert!(matches!(
        error,
        CoreError::Validation {
            field: "tenant_id",
            ..
        }
    ));
}

fn an_entity(id: &str) -> LegalEntity {
    LegalEntity {
        id: id.into(),
        tenant_id: "default".into(),
        name: "Entity".into(),
        legal_name: "Entity".into(),
        registration_number: String::default(),
        tax_id: String::default(),
        status: "active".into(),
        created_at: "2026-09-06T10:00:00Z".into(),
        updated_at: "2026-09-06T10:00:00Z".into(),
    }
}

#[test]
fn create_rejects_blank_or_padded_id_and_padded_tenant() {
    let store_db = crate::migrations::fresh_db();
    let store = store(&store_db);
    for bad in ["", "   ", " entity-1", "entity-1 "] {
        let error = store.create_legal_entity(&an_entity(bad)).unwrap_err();
        assert!(
            matches!(error, CoreError::Validation { field: "id", .. }),
            "id {bad:?} must be refused by name, got {error:?}"
        );
    }
    let mut padded_tenant = an_entity("entity-1");
    padded_tenant.tenant_id = " default ".into();
    let error = store.create_legal_entity(&padded_tenant).unwrap_err();
    assert!(matches!(
        error,
        CoreError::Validation {
            field: "tenant_id",
            ..
        }
    ));
    assert!(
        store.list_legal_entities("default").unwrap().is_empty(),
        "refused creates must write nothing"
    );
    // The unpadded id still creates.
    store.create_legal_entity(&an_entity("entity-1")).unwrap();
}

#[test]
fn update_rejects_blank_or_padded_id() {
    let store_db = crate::migrations::fresh_db();
    let store = store(&store_db);
    store.create_legal_entity(&an_entity("entity-1")).unwrap();
    let update = UpdateLegalEntity {
        name: "Renamed".into(),
        legal_name: "Renamed LLC".into(),
        registration_number: String::default(),
        tax_id: String::default(),
        status: "active".into(),
    };
    for bad in ["", "  ", " entity-1", "entity-1 "] {
        let error = store
            .update_legal_entity("default", bad, &update)
            .unwrap_err();
        assert!(
            matches!(error, CoreError::Validation { field: "id", .. }),
            "id {bad:?} must be refused by name, got {error:?}"
        );
    }
    assert_eq!(
        store
            .get_legal_entity("default", "entity-1")
            .unwrap()
            .unwrap()
            .name,
        "Entity",
        "refused updates must not rename the row"
    );
}

#[test]
fn create_rejects_interior_whitespace_or_control_id_and_tenant() {
    // Strict identity classification: an id/tenant is stored and matched
    // verbatim, so interior whitespace or a control character names a
    // lookalike no other door can name -- refused, never repaired.
    let store_db = crate::migrations::fresh_db();
    let store = store(&store_db);
    for bad in ["entity 1", "entity\t1", "entity\u{1}1", "entity\u{a0}1"] {
        let error = store.create_legal_entity(&an_entity(bad)).unwrap_err();
        assert!(
            matches!(error, CoreError::Validation { field: "id", .. }),
            "id {bad:?} must be refused by name, got {error:?}"
        );
    }
    for bad in ["def ault", "def\u{1}ault"] {
        let mut entity = an_entity("entity-1");
        entity.tenant_id = bad.into();
        let error = store.create_legal_entity(&entity).unwrap_err();
        assert!(
            matches!(
                error,
                CoreError::Validation {
                    field: "tenant_id",
                    ..
                }
            ),
            "tenant {bad:?} must be refused by name, got {error:?}"
        );
    }
    assert!(
        store.list_legal_entities("default").unwrap().is_empty(),
        "refused creates must write nothing"
    );
}

//! Sibling unit tests for `assignments.rs`.
//!
//! The exhaustive scope/persistence suite stays in kasirmu-core
//! (`db/assignments_tests.rs`, exercising these types through the re-export);
//! these pin the moved surface itself, in particular the validation error
//! field/message the kasirmu-core caller maps back to `CoreError::Validation`.

use super::*;

fn spec(scope_type: ScopeType, scope_id: Option<&str>) -> AssignmentSpec {
    AssignmentSpec {
        scope_type,
        scope_id: scope_id.map(str::to_string),
        ..AssignmentSpec::org_wide()
    }
}

#[test]
fn validate_resource_pair_accepts_organization_without_id() {
    assert!(
        spec(ScopeType::Organization, None)
            .validate_resource_pair()
            .is_ok()
    );
    assert!(
        spec(ScopeType::Location, Some("loc-1"))
            .validate_resource_pair()
            .is_ok()
    );
    assert!(
        spec(ScopeType::LegalEntity, Some("ent-1"))
            .validate_resource_pair()
            .is_ok()
    );
}

#[test]
fn validate_resource_pair_refuses_organization_with_id() {
    let err = spec(ScopeType::Organization, Some("loc-1"))
        .validate_resource_pair()
        .unwrap_err();
    assert_eq!(err.field, "scope_id");
    assert_eq!(err.message, "organization scope must not carry a scope_id");
}

#[test]
fn validate_resource_pair_refuses_narrow_scope_without_id() {
    for (scope_type, message) in [
        (
            ScopeType::Location,
            "location scope requires a non-empty scope_id",
        ),
        (
            ScopeType::LegalEntity,
            "legal_entity scope requires a non-empty scope_id",
        ),
    ] {
        for scope_id in [None, Some("")] {
            let err = spec(scope_type, scope_id)
                .validate_resource_pair()
                .unwrap_err();
            assert_eq!(err.field, "scope_id");
            assert_eq!(err.message, message);
        }
    }
}

#[test]
fn scope_parsers_fail_closed_on_unknown_values() {
    assert_eq!(ScopeMode::parse("global"), Some(ScopeMode::Global));
    assert_eq!(ScopeMode::parse("scoped"), Some(ScopeMode::Scoped));
    assert_eq!(ScopeMode::parse("all"), None);
    assert_eq!(
        ScopeType::parse("organization"),
        Some(ScopeType::Organization)
    );
    assert_eq!(
        ScopeType::parse("legal_entity"),
        Some(ScopeType::LegalEntity)
    );
    assert_eq!(ScopeType::parse("location"), Some(ScopeType::Location));
    assert_eq!(ScopeType::parse("workspace"), None);
}

#[test]
fn scoped_assignment_with_empty_lists_denies_every_context() {
    let assignment = Assignment {
        user_id: "u1".into(),
        role_id: "role-staff".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec![],
        workspaces_all: false,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    assert!(!assignment.matches_scope(None, None));
    assert!(!assignment.matches_scope(Some("store-a"), Some("retail-pos")));
    assert!(assignment.covers_resource(ScopeType::Location, "loc-1"));
    assert!(!assignment.is_org_wide());
}

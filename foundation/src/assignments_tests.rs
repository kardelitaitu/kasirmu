//! Tests for the assignment scope domain — sibling test file per AGENTS.md,
//! wired from `assignments.rs`.
//!
//! The contract under test is the fail-closed scope evaluation that used to
//! live in `kasirmu-core`'s `db/assignments.rs`: unparsable keywords grant
//! nothing, empty lists never mean "all", a `Global` row is all/all, and the
//! (scope_type, scope_id) pair validation refuses both directions of
//! mismatch — including the exact validation field/message the kasirmu-core
//! caller maps back to `CoreError::Validation`. The DB-backed behaviour
//! stays covered by core's `assignments_tests.rs`, exercising these types
//! through the re-export.

use super::*;

fn scoped(
    branches_all: bool,
    branches: &[&str],
    workspaces_all: bool,
    workspaces: &[&str],
) -> Assignment {
    Assignment {
        user_id: "user-1".into(),
        role_id: "role-1".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all,
        branches: branches.iter().map(|s| (*s).to_owned()).collect(),
        workspaces_all,
        workspaces: workspaces.iter().map(|s| (*s).to_owned()).collect(),
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    }
}

fn spec(scope_mode: ScopeMode, branches_all: bool, branches: &[&str]) -> AssignmentSpec {
    AssignmentSpec {
        scope_mode,
        branches_all,
        branches: branches.iter().map(|s| (*s).to_owned()).collect(),
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    }
}

#[test]
fn scope_keywords_round_trip_and_unknown_values_fail_closed() {
    for mode in [ScopeMode::Global, ScopeMode::Scoped] {
        assert_eq!(ScopeMode::parse(mode.as_str()), Some(mode));
    }
    assert_eq!(ScopeMode::parse("GLOBAL"), None);
    assert_eq!(ScopeMode::parse(""), None);
    for kind in [
        ScopeType::Organization,
        ScopeType::LegalEntity,
        ScopeType::Location,
    ] {
        assert_eq!(ScopeType::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(ScopeType::parse("workspace"), None);
    assert_eq!(ScopeType::parse(""), None);
}

#[test]
fn org_wide_spec_is_global_all_all_and_validates() {
    let spec = AssignmentSpec::org_wide();
    assert_eq!(spec.scope_mode, ScopeMode::Global);
    assert!(spec.branches_all && spec.workspaces_all);
    assert!(spec.branches.is_empty() && spec.workspaces.is_empty());
    assert_eq!(spec.scope_type, ScopeType::Organization);
    assert_eq!(spec.scope_id, None);
    assert!(spec.validate_resource_pair().is_ok());
}

#[test]
fn validate_resource_pair_refuses_both_mismatch_directions() {
    let mut org_with_id = AssignmentSpec::org_wide();
    org_with_id.scope_id = Some("entity-1".into());
    let err = org_with_id.validate_resource_pair().unwrap_err();
    assert_eq!(err.field, "scope_id");
    assert!(err.message.contains("must not carry"), "{}", err.message);

    for missing in [None, Some(String::default())] {
        let mut narrow = AssignmentSpec::org_wide();
        narrow.scope_type = ScopeType::Location;
        narrow.scope_id = missing;
        let err = narrow.validate_resource_pair().unwrap_err();
        assert_eq!(err.field, "scope_id");
        assert!(err.message.contains("location"), "{}", err.message);
    }

    let mut narrow_ok = AssignmentSpec::org_wide();
    narrow_ok.scope_type = ScopeType::LegalEntity;
    narrow_ok.scope_id = Some("entity-1".into());
    assert!(narrow_ok.validate_resource_pair().is_ok());
}

#[test]
fn matches_scope_global_ignores_dimensions_scoped_fails_closed() {
    let mut global = scoped(false, &[], false, &[]);
    global.scope_mode = ScopeMode::Global;
    assert!(global.matches_scope(None, None));
    assert!(global.matches_scope(Some("any"), Some("any")));

    let listed = scoped(false, &["branch-1"], false, &["ws-1"]);
    assert!(listed.matches_scope(Some("branch-1"), Some("ws-1")));
    assert!(!listed.matches_scope(Some("branch-2"), Some("ws-1")));
    assert!(!listed.matches_scope(None, Some("ws-1")));
    assert!(!listed.matches_scope(Some("branch-1"), None));

    // Empty lists never mean "all".
    let empty = scoped(false, &[], false, &[]);
    assert!(!empty.matches_scope(Some("branch-1"), Some("ws-1")));

    let all = scoped(true, &[], true, &[]);
    assert!(all.matches_scope(None, None));
}

#[test]
fn covers_resource_is_downward_only_and_fails_closed() {
    let org = scoped(true, &[], true, &[]);
    assert!(org.covers_resource(ScopeType::Location, "loc-1"));
    assert!(org.covers_resource(ScopeType::Organization, "anything"));

    let mut entity = scoped(true, &[], true, &[]);
    entity.scope_type = Some(ScopeType::LegalEntity);
    entity.scope_id = Some("entity-1".into());
    assert!(entity.covers_resource(ScopeType::LegalEntity, "entity-1"));
    assert!(!entity.covers_resource(ScopeType::LegalEntity, "entity-2"));
    assert!(!entity.covers_resource(ScopeType::Location, "entity-1"));

    let mut corrupt = scoped(true, &[], true, &[]);
    corrupt.scope_type = None;
    assert!(!corrupt.covers_resource(ScopeType::Organization, "anything"));
}

#[test]
fn subset_rules_global_collapses_to_all_all() {
    let mut global = scoped(false, &[], false, &[]);
    global.scope_mode = ScopeMode::Global;
    assert_eq!(global.dimension_flags(), (true, true));
    assert!(global.is_org_wide());

    let listed = scoped(false, &["branch-1", "branch-2"], true, &[]);
    assert_eq!(listed.dimension_flags(), (false, true));
    assert!(!listed.is_org_wide());

    // A list caller covers only subsets of its list; `all` needs `all`.
    let narrower = scoped(false, &["branch-1"], true, &[]);
    assert!(listed.covers_dimensions(&narrower));
    assert!(!narrower.covers_dimensions(&listed));
    assert!(!listed.covers_dimensions(&global));
    assert!(global.covers_dimensions(&listed));

    // The grant side reads a requested Global as all/all too.
    assert!(global.grants(&spec(ScopeMode::Global, false, &[])));
    assert!(!listed.grants(&spec(ScopeMode::Global, false, &[])));
    assert!(listed.grants(&spec(ScopeMode::Scoped, false, &["branch-2"])));
    assert!(!listed.grants(&spec(ScopeMode::Scoped, false, &["branch-3"])));
    assert!(!listed.grants(&spec(ScopeMode::Scoped, true, &[])));
}

fn resource_spec(scope_type: ScopeType, scope_id: Option<&str>) -> AssignmentSpec {
    AssignmentSpec {
        scope_type,
        scope_id: scope_id.map(str::to_string),
        ..AssignmentSpec::org_wide()
    }
}

#[test]
fn validate_resource_pair_accepts_organization_without_id() {
    assert!(
        resource_spec(ScopeType::Organization, None)
            .validate_resource_pair()
            .is_ok()
    );
    assert!(
        resource_spec(ScopeType::Location, Some("loc-1"))
            .validate_resource_pair()
            .is_ok()
    );
    assert!(
        resource_spec(ScopeType::LegalEntity, Some("ent-1"))
            .validate_resource_pair()
            .is_ok()
    );
}

#[test]
fn validate_resource_pair_refuses_organization_with_id() {
    let err = resource_spec(ScopeType::Organization, Some("loc-1"))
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
            let err = resource_spec(scope_type, scope_id)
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

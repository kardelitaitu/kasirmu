//! Unit tests for `staff_dto`.
//!
//! The staff wire types carry no command logic, but three behaviours are
//! load-bearing and were previously exercised only cross-crate: the
//! `ProfileArgs -> UserProfile` stable-slot defaults, the
//! `ProfileView`/`RoleHolder` response conversions, and the serde
//! defaults that decide what an omitted IPC field means (an omitted
//! assignment dimension is a deny, never an implicit "all").

use super::*;

fn profile_view() -> ProfileView {
    ProfileView {
        username: "sari".into(),
        display_name: "Sari".into(),
        date_of_birth: Some("1990-01-02".into()),
        phone: Some("+6281200000000".into()),
        national_id_type: Some("nik".into()),
        national_id: None,
        national_id_masked: "************0001".into(),
        email: Some("sari@example.id".into()),
        monthly_take_home_minor: None,
        emergency_contact_name: Some("Budi".into()),
        emergency_contact_phone: Some("+6281300000000".into()),
        job_title: "cashier".into(),
        notes: "morning shift".into(),
        address: Some("Jl. Merdeka 1".into()),
        language: Some("id".into()),
        avatar: None,
        tax_id: None,
        national_id_expires_at: Some("2030-01-02".into()),
        emergency_contact_relationship: Some("spouse".into()),
        hire_date: Some("2024-03-04".into()),
        is_complete: true,
        identity_withheld: true,
    }
}

// ── ProfileArgs::into_profile ───────────────────────────────────────

#[test]
fn into_profile_defaults_only_the_stable_string_slots() {
    let profile = ProfileArgs::default().into_profile();
    // job_title/notes are non-optional columns: absent means empty.
    assert_eq!(profile.job_title, "");
    assert_eq!(profile.notes, "");
    // Every optional slot stays absent — into_profile must not invent
    // profile data the caller never sent.
    assert_eq!(profile.date_of_birth, None);
    assert_eq!(profile.phone, None);
    assert_eq!(profile.national_id, None);
    assert_eq!(profile.email, None);
    assert_eq!(profile.monthly_take_home_minor, None);
    assert_eq!(profile.emergency_contact_name, None);
    assert_eq!(profile.address, None);
    assert_eq!(profile.tax_id, None);
    assert_eq!(profile.hire_date, None);
}

#[test]
fn into_profile_carries_every_supplied_field_verbatim() {
    let args = ProfileArgs {
        date_of_birth: Some("1990-01-02".into()),
        phone: Some("+6281200000000".into()),
        national_id_type: Some("nik".into()),
        national_id: Some("3201000000000001".into()),
        email: Some("sari@example.id".into()),
        monthly_take_home_minor: Some(5_000_000),
        emergency_contact_name: Some("Budi".into()),
        emergency_contact_phone: Some("+6281300000000".into()),
        job_title: Some("cashier".into()),
        notes: Some("morning shift".into()),
        address: Some("Jl. Merdeka 1".into()),
        language: Some("id".into()),
        avatar: Some("hash-1".into()),
        tax_id: Some("09.000.000.0-000.000".into()),
        national_id_expires_at: Some("2030-01-02".into()),
        emergency_contact_relationship: Some("spouse".into()),
        hire_date: Some("2024-03-04".into()),
    };
    let profile = args.into_profile();
    assert_eq!(profile.date_of_birth.as_deref(), Some("1990-01-02"));
    assert_eq!(profile.national_id.as_deref(), Some("3201000000000001"));
    assert_eq!(profile.monthly_take_home_minor, Some(5_000_000));
    assert_eq!(profile.job_title, "cashier");
    assert_eq!(profile.notes, "morning shift");
    assert_eq!(profile.avatar.as_deref(), Some("hash-1"));
    assert_eq!(profile.tax_id.as_deref(), Some("09.000.000.0-000.000"));
    assert_eq!(profile.hire_date.as_deref(), Some("2024-03-04"));
}

#[test]
fn profile_args_absent_fields_deserialize_as_none() {
    let args: ProfileArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.email, None);
    assert_eq!(args.monthly_take_home_minor, None);
    let args: ProfileArgs =
        serde_json::from_str(r#"{"email":"a@b.id","monthly_take_home_minor":7}"#).unwrap();
    assert_eq!(args.email.as_deref(), Some("a@b.id"));
    assert_eq!(args.monthly_take_home_minor, Some(7));
    assert_eq!(args.phone, None);
}

// ── ProfileView -> ProfileViewDto ───────────────────────────────────

#[test]
fn profile_view_dto_carries_fields_and_withholding_verbatim() {
    let dto = ProfileViewDto::from(profile_view());
    assert_eq!(dto.username, "sari");
    assert_eq!(dto.national_id, None);
    assert_eq!(dto.national_id_masked, "************0001");
    assert_eq!(dto.monthly_take_home_minor, None);
    assert_eq!(dto.job_title, "cashier");
    assert!(dto.is_complete);
    // Withheld identity must survive conversion: the edit form relies
    // on it to avoid demanding a value the caller may not see.
    assert!(dto.identity_withheld);
}

#[test]
fn profile_view_dto_conversion_invents_no_user_id() {
    // ProfileView carries no user id, so the conversion leaves it
    // empty for the caller to fill. Pinning this guards against a
    // future edit silently stamping some other identifier here.
    let dto = ProfileViewDto::from(profile_view());
    assert_eq!(dto.user_id, "");
}

// ── RoleHolder -> RoleHolderDto ─────────────────────────────────────

#[test]
fn role_holder_dto_keeps_no_assignment_distinct_from_scoped_to_nothing() {
    let legacy = RoleHolder {
        user_id: "u1".into(),
        username: "sari".into(),
        display_name: "Sari".into(),
        is_active: true,
        has_assignment: false,
        scope_mode: None,
        scope_type: None,
        scope_id: None,
        branch_scope: None,
        workspace_scope: None,
        branch_count: None,
        workspace_count: None,
    };
    let dto = RoleHolderDto::from(legacy);
    assert!(!dto.has_assignment);
    assert_eq!(dto.scope_mode, None);
    assert_eq!(dto.branch_count, None);

    let scoped = RoleHolder {
        user_id: "u2".into(),
        username: "budi".into(),
        display_name: "Budi".into(),
        is_active: false,
        has_assignment: true,
        scope_mode: Some("scoped".into()),
        scope_type: Some("location".into()),
        scope_id: Some("loc-1".into()),
        branch_scope: Some("all".into()),
        workspace_scope: Some("list".into()),
        branch_count: Some(0),
        workspace_count: Some(2),
    };
    let dto = RoleHolderDto::from(scoped);
    assert!(dto.has_assignment);
    assert!(!dto.is_active);
    // branch_scope "all" with count 0 means unrestricted, not nothing;
    // both halves must cross the wire together.
    assert_eq!(dto.branch_scope.as_deref(), Some("all"));
    assert_eq!(dto.branch_count, Some(0));
    assert_eq!(dto.workspace_count, Some(2));
    assert_eq!(dto.scope_id.as_deref(), Some("loc-1"));
}

// ── AssignmentArgs wire defaults ────────────────────────────────────

#[test]
fn assignment_args_empty_object_is_a_deny_not_an_implicit_all() {
    let args: AssignmentArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.scope_mode, "");
    assert!(!args.branches_all);
    assert_eq!(args.branch_ids, [] as [std::string::String; 0]);
    assert!(!args.workspaces_all);
    assert_eq!(args.workspace_keys, [] as [std::string::String; 0]);
    // Missing scope_type is the documented org-wide default.
    assert_eq!(args.scope_type, None);
    assert_eq!(args.scope_id, None);
}

#[test]
fn assignment_args_explicit_scope_round_trips_through_fields() {
    let args: AssignmentArgs = serde_json::from_str(
        r#"{"scope_mode":"scoped","branches_all":false,"branch_ids":["b1"],
            "workspaces_all":true,"workspace_keys":[],
            "scope_type":"legal_entity","scope_id":"le-1"}"#,
    )
    .unwrap();
    assert_eq!(args.scope_mode, "scoped");
    assert_eq!(args.branch_ids, ["b1"]);
    assert!(args.workspaces_all);
    assert_eq!(args.scope_type.as_deref(), Some("legal_entity"));
    assert_eq!(args.scope_id.as_deref(), Some("le-1"));
}

// ── Role / staff args defaults ──────────────────────────────────────

#[test]
fn create_role_args_default_to_no_description_and_no_grants() {
    let args: CreateRoleArgs = serde_json::from_str(r#"{"name":"cashier"}"#).unwrap();
    assert_eq!(args.description, "");
    // An omitted grant set must never widen into a default grant.
    assert_eq!(args.permissions, [] as [std::string::String; 0]);
}

#[test]
fn update_role_args_omitted_grants_mean_empty_replacement_set() {
    let args: UpdateRoleArgs = serde_json::from_str(r#"{"id":"r1","name":"cashier"}"#).unwrap();
    assert_eq!(args.description, "");
    assert_eq!(args.permissions, [] as [std::string::String; 0]);
}

#[test]
fn update_staff_scoped_args_omitted_optionals_stay_none() {
    let args: UpdateStaffScopedArgs = serde_json::from_str(
        r#"{"id":"u1","username":"sari","display_name":"Sari",
            "role_id":"r1","is_active":true}"#,
    )
    .unwrap();
    // None pin = leave the current PIN unchanged; None profile /
    // assignment = do not rewrite them in the update transaction.
    assert_eq!(args.pin, None);
    assert!(args.profile.is_none());
    assert!(args.assignment.is_none());
}

#[test]
fn create_staff_scoped_args_omitted_assignment_stays_none() {
    let args: CreateStaffScopedArgs = serde_json::from_str(
        r#"{"username":"sari","pin":"1234","display_name":"Sari",
            "role_id":"r1","profile":{}}"#,
    )
    .unwrap();
    assert!(args.assignment.is_none());
    assert_eq!(args.profile.email, None);
}

#[test]
fn staff_args_refuse_missing_required_fields() {
    // Required identity fields have no serde default: a payload
    // without them is refused, never partially applied.
    assert!(serde_json::from_str::<CreateStaffArgs>(r#"{"username":"sari"}"#).is_err());
    assert!(serde_json::from_str::<BootstrapOwnerArgs>(r#"{"username":"owner"}"#).is_err());
    assert!(serde_json::from_str::<CreateRoleArgs>("{}").is_err());
}

// ── StaffMemberDto serialization shape ──────────────────────────────

#[test]
fn staff_member_dto_skips_unset_code_and_created_at_but_nulls_the_rest() {
    let dto = StaffMemberDto {
        id: "u1".into(),
        staff_code: None,
        username: "sari".into(),
        display_name: "Sari".into(),
        avatar: None,
        phone: None,
        deleted_at: None,
        role_id: "r1".into(),
        role_name: "cashier".into(),
        is_active: true,
        national_id_masked: "************0001".into(),
        is_profile_complete: false,
        assignment: AssignmentDto {
            scope_mode: "global".into(),
            branches_all: true,
            branch_ids: vec![],
            workspaces_all: true,
            workspace_keys: vec![],
            scope_type: "organization".into(),
            scope_id: None,
        },
        created_at: None,
    };
    let value = serde_json::to_value(&dto).unwrap();
    // skip_serializing_if fields are absent entirely...
    assert!(value.get("staff_code").is_none());
    assert!(value.get("created_at").is_none());
    // ...while plain Option fields serialize as explicit null, which
    // is how the front-end tells "live roster" (deleted_at null) and
    // "no avatar/phone on file" apart from a missing key.
    assert!(value["avatar"].is_null());
    assert!(value["phone"].is_null());
    assert!(value["deleted_at"].is_null());
    assert_eq!(value["assignment"]["scope_mode"], "global");
    assert_eq!(value["assignment"]["branches_all"], true);
}

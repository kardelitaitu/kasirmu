use super::{Capability, CapabilityRegistry, ModuleCapabilities};
use crate::error::KernelError;

fn cap(s: &str) -> Capability {
    Capability::parse(s).expect("valid capability")
}

#[test]
fn parse_accepts_namespace_and_action() {
    let c = cap("read:inventory");
    assert_eq!(c.as_str(), "read:inventory");
    assert_eq!(c.namespace(), "read");
}

#[test]
fn parse_keeps_everything_after_the_first_colon_as_action() {
    let c = cap("subscribe:sale_completed");
    assert_eq!(c.namespace(), "subscribe");
    assert_eq!(c.as_str(), "subscribe:sale_completed");
}

#[test]
fn parse_rejects_a_missing_colon() {
    match Capability::parse("inventory") {
        Err(KernelError::InvalidCapability { message, .. }) => {
            assert!(message.contains("expected <namespace>:<action>"));
        }
        other => panic!("expected InvalidCapability, got {other:?}"),
    }
}

#[test]
fn parse_rejects_an_empty_namespace_or_action() {
    assert!(matches!(
        Capability::parse(":read"),
        Err(KernelError::InvalidCapability { .. })
    ));
    assert!(matches!(
        Capability::parse("read:"),
        Err(KernelError::InvalidCapability { .. })
    ));
}

#[test]
fn module_capabilities_default_is_none() {
    let none = ModuleCapabilities::none();
    assert!(none.required().is_empty());
    assert!(none.granted().is_empty());
    assert!(none.is_satisfied());
}

#[test]
fn a_requirement_without_a_grant_is_missing() {
    let m = ModuleCapabilities::none().require(cap("read:inventory"));
    assert_eq!(m.missing().len(), 1);
    assert!(!m.is_satisfied());
}

#[test]
fn a_granted_requirement_is_satisfied() {
    let m = ModuleCapabilities::none()
        .require(cap("read:inventory"))
        .grant(cap("read:inventory"));
    assert_eq!(m.missing(), [] as [&crate::capability::Capability; 0]);
    assert!(m.is_satisfied());
}

#[test]
fn an_extra_grant_beyond_the_requirement_is_harmless() {
    let m = ModuleCapabilities::none().grant(cap("write:sales"));
    assert!(m.is_satisfied());
}

#[test]
fn registry_reports_a_grant() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:sales"))
            .grant(cap("read:sales")),
    );
    assert!(reg.is_granted("inventory", &cap("read:sales")));
    assert!(!reg.is_granted("inventory", &cap("write:sales")));
    assert!(!reg.is_granted("missing", &cap("read:sales")));
}

#[test]
fn registry_get_returns_the_declaration() {
    let mut reg = CapabilityRegistry::new();
    reg.register("crm", ModuleCapabilities::none().require(cap("read:sales")));
    let got = reg.get("crm").expect("registered");
    assert_eq!(got.required().len(), 1);
    assert!(reg.get("nope").is_none());
}

#[test]
fn verify_all_passes_when_every_requirement_is_granted() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:sales"))
            .grant(cap("read:sales")),
    );
    assert!(reg.verify_all().is_ok());
    assert_eq!(reg.unsatisfied(), []);
}

#[test]
fn verify_all_fails_naming_the_missing_capability() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "inventory",
        ModuleCapabilities::none().require(cap("read:sales")),
    );
    let err = reg.verify_all().expect_err("must fail");
    match err {
        KernelError::MissingCapability { module, missing } => {
            assert_eq!(module, "inventory");
            assert_eq!(missing, "read:sales");
        }
        other => panic!("expected MissingCapability, got {other:?}"),
    }
}

#[test]
fn verify_all_is_deterministic_and_names_object_action_in_order() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "zeta",
        ModuleCapabilities::none().require(cap("read:sales")),
    );
    reg.register(
        "alpha",
        ModuleCapabilities::none().require(cap("read:inventory")),
    );
    let err = reg.verify_all().expect_err("must fail");
    match err {
        KernelError::MissingCapability { module, .. } => assert_eq!(module, "alpha"),
        other => panic!("expected MissingCapability, got {other:?}"),
    }
}

#[test]
fn verify_all_lists_multiple_missing_in_sorted_order() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("write:sales"))
            .require(cap("read:sales")),
    );
    let err = reg.verify_all().expect_err("must fail");
    match err {
        KernelError::MissingCapability { missing, .. } => {
            assert_eq!(missing, "read:sales, write:sales");
        }
        other => panic!("expected MissingCapability, got {other:?}"),
    }
}

#[test]
fn unsatisfied_lists_only_ungranted_modules() {
    let mut reg = CapabilityRegistry::new();
    reg.register("a", ModuleCapabilities::none().require(cap("read:x")));
    reg.register(
        "b",
        ModuleCapabilities::none()
            .require(cap("read:y"))
            .grant(cap("read:y")),
    );
    let bad = reg.unsatisfied();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].0, "a");
}

#[test]
fn display_of_capability_is_its_raw_string() {
    assert_eq!(
        cap("use:reporting_facade").to_string(),
        "use:reporting_facade"
    );
}

/// Re-declaring a module replaces its previous declaration wholesale:
/// `declare_capabilities` documents replacement, so a stale requirement
/// or grant from the first declaration must not survive the second.
/// (Mutation survivor: registry keeping the first entry.)
#[test]
fn reregistering_a_module_replaces_its_declaration() {
    let mut reg = CapabilityRegistry::new();
    reg.register(
        "sales",
        ModuleCapabilities::none().require(cap("read:inventory")),
    );
    assert!(reg.verify_all().is_err(), "ungranted requirement fails");

    reg.register(
        "sales",
        ModuleCapabilities::none()
            .require(cap("write:sales"))
            .grant(cap("write:sales")),
    );
    assert!(
        reg.verify_all().is_ok(),
        "the replacement declaration is satisfied"
    );
    assert!(reg.is_granted("sales", &cap("write:sales")));
    assert!(
        !reg.is_granted("sales", &cap("read:inventory")),
        "a grant from the replaced declaration must not linger"
    );
    let declared = reg.get("sales").expect("module still registered");
    assert_eq!(declared.required().len(), 1);
    assert!(declared.required().contains(&cap("write:sales")));
}

/// `is_granted` answers from the grant set, not the requirement set: a
/// required-but-ungranted capability is not granted, and a granted
/// capability the module never required still is.
/// (Mutation survivor: `granted.contains` swapped to `required.contains` —
/// every earlier fixture required exactly what it was granted.)
#[test]
fn is_granted_distinguishes_grant_from_requirement() {
    let mut registry = CapabilityRegistry::new();
    registry.register(
        "sales",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("write:sales")),
    );
    assert!(!registry.is_granted("sales", &cap("read:inventory")));
    assert!(registry.is_granted("sales", &cap("write:sales")));
    assert!(!registry.is_granted("unregistered", &cap("write:sales")));
}

/// The split is on the FIRST colon: an empty namespace stays empty however
/// many colons follow, and a trailing colon belongs to the action.
/// (Mutation survivor: `split_once` weakened to `rsplit_once`, which
/// accepted `:read:sales` and refused `read:sales:`.)
#[test]
fn parse_splits_on_the_first_colon_only() {
    assert!(matches!(
        Capability::parse(":read:sales"),
        Err(KernelError::InvalidCapability { .. })
    ));
    let trailing = cap("read:sales:");
    assert_eq!(trailing.namespace(), "read");
    assert_eq!(trailing.as_str(), "read:sales:");
}

/// `missing` is exactly required-minus-granted, in sorted order — not
/// granted-minus-required, and not merely a count. (Mutation survivor:
/// the set difference reversed, which the length-only pins could not
/// distinguish when both sides had one element.)
#[test]
fn missing_is_exactly_required_minus_granted_in_sorted_order() {
    let m = ModuleCapabilities::none()
        .require(cap("write:sales"))
        .require(cap("read:sales"))
        .require(cap("read:inventory"))
        .grant(cap("read:sales"))
        .grant(cap("use:reporting_facade"));
    let missing: Vec<&str> = m.missing().iter().map(|c| c.as_str()).collect();
    assert_eq!(missing, vec!["read:inventory", "write:sales"]);
    assert!(!m.is_satisfied());
}

/// `unsatisfied` names every ungranted module in module-id order with
/// that module's own missing set, so boot diagnostics are stable and
/// complete rather than first-failure only.
#[test]
fn unsatisfied_lists_every_ungranted_module_in_id_order() {
    let mut reg = CapabilityRegistry::new();
    reg.register("zeta", ModuleCapabilities::none().require(cap("read:x")));
    reg.register(
        "alpha",
        ModuleCapabilities::none()
            .require(cap("write:y"))
            .require(cap("read:y")),
    );
    reg.register(
        "mid",
        ModuleCapabilities::none()
            .require(cap("read:z"))
            .grant(cap("read:z")),
    );
    let bad: Vec<(&str, Vec<&str>)> = reg
        .unsatisfied()
        .iter()
        .map(|(id, missing)| (*id, missing.iter().map(|c| c.as_str()).collect()))
        .collect();
    assert_eq!(
        bad,
        vec![
            ("alpha", vec!["read:y", "write:y"]),
            ("zeta", vec!["read:x"]),
        ]
    );
}

/// Declaring or granting the same capability twice is one declaration:
/// duplicates collapse instead of double-counting in the boot check.
#[test]
fn duplicate_require_and_grant_collapse_to_one() {
    let m = ModuleCapabilities::none()
        .require(cap("read:sales"))
        .require(cap("read:sales"))
        .grant(cap("read:sales"))
        .grant(cap("read:sales"));
    assert_eq!(m.required().len(), 1);
    assert_eq!(m.granted().len(), 1);
    assert!(m.missing().is_empty());
    assert!(m.is_satisfied());
}

/// An empty registry verifies clean: no modules, nothing missing.
#[test]
fn verify_all_passes_on_an_empty_registry() {
    let reg = CapabilityRegistry::new();
    assert!(reg.verify_all().is_ok());
    assert!(reg.unsatisfied().is_empty());
    assert!(reg.get("anything").is_none());
}

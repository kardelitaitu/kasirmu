//! Unit tests for `lib`.
//!
//! Moved out of `lib.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `lib.rs` with:
//!   `#[cfg(test)] #[path = "lib_tests.rs"] mod tests;`

use super::*;

use platform_kernel::{Kernel, KernelError, ModuleManifest};

/// Minimal stand-in for a module `reporting` depends on.
///
/// `ReportingModule::dependencies()` declares `inventory` and `sales`,
/// so any test that drives `load_all`/`start_all` must register both ids
/// or dependency resolution fails with `MissingDependency`.
#[derive(Debug)]
struct StubModule(&'static str);

impl Module for StubModule {
    fn id(&self) -> &'static str {
        self.0
    }
}

fn kernel_with_deps() -> Kernel {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("inventory")))
        .expect("register inventory stub");
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");
    kernel
}

#[test]
fn reporting_module_id() {
    let module = ReportingModule::new();
    assert_eq!(module.id(), "reporting");
}

#[test]
// The point of this test is the `Default` construction path itself, so
// constructing the unit struct directly would delete what it pins.
#[allow(clippy::default_constructed_unit_structs)]
fn reporting_module_default_matches_new() {
    // `Default` is the only construction path startup-style generic code
    // can use without naming `new`; it must yield the same shell, not a
    // differently-identified module the kernel would register under
    // another id or resolve against other dependencies.
    let mut module = <ReportingModule as Default>::default();
    assert_eq!(module.id(), ReportingModule::new().id());
    assert_eq!(module.dependencies(), ReportingModule::new().dependencies());
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn reporting_module_has_no_domain_surface() {
    // The retired-surface decision (Phase 3 P3.1) is anchored in this
    // constant so it is testable rather than prose-only: flipping it back
    // must be a deliberate act that also restores a domain surface, not a
    // silent edit. Aggregates live in `kasirmu_core::db::reports`.
    const { assert!(!HAS_DOMAIN_SURFACE) }
}

#[test]
fn reporting_module_declares_its_dependencies() {
    assert_eq!(
        ReportingModule::new().dependencies(),
        &["inventory", "sales"][..]
    );
}

#[test]
fn reporting_module_manifest_matches_declaration() {
    let parsed: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, ReportingModule::new().dependencies().to_vec());
    // The manifest id is what tooling and the capability registry key on;
    // it must name the same module the kernel registers.
    assert_eq!(
        parsed["id"].as_str().expect("id must be a string"),
        ReportingModule::new().id()
    );
}

#[test]
fn reporting_module_manifest_does_not_claim_sale_completed_wiring() {
    // MSL-11 removed the `sale.completed` projection handler and Phase 3
    // P3.1 retired the domain surface: this shell subscribes to nothing.
    // The manifest is the metadata tooling and operators read, so its
    // description must not keep promising wiring that no longer exists.
    let parsed: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    let description = parsed["description"]
        .as_str()
        .expect("description must be a string");
    assert!(
        !description.contains("sale.completed"),
        "manifest description claims removed sale.completed wiring: {description}"
    );
}

#[test]
fn reporting_module_load_fails_without_dependencies() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    assert!(kernel.load_all().is_err());
}

#[test]
fn reporting_module_load_refuses_each_missing_dependency_by_name() {
    // Both declared dependencies are individually load-bearing: with only
    // one registered, load must refuse and name the other, so a boot
    // failure points at the missing vertical instead of a generic error.
    for (present, missing) in [("inventory", "sales"), ("sales", "inventory")] {
        let mut kernel = Kernel::new();
        kernel.register(Box::new(StubModule(present))).unwrap();
        kernel.register(Box::new(ReportingModule::new())).unwrap();
        let err = kernel.load_all().expect_err("partial deps must refuse");
        assert!(
            matches!(
                err,
                KernelError::MissingDependency { module, dep }
                    if module == "reporting" && dep == missing
            ),
            "expected MissingDependency naming {missing}, got {err:?}"
        );
        assert!(!kernel.is_loaded());
    }
}

#[test]
fn reporting_module_claims_no_namespace_grants() {
    // The shell owns no stores and reads no foreign namespace; aggregates
    // are computed through the core facade. Claiming a grant here would
    // widen the namespace boundary for a module with no domain surface.
    assert!(ReportingModule::new().namespace_grants().is_empty());
}

#[test]
fn reporting_module_lifecycle() {
    let mut kernel = kernel_with_deps();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    assert!(kernel.is_registered("reporting"));
    assert_eq!(kernel.module_count(), 3);

    kernel.load_all().unwrap();
    assert!(kernel.is_loaded());

    kernel.start_all().unwrap();
    assert!(kernel.is_started());

    kernel.stop_all().unwrap();
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn reporting_module_duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    let err = kernel
        .register(Box::new(ReportingModule::new()))
        .expect_err("duplicate registration must refuse");
    assert!(
        matches!(err, KernelError::DuplicateModule(id) if id == "reporting"),
        "expected DuplicateModule naming reporting, got {err:?}"
    );
}

#[test]
fn reporting_module_on_load_succeeds() {
    let mut module = ReportingModule::new();
    assert!(module.on_load().is_ok());
}

#[test]
fn reporting_module_on_start_succeeds() {
    let mut module = ReportingModule::new();
    assert!(module.on_start().is_ok());
}

#[test]
fn reporting_module_on_stop_succeeds() {
    let mut module = ReportingModule::new();
    assert!(module.on_stop().is_ok());
}

#[test]
fn reporting_module_full_lifecycle_with_kernel() {
    let mut kernel = kernel_with_deps();
    kernel.register(Box::new(ReportingModule::new())).unwrap();

    // load → start → stop
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();

    // Module is still registered after stop
    assert!(kernel.is_registered("reporting"));
}

#[test]
fn multiple_modules_can_coexist() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    kernel.register(Box::new(OtherModule)).unwrap();

    // Verify both are registered
    assert!(kernel.is_registered("reporting"));
    assert!(kernel.is_registered("other"));
    assert_eq!(kernel.module_count(), 2);
}

/// Minimal module for coexistence test.
#[derive(Debug)]
struct OtherModule;

impl Module for OtherModule {
    fn id(&self) -> &'static str {
        "other"
    }

    fn on_load(&mut self) -> ModuleResult {
        Ok(())
    }
    fn on_start(&mut self) -> ModuleResult {
        Ok(())
    }
    fn on_stop(&mut self) -> ModuleResult {
        Ok(())
    }
}

#[test]
fn reporting_handlers_doc_does_not_claim_retired_surface() {
    // handlers.rs is not wired into the crate (lib.rs declares no
    // `mod handlers`), so nothing type-checks or rustdoc-checks its
    // prose: it kept claiming the crate "still owns the report DTOs
    // and the read-only ReportingRepository" after Phase 3 P3.1
    // retired that surface. Pin the file to the shell-only truth so
    // the next reader is not sent looking for types that do not exist.
    let handlers = include_str!("handlers.rs");
    for retired in ["ReportingRepository", "report DTOs"] {
        assert!(
            !handlers.contains(retired),
            "handlers.rs still claims retired surface: {retired}"
        );
    }
}

#[test]
fn reporting_manifest_grants_stay_read_only_and_reports_scoped() {
    // The shell owns no domain surface and claims no namespace grants,
    // so its manifest must not quietly widen either: capabilities are
    // exactly a read grant per declared dependency (no write/admin
    // capability over sales or inventory), and permissions are exactly
    // the two reports doors the bridge enforces (view, and the
    // stronger export) — nothing from another vertical.
    let parsed: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    let strings = |key: &str| -> Vec<&str> {
        parsed[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} must be an array"))
            .iter()
            .map(|v| v.as_str().expect("manifest entry must be a string"))
            .collect()
    };
    let expected_capabilities: Vec<String> = ReportingModule::new()
        .dependencies()
        .iter()
        .map(|dep| format!("read:{dep}"))
        .collect();
    assert_eq!(strings("capabilities"), expected_capabilities);
    assert_eq!(strings("permissions"), ["reports:view", "reports:export"]);
}

#[test]
fn reporting_manifest_passes_kernel_validation() {
    // The manifest pins above parse generic JSON, so they cannot see the
    // kernel schema: `ModuleManifest` denies unknown fields and
    // `validate` refuses an empty name and a non-semver version. A
    // manifest that drifts past those rules is one tooling rejects
    // while this crate stays green, so parse the shipped file through
    // the kernel type itself and pin the typed fields to the shell's
    // declaration. The shell owns no stores, so it must also claim no
    // database namespace.
    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");
    assert_eq!(manifest.id, ReportingModule::new().id());
    assert_eq!(manifest.name, "Reporting");
    assert_eq!(manifest.version, "1.0.0");
    assert_eq!(manifest.dependencies, ReportingModule::new().dependencies());
    assert_eq!(manifest.permissions, ["reports:view", "reports:export"]);
    assert_eq!(manifest.capabilities, ["read:inventory", "read:sales"]);
    assert!(manifest.database_namespace.is_empty());
}

#[test]
fn reporting_handlers_stay_unwired() {
    // handlers.rs is a record of why the `sale.completed` projection
    // was removed, not a module: lib.rs deliberately declares no
    // `mod handlers`. Wiring it back in is the first step to
    // resurrecting a handler in a shell that owns no domain surface,
    // and nothing else in this crate would notice — the file is
    // doc-comments only, so it compiles clean the moment it is wired.
    let lib = include_str!("lib.rs");
    for wiring in ["\nmod handlers;", "\npub mod handlers;"] {
        assert!(
            !lib.contains(wiring),
            "lib.rs wires the retired handlers record back into the crate"
        );
    }
}

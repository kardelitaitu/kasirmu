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
    use platform_kernel::ModuleStatus;

    let mut kernel = kernel_with_deps();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    let err = kernel
        .register(Box::new(ReportingModule::new()))
        .expect_err("duplicate registration must refuse");
    assert!(
        matches!(err, KernelError::DuplicateModule(id) if id == "reporting"),
        "expected DuplicateModule naming reporting, got {err:?}"
    );
    // The refusal must not replace or wedge the original registration:
    // the first shell still loads, starts, and stops under its id.
    assert_eq!(kernel.module_count(), 3);
    assert!(kernel.is_registered("reporting"));
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    assert_eq!(
        kernel.module_status("reporting"),
        Some(ModuleStatus::Started),
        "the original registration must survive a refused duplicate"
    );
    kernel.stop_all().unwrap();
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
    // the kernel type itself and pin every typed field exactly. The
    // shell owns no stores, so it must also claim no database
    // namespace. Description and author are pinned exactly, not by
    // substring or omission: joint manifest+README drift appending a
    // write claim to the description, or adding an author, survived
    // every other pin in this crate (mutation-proven), and the
    // description is the shell-truth statement tooling reads.
    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");
    assert_eq!(manifest.id, ReportingModule::new().id());
    assert_eq!(manifest.name, "Reporting");
    assert_eq!(manifest.version, "1.0.0");
    assert_eq!(
        manifest.description,
        "Reporting module shell: registered vertical with no event \
         handlers; sales, inventory, and financial aggregates are \
         computed directly from the live tables by \
         kasirmu_core::db::reports."
    );
    assert!(manifest.author.is_empty());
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
    // Any visibility (`pub(crate)`, `pub(super)`, ...) and any
    // `#[path = "handlers.rs"]` attribute under another module name
    // wire the record back in just as surely as a plain `mod`, and
    // both spellings survived the earlier exact-string check
    // (mutation-proven), so scan code lines for the module name and
    // the file name themselves rather than two literal spellings.
    for line in include_str!("lib.rs").lines() {
        let line = line.trim();
        if line.starts_with("//") {
            continue;
        }
        assert!(
            !line.contains("mod handlers") && !line.contains("handlers.rs"),
            "lib.rs wires the retired handlers record back into the crate: {line}"
        );
    }
}

#[test]
fn reporting_lifecycle_hooks_are_idempotent_and_order_tolerant() {
    // The shell owns no state, so its hooks must stay harmless however
    // the kernel sequences them: a stop after a failed start, a double
    // stop during shutdown, or a reload must never turn a no-op shell
    // into a boot/shutdown failure.
    let mut module = ReportingModule::new();
    assert!(module.on_stop().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_load().is_ok());
    assert!(module.on_load().is_ok());
    assert!(module.on_stop().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn reporting_registers_before_its_dependencies() {
    // Registration order at startup is not the shell's to control:
    // registering `reporting` first and its dependencies after must
    // still load, start, and stop cleanly (dependency order is the
    // kernel's topological sort, not registration order).
    let mut kernel = Kernel::new();
    kernel.register(Box::new(ReportingModule::new())).unwrap();
    kernel.register(Box::new(StubModule("sales"))).unwrap();
    kernel.register(Box::new(StubModule("inventory"))).unwrap();
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();
    assert!(kernel.is_registered("reporting"));
}

#[test]
fn reporting_manifest_description_states_shell_truth() {
    // The description is what tooling and operators read. Beyond not
    // claiming the removed `sale.completed` wiring, it must keep
    // stating the two facts that define the shell: it has no event
    // handlers, and aggregates live in the core reports facade.
    // Dropping either sentence re-opens the door to wiring a handler
    // here because "the manifest never said not to".
    let parsed: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    let description = parsed["description"]
        .as_str()
        .expect("description must be a string");
    assert!(
        description.contains("no event handlers"),
        "manifest description dropped the no-handlers truth: {description}"
    );
    assert!(
        description.contains("kasirmu_core::db::reports"),
        "manifest description dropped the facade pointer: {description}"
    );
}

#[test]
fn reporting_handlers_record_stays_comment_only() {
    // handlers.rs is unwired, so live code appended there compiles
    // nowhere and no test notices — until someone wires it back in
    // and the dormant code goes live unreviewed. The record must stay
    // prose: every non-empty line is a comment.
    // Code after a closing `*/` on the same line is live code too:
    // `/* record */ pub fn dormant() {}` survived the earlier
    // line-granular check (mutation-proven), so walk each line
    // segment by segment and require every segment outside a block
    // comment to be empty or a `//` comment.
    let mut in_block_comment = false;
    for (index, raw) in include_str!("handlers.rs").lines().enumerate() {
        let mut rest = raw.trim();
        loop {
            if in_block_comment {
                match rest.find("*/") {
                    Some(end) => {
                        in_block_comment = false;
                        rest = rest[end + 2..].trim();
                    }
                    None => break,
                }
            } else if rest.is_empty() || rest.starts_with("//") {
                break;
            } else if let Some(after_open) = rest.strip_prefix("/*") {
                match after_open.find("*/") {
                    Some(end) => rest = after_open[end + 2..].trim(),
                    None => {
                        in_block_comment = true;
                        break;
                    }
                }
            } else {
                panic!(
                    "handlers.rs line {} is live code in a comment-only record: {raw}",
                    index + 1
                );
            }
        }
    }
    assert!(!in_block_comment, "handlers.rs block comment never closes");
}

#[test]
fn reporting_cargo_dependencies_stay_shell_only() {
    // The shell's dependency list is the facade-bypass guard in
    // miniature: adding a domain crate here is the first step to
    // resurrecting a reporting surface that reads sales/inventory
    // directly instead of through `kasirmu_core::db::reports`.
    // Production deps are exactly the contract trait and logging;
    // dev-deps are exactly the kernel harness and JSON parsing.
    // The section list itself is pinned too: a dependency declared
    // under `[target.'cfg(...)'.dependencies]`,
    // `[build-dependencies]`, or a `[dependencies.<name>]` table
    // never reaches the two lists below, so without this census a
    // platform-gated domain crate (the facade bypass in miniature)
    // links on that platform while this test stays green. Any new
    // section -- features, a lib/bin target, a build script -- must
    // be a deliberate edit to this pin, not a silent widening.
    // Each declaration's spec is pinned exactly for the same reason:
    // the name alone does not say what links, so
    // `foundation = { package = "kasirmu-core", path = ... }` (or a
    // bare path/version/features override of any of the four) keeps
    // a shell-only name while linking a domain crate under it, and
    // survived the name-only pin (mutation-proven with a path
    // override). Workspace inheritance is the only allowed spec, so
    // versions and features stay the workspace's decision.
    let mut section = "";
    let mut sections: Vec<&str> = Vec::new();
    let mut production: Vec<(&str, &str)> = Vec::new();
    let mut dev: Vec<(&str, &str)> = Vec::new();
    for line in include_str!("../Cargo.toml").lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            section = line;
            sections.push(line);
        } else if let Some((name, spec)) = line.split_once('=') {
            match section {
                "[dependencies]" => production.push((name.trim(), spec.trim())),
                "[dev-dependencies]" => dev.push((name.trim(), spec.trim())),
                _ => {}
            }
        }
    }
    assert_eq!(
        sections,
        [
            "[package]",
            "[lints]",
            "[dependencies]",
            "[dev-dependencies]"
        ]
    );
    assert_eq!(
        production,
        [
            ("foundation", "{ workspace = true }"),
            ("tracing", "{ workspace = true }")
        ]
    );
    assert_eq!(
        dev,
        [
            ("platform-kernel", "{ workspace = true }"),
            ("serde_json", "{ workspace = true }")
        ]
    );
}

#[test]
fn reporting_readme_manifest_and_log_lines_match_shipped_files() {
    // The README is the page operators copy from: its manifest block
    // must be the shipped manifest (not a stale subset missing the
    // description/capabilities that define the shell), and the
    // lifecycle log lines it quotes must be the lines lib.rs emits,
    // so a swapped ready/shutting-down message is caught here rather
    // than misread during an incident.
    let readme = include_str!("../README.md");
    let manifest_block = readme
        .split("## Manifest")
        .nth(1)
        .and_then(|rest| rest.split("```json").nth(1))
        .and_then(|rest| rest.split("```").next())
        .expect("README must carry a json manifest block");
    let readme_manifest: serde_json::Value =
        serde_json::from_str(manifest_block).expect("README manifest block must be valid JSON");
    let shipped: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    assert_eq!(
        readme_manifest, shipped,
        "README manifest block drifted from manifest.json"
    );
    let lib = include_str!("lib.rs");
    // Scope the README check to the Lifecycle section and pair each
    // hook with its message: the dated audit stamps above the body
    // also quote these strings, so a whole-file `contains` would stay
    // green while the section operators actually read drifted.
    let lifecycle = readme
        .split("## Lifecycle")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("README must carry a Lifecycle section");
    for (hook, log_line) in [
        (
            "on_load",
            "reporting module: on_load — validating configuration",
        ),
        ("on_start", "reporting module: on_start — ready"),
        ("on_stop", "reporting module: on_stop — shutting down"),
    ] {
        assert!(lib.contains(log_line), "lib.rs lost log line: {log_line}");
        let quoted = lifecycle
            .lines()
            .find(|line| line.contains(&format!("**`{hook}`**")))
            .unwrap_or_else(|| panic!("README Lifecycle section lost the {hook} entry"));
        assert!(
            quoted.contains(log_line),
            "README Lifecycle {hook} entry quotes the wrong log line: {quoted}"
        );
    }
}

#[test]
fn reporting_shell_public_surface_and_context_hook_stay_closed() {
    // The shell's whole public surface is the retired-surface anchor,
    // the module type, and its constructor. A new `pub` item (a
    // re-export, a helper, a DTO) is a domain surface returning
    // through the front door, and an `on_context` override is how
    // the shell would start consuming granted capabilities; neither
    // was noticed by any earlier pin (mutation-proven: a leaked
    // `pub fn` and an `on_context` override both stayed green).
    // Census the `pub` lines of lib.rs exactly so widening either
    // is a deliberate edit to this pin.
    let lib = include_str!("lib.rs");
    let public: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub ") || line.starts_with("pub("))
        .collect();
    assert_eq!(
        public,
        [
            "pub const HAS_DOMAIN_SURFACE: bool = false;",
            "pub struct ReportingModule;",
            "pub fn new() -> Self {",
        ]
    );
    assert!(
        !lib.lines()
            .map(str::trim)
            .any(|line| !line.starts_with("//") && line.contains("fn on_context")),
        "lib.rs overrides on_context: the shell must not consume capabilities"
    );
}

#[test]
fn reporting_readme_registration_snippet_names_dependency_prerequisite() {
    // Twin parity: `dependencies()` declares inventory and sales, and
    // the kernel refuses `load_all` when either is unregistered (see
    // `reporting_module_load_refuses_each_missing_dependency_by_name`).
    // The README Registration snippet is what operators copy, so it
    // must not show a fresh kernel registering only `reporting` and
    // then loading/starting it -- that sequence always errors. It
    // must name every declared dependency as a registration
    // prerequisite, and its code block must stay at reporting's own
    // registration line rather than a lone-kernel lifecycle.
    let readme = include_str!("../README.md");
    let registration = readme
        .split("## Registration")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("README must carry a Registration section");
    for dep in ReportingModule::new().dependencies() {
        assert!(
            registration.contains(&format!("`{dep}`")),
            "README Registration section does not name the `{dep}` \
             dependency prerequisite: {registration}"
        );
    }
    let snippet = registration
        .split("```rust")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("README Registration section must carry a rust snippet");
    assert!(
        snippet.contains("ReportingModule::new()"),
        "README Registration snippet lost reporting's registration: {snippet}"
    );
    for lifecycle in ["load_all", "start_all"] {
        assert!(
            !snippet.contains(lifecycle),
            "README Registration snippet calls {lifecycle} on a kernel \
             holding only reporting, which dependency resolution \
             refuses: {snippet}"
        );
    }
}

#[test]
fn reporting_readme_header_states_shell_only_truth() {
    // Phase 3 P3.1 retired the read-only domain surface and
    // HAS_DOMAIN_SURFACE pins that decision in code, but the README
    // header kept advertising "Active (read-only report queries)"
    // and an overview claiming the module "generates and exports"
    // reports. That is the first thing a maintainer reads, and it
    // points new query/export work at a shell that must not grow a
    // facade-bypassing surface: aggregates live in
    // `kasirmu_core::db::reports`, and the export door is enforced
    // by the bridge, not implemented here. Pin the header and
    // overview to the shell truth, and the Event Handlers section
    // to handlers.rs being an unwired record, not a module.
    let readme = include_str!("../README.md");
    let header = readme
        .split("## Module Info")
        .next()
        .expect("README must carry a Module Info section");
    let status = header
        .lines()
        .find(|line| line.starts_with("**Status:**"))
        .expect("README header must carry a Status line");
    assert_eq!(
        status,
        "**Status:** Lifecycle stub — registered shell with no domain \
         surface; aggregates live in `kasirmu_core::db::reports`"
    );
    for false_claim in ["read-only report queries", "generates and exports"] {
        assert!(
            !header.contains(false_claim),
            "README header still claims a retired surface: {false_claim}"
        );
    }
    let overview = header
        .split("## Overview")
        .nth(1)
        .expect("README must carry an Overview section");
    assert!(
        overview.contains("no domain surface"),
        "README Overview dropped the shell-only truth: {overview}"
    );
    let handlers = readme
        .split("## Event Handlers")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("README must carry an Event Handlers section");
    assert!(
        handlers.contains("not wired into the crate"),
        "README Event Handlers section does not state handlers.rs is \
         unwired: {handlers}"
    );
    assert!(
        !handlers.contains("empty module"),
        "README Event Handlers section calls the unwired record a \
         module: {handlers}"
    );
}

#[test]
fn reporting_crate_has_no_auto_discovered_or_dormant_code() {
    // The Cargo section census pins declared sections, but Cargo also
    // auto-discovers targets no section names: a `build.rs` build
    // script, `src/main.rs` / `src/bin/*` binaries, and
    // `examples/` / `tests/` / `benches/` targets all compile (and a
    // build script runs) without touching Cargo.toml, lib.rs, or the
    // manifest -- a domain surface returning through the build while
    // every shell pin stays green. Likewise `include!` or a second
    // `#[path]` in lib.rs pulls dormant code in past the public-surface
    // census, which only reads lib.rs lines. Census the crate's source
    // tree and lib.rs inclusion points exactly so any of those is a
    // deliberate edit to this pin.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for target in [
        "build.rs",
        "src/main.rs",
        "src/bin",
        "examples",
        "tests",
        "benches",
    ] {
        assert!(
            !root.join(target).exists(),
            "auto-discovered target {target} entered the reporting shell"
        );
    }
    // A `[package] build = "..."` key points the build script at an
    // arbitrary file, so the absent `build.rs` above is not enough.
    let mut section = "";
    for line in include_str!("../Cargo.toml").lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
        } else if section == "[package]" {
            assert!(
                line.split_once('=').map(|(key, _)| key.trim()) != Some("build"),
                "Cargo.toml [package] declares a build script: {line}"
            );
        }
    }
    let mut sources: Vec<String> = std::fs::read_dir(root.join("src"))
        .expect("src directory must be readable")
        .map(|entry| {
            entry
                .expect("src entry must be readable")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !name.starts_with('.'))
        .collect();
    sources.sort();
    assert_eq!(sources, ["handlers.rs", "lib.rs", "lib_tests.rs"]);
    let lib = include_str!("lib.rs");
    let path_attrs: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("#[path"))
        .collect();
    assert_eq!(path_attrs, ["#[path = \"lib_tests.rs\"]"]);
    assert!(
        !lib.lines()
            .map(str::trim)
            .any(|line| !line.starts_with("//") && line.contains("include!")),
        "lib.rs includes dormant code past the shell census"
    );
}

#[test]
fn reporting_shell_impl_derive_and_fn_census_stays_closed() {
    // The public-surface census pins `pub` lines, but behaviour can
    // return to the shell without any new `pub` item: a `Drop` impl
    // runs automatically when the kernel drops the module, a private
    // helper called from a lifecycle hook is where a side effect
    // would live, and a derive widens what holders of the shell type
    // can do with it. All three together survived every earlier pin
    // (mutation-proven: `#[derive(Debug, Clone)]`, a private
    // `dormant_helper` called from `on_load`, and an `impl Drop`
    // stayed 30/30 green). Census the derive, impl, and fn
    // declarations of lib.rs exactly so any of those is a deliberate
    // edit to this pin. A declaration split across lines still
    // surfaces its first fragment (`impl`, `fn`, `#[derive(`), which
    // matches no expected entry, so line-splitting does not escape.
    let lib = include_str!("lib.rs");
    let mut derives: Vec<&str> = Vec::new();
    let mut impls: Vec<&str> = Vec::new();
    let mut fns: Vec<&str> = Vec::new();
    let mut in_block_comment = false;
    for raw in lib.lines() {
        let line = raw.trim();
        if in_block_comment {
            if line.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("/*") {
            if !rest.contains("*/") {
                in_block_comment = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("#[derive") {
            derives.push(line);
        }
        if line == "impl" || line.starts_with("impl ") || line.starts_with("impl<") {
            impls.push(line);
        }
        if line.split_whitespace().any(|token| token == "fn") {
            fns.push(line);
        }
    }
    assert_eq!(derives, ["#[derive(Debug)]"]);
    assert_eq!(
        impls,
        [
            "impl ReportingModule {",
            "impl Default for ReportingModule {",
            "impl Module for ReportingModule {",
        ]
    );
    assert_eq!(
        fns,
        [
            "pub fn new() -> Self {",
            "fn default() -> Self {",
            "fn id(&self) -> &'static str {",
            "fn dependencies(&self) -> &'static [&'static str] {",
            "fn on_load(&mut self) -> ModuleResult {",
            "fn on_start(&mut self) -> ModuleResult {",
            "fn on_stop(&mut self) -> ModuleResult {",
        ]
    );
}

#[test]
fn reporting_shell_code_lines_stay_exactly_the_log_only_shell() {
    // The declaration censuses above pin what the shell declares, but
    // not what its existing hook bodies do: an inline side effect in
    // `on_load` (a `std::fs::write`, a socket, a thread spawn -- std
    // needs no new dependency, fn, impl, or pub item) survived every
    // earlier pin at 31/31 green (mutation-proven), and the lifecycle
    // tests still pass because the hook keeps returning `Ok(())`.
    // That is the retired domain surface returning inside the shell
    // instead of beside it, past the facade-bypass guard the
    // dependency census exists to keep. Census every non-comment code
    // line of lib.rs exactly -- imports, attributes (including the
    // `deny(unsafe_code)`), and hook bodies -- so any behaviour at
    // all beyond log-and-Ok is a deliberate edit to this pin. Comment
    // lines stay free prose; code after a closing `*/` on the same
    // line is still captured, mirroring the handlers record check.
    let lib = include_str!("lib.rs");
    let mut code: Vec<&str> = Vec::new();
    let mut in_block_comment = false;
    for raw in lib.lines() {
        let mut rest = raw.trim();
        loop {
            if in_block_comment {
                match rest.find("*/") {
                    Some(end) => {
                        in_block_comment = false;
                        rest = rest[end + 2..].trim();
                    }
                    None => {
                        rest = "";
                        break;
                    }
                }
            } else if rest.is_empty() || rest.starts_with("//") {
                rest = "";
                break;
            } else if let Some(after_open) = rest.strip_prefix("/*") {
                match after_open.find("*/") {
                    Some(end) => rest = after_open[end + 2..].trim(),
                    None => {
                        in_block_comment = true;
                        rest = "";
                        break;
                    }
                }
            } else {
                break;
            }
        }
        if !rest.is_empty() {
            code.push(rest);
        }
    }
    assert!(!in_block_comment, "lib.rs block comment never closes");
    assert_eq!(
        code,
        [
            "#![deny(unsafe_code)]",
            "pub const HAS_DOMAIN_SURFACE: bool = false;",
            "use std::fmt::Debug;",
            "use foundation::contracts::{Module, ModuleResult};",
            "use tracing::info;",
            "#[derive(Debug)]",
            "pub struct ReportingModule;",
            "impl ReportingModule {",
            "pub fn new() -> Self {",
            "Self",
            "}",
            "}",
            "impl Default for ReportingModule {",
            "fn default() -> Self {",
            "Self::new()",
            "}",
            "}",
            "impl Module for ReportingModule {",
            "fn id(&self) -> &'static str {",
            "\"reporting\"",
            "}",
            "fn dependencies(&self) -> &'static [&'static str] {",
            "&[\"inventory\", \"sales\"]",
            "}",
            "fn on_load(&mut self) -> ModuleResult {",
            "info!(\"reporting module: on_load — validating configuration\");",
            "Ok(())",
            "}",
            "fn on_start(&mut self) -> ModuleResult {",
            "info!(\"reporting module: on_start — ready\");",
            "Ok(())",
            "}",
            "fn on_stop(&mut self) -> ModuleResult {",
            "info!(\"reporting module: on_stop — shutting down\");",
            "Ok(())",
            "}",
            "}",
            "#[cfg(test)]",
            "#[path = \"lib_tests.rs\"]",
            "mod tests;",
        ]
    );
}

#[test]
fn reporting_lib_doc_names_only_the_real_stub_verticals() {
    // The crate doc justifies keeping this shell by analogy with the
    // repo's stub verticals. That analogy must name the verticals
    // that are actually stubs: `purchasing` and `promotions`
    // self-declare stub status, while `giftcards` and `kitchen` own
    // live domain code (gift-card models; kitchen orders, devices,
    // and routing). Naming the latter as manifest-and-id shells with
    // no domain logic sends the next maintainer looking for logic
    // that supposedly does not exist, and understates what deleting
    // or rewiring those verticals would break.
    let lib = include_str!("lib.rs");
    let lines: Vec<&str> = lib.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains("stub verticals"))
        .expect("lib.rs doc must keep the stub-vertical analogy");
    let claim = lines[start..start + 2].join(" ");
    for stub in ["`purchasing`", "`promotions`"] {
        assert!(
            claim.contains(stub),
            "lib.rs stub-vertical claim dropped {stub}: {claim}"
        );
    }
    for live in ["`giftcards`", "`kitchen`"] {
        assert!(
            !claim.contains(live),
            "lib.rs claims live vertical {live} is a stub with no \
             domain logic: {claim}"
        );
    }
}

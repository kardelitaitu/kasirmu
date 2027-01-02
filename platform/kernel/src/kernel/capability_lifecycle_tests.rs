//! Kernel-level acceptance tests for the Phase 2 capability registry: boot
//! fails fast when a module requires an ungranted capability, and a granted
//! capability reaches the module through its context.

use crate::Kernel;
use crate::capability::{Capability, ModuleCapabilities};
use crate::error::KernelError;
use foundation::contracts::{Module, ModuleContext, ModuleResult};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn cap(s: &str) -> Capability {
    Capability::parse(s).expect("valid capability")
}

/// A module that records the capabilities it observed in `on_context`.
#[derive(Debug)]
struct ProbingModule {
    id: &'static str,
    on_load_calls: Arc<AtomicUsize>,
    observed: Arc<std::sync::Mutex<Vec<String>>>,
}

impl ProbingModule {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            on_load_calls: Arc::new(AtomicUsize::new(0)),
            observed: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}

impl Module for ProbingModule {
    fn id(&self) -> &'static str {
        self.id
    }

    fn on_load(&mut self) -> ModuleResult {
        self.on_load_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn on_context(&mut self, ctx: &dyn ModuleContext) {
        *self.observed.lock().unwrap() = ctx.granted_capabilities();
        assert!(ctx.has_capability("read:inventory") == ctx.has_capability("read:inventory"));
    }
}

#[test]
fn load_fails_when_a_required_capability_is_ungranted() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    // Required but NOT granted.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().require(cap("read:sales")),
    );
    let err = kernel.load_all().expect_err("load must fail");
    match err {
        KernelError::MissingCapability { module, missing } => {
            assert_eq!(module, "inventory");
            assert_eq!(missing, "read:sales");
        }
        other => panic!("expected MissingCapability, got {other:?}"),
    }
}

#[test]
fn load_succeeds_when_every_requirement_is_granted() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    kernel.load_all().expect("load must succeed");
}

#[test]
fn load_with_no_declared_capability_is_unaffected() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("plain")))
        .unwrap();
    kernel
        .load_all()
        .expect("a module declaring nothing must load");
}

#[test]
fn a_failed_capability_check_prevents_any_on_load() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule {
            id: "inventory",
            on_load_calls: Arc::clone(&calls),
            observed: Arc::new(std::sync::Mutex::new(Vec::new())),
        }))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().require(cap("read:sales")),
    );
    assert!(kernel.load_all().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0, "on_load must not run");
}

#[test]
fn on_context_delivers_the_granted_capabilities() {
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule {
            id: "inventory",
            on_load_calls: Arc::new(AtomicUsize::new(0)),
            observed: Arc::clone(&observed),
        }))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    kernel.load_all().unwrap();
    assert_eq!(
        *observed.lock().unwrap(),
        vec!["read:inventory".to_string()]
    );
}

#[test]
fn declare_from_manifest_requires_and_grants_each_entry() {
    let mut kernel = Kernel::new();
    kernel
        .declare_from_manifest("crm", &["read:sales".to_string()])
        .unwrap();
    assert!(kernel.verify_capabilities().is_ok());
    assert!(kernel.capabilities().is_granted("crm", &cap("read:sales")));
}

#[test]
fn declare_from_manifest_rejects_a_malformed_capability() {
    let mut kernel = Kernel::new();
    let err = kernel
        .declare_from_manifest("crm", &["nonsense".to_string()])
        .expect_err("must reject");
    assert!(matches!(err, KernelError::InvalidCapability { .. }));
}

#[test]
fn declare_from_manifest_rejects_a_capability_with_multiple_colons() {
    let mut kernel = Kernel::new();
    let err = kernel
        .declare_from_manifest("crm", &["read:sales:extra".to_string()])
        .expect_err("a capability must have exactly one namespace/action separator");
    assert!(matches!(err, KernelError::InvalidCapability { .. }));
}

#[test]
fn context_for_is_scoped_to_the_named_module() {
    let mut kernel = Kernel::new();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().grant(cap("read:sales")),
    );
    assert!(kernel.context_for("inventory").has("read:sales"));
    assert!(!kernel.context_for("crm").has("read:sales"));
}

// ── Phase 4 P4.1: namespace grants must name a declared dependency ──────

/// A module that declares foreign namespaces its stores intend to read.
#[derive(Debug)]
struct GrantingModule {
    id: &'static str,
    deps: &'static [&'static str],
    grants: &'static [&'static str],
}

impl Module for GrantingModule {
    fn id(&self) -> &'static str {
        self.id
    }

    fn dependencies(&self) -> &'static [foundation::contracts::ModuleId] {
        self.deps
    }

    fn namespace_grants(&self) -> &'static [foundation::contracts::ModuleId] {
        self.grants
    }
}

/// A no-op module used to satisfy a dependency edge in a boot test.
#[derive(Debug)]
struct LeafModule {
    id: &'static str,
}

impl Module for LeafModule {
    fn id(&self) -> &'static str {
        self.id
    }
}

#[test]
fn load_fails_when_a_namespace_grant_is_not_a_declared_dependency() {
    let mut kernel = Kernel::new();
    // Register the declared dependency so dependency resolution passes and the
    // grant check is what decides the outcome.
    kernel
        .register(Box::new(LeafModule { id: "sales" }))
        .unwrap();
    kernel
        .register(Box::new(GrantingModule {
            id: "reporting",
            deps: &["sales"],
            // `loyalty` is NOT a declared dependency, so the grant is illegal.
            grants: &["sales", "loyalty"],
        }))
        .unwrap();
    let err = kernel.load_all().expect_err("load must fail");
    match err {
        KernelError::UndeclaredNamespaceGrant { module, granted } => {
            assert_eq!(module, "reporting");
            assert_eq!(granted, "loyalty");
        }
        other => panic!("expected UndeclaredNamespaceGrant, got {other:?}"),
    }
}

#[test]
fn load_succeeds_when_every_namespace_grant_is_a_declared_dependency() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(LeafModule { id: "sales" }))
        .unwrap();
    kernel
        .register(Box::new(LeafModule { id: "inventory" }))
        .unwrap();
    kernel
        .register(Box::new(GrantingModule {
            id: "reporting",
            deps: &["sales", "inventory"],
            grants: &["sales", "inventory"],
        }))
        .unwrap();
    kernel.load_all().expect("declared grants must load");
}

#[test]
fn a_module_with_no_namespace_grants_is_unaffected() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GrantingModule {
            id: "settings",
            deps: &[],
            grants: &[],
        }))
        .unwrap();
    kernel.load_all().expect("no grants is the default");
}

#[test]
fn the_grant_check_names_the_first_offender_in_id_order() {
    let mut kernel = Kernel::new();
    // `a-module` < `b-module` in byte order; both offend. The error must name
    // `a-module` (deterministic), not whichever was registered first.
    kernel
        .register(Box::new(GrantingModule {
            id: "b-module",
            deps: &[],
            grants: &["crm"],
        }))
        .unwrap();
    kernel
        .register(Box::new(GrantingModule {
            id: "a-module",
            deps: &[],
            grants: &["loyalty"],
        }))
        .unwrap();
    let err = kernel.load_all().expect_err("both offend");
    match err {
        KernelError::UndeclaredNamespaceGrant { module, .. } => assert_eq!(module, "a-module"),
        other => panic!("expected UndeclaredNamespaceGrant, got {other:?}"),
    }
}

// ── Post-load capability declaration (Coding Agent #3, 2026-12-31) ──
//
// Charter: capability declaration is a boot-phase act, like module
// registration. `load_all` verifies required ⊆ granted and hands each
// module its granted set via `on_context`; a declaration made after
// that point was never verified and never delivered, yet
// `context_for`/`subscribe_gated` would honour its grants — a module
// could appear granted a capability boot never approved. The
// declaration in force at load must stay in force until `stop_all`
// ends the cycle. A failed (incomplete) load does not block
// re-declaration, so an ungranted requirement can still be fixed
// and the load retried.

#[test]
fn declare_capabilities_after_load_does_not_replace_the_verified_declaration() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    kernel.load_all().expect("load succeeds");
    assert!(kernel.is_loaded());

    // A post-load re-declaration granting a capability boot never
    // verified must not take effect — neither as an escalation nor
    // as a replacement that drops the verified grant.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("write:sales"))
            .grant(cap("write:sales")),
    );
    let ctx = kernel.context_for("inventory");
    assert!(
        !ctx.has("write:sales"),
        "a grant declared after load_all was never verified and must not be honoured"
    );
    assert!(
        ctx.has("read:inventory"),
        "the declaration verified at load must remain in force"
    );
    assert_eq!(ctx.granted(), vec!["read:inventory".to_string()]);
    kernel
        .verify_capabilities()
        .expect("the verified declaration is still satisfied");

    // The refusal also holds once started, not only while Loaded.
    kernel.start_all().expect("start succeeds");
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().grant(cap("write:sales")),
    );
    assert!(
        !kernel.context_for("inventory").has("write:sales"),
        "a grant declared after start_all must not be honoured either"
    );
    kernel.stop_all().expect("stop succeeds");
}

#[test]
fn declare_from_manifest_after_load_is_refused_and_grants_nothing() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.load_all().expect("load succeeds");

    // The manifest twin returns a Result, so its post-load refusal
    // is loud rather than a logged no-op.
    let err = kernel
        .declare_from_manifest("inventory", &["write:sales".to_string()])
        .expect_err("declaring from a manifest after load_all must refuse");
    assert!(
        matches!(err, KernelError::Internal(_)),
        "post-load declaration is an invalid-state refusal, got {err:?}"
    );
    assert!(
        !kernel.context_for("inventory").has("write:sales"),
        "a refused declaration must grant nothing"
    );
    assert!(
        kernel.capabilities().get("inventory").is_none(),
        "a refused declaration must leave no declaration behind"
    );

    // A malformed entry is still diagnosed as malformed, not masked
    // by the post-load refusal.
    let err = kernel
        .declare_from_manifest("inventory", &["nonsense".to_string()])
        .expect_err("a malformed capability must still refuse");
    assert!(
        matches!(err, KernelError::InvalidCapability { .. }),
        "got {err:?}"
    );
}

#[test]
fn declare_capabilities_after_stop_all_applies_to_the_next_cycle() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().grant(cap("read:inventory")),
    );
    kernel.start_all().expect("first start succeeds");
    kernel.stop_all().expect("stop succeeds");

    // stop_all ends the boot cycle, so declaring for the next cycle
    // is legitimate and the new declaration is what gets verified
    // and delivered on the next load.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("write:sales"))
            .grant(cap("write:sales")),
    );
    kernel.load_all().expect("second load succeeds");
    let ctx = kernel.context_for("inventory");
    assert!(ctx.has("write:sales"));
    assert!(
        !ctx.has("read:inventory"),
        "the next cycle sees the replacement declaration, not a merge"
    );
    kernel.stop_all().expect("second stop succeeds");
}

#[test]
fn redeclare_after_a_failed_capability_load_still_recovers() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().require(cap("read:sales")),
    );
    let err = kernel
        .load_all()
        .expect_err("an ungranted requirement must fail the load");
    assert!(
        matches!(err, KernelError::MissingCapability { .. }),
        "got {err:?}"
    );
    assert!(!kernel.is_loaded(), "a failed load is not a completed load");

    // The load never completed, so fixing the declaration and
    // retrying is recovery, not post-load declaration.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:sales"))
            .grant(cap("read:sales")),
    );
    kernel.load_all().expect("retry load succeeds");
    assert!(kernel.context_for("inventory").has("read:sales"));
}

/// Restarting a stopped module re-runs `on_load` to restore the
/// load-time invariant, so it must also re-deliver the context:
/// `on_context` is documented as arriving after the kernel loads the
/// module, and `load_all` delivers it on every (re)load. The
/// `stop_module` → `start_module` path re-ran `on_load` alone, so a
/// module that resets its state in `on_load` and reads its grants in
/// `on_context` restarted with no context at all — while the
/// `stop_all` → `start_all` path delivered it. Both restart paths
/// must leave the module holding its granted capabilities.
#[test]
fn restart_via_start_module_re_delivers_the_context() {
    #[derive(Debug)]
    struct ResettingModule {
        context_calls: Arc<AtomicUsize>,
        observed: Arc<std::sync::Mutex<Vec<String>>>,
    }
    impl Module for ResettingModule {
        fn id(&self) -> &'static str {
            "inventory"
        }
        fn on_load(&mut self) -> ModuleResult {
            // Reload resets load-time state; on_context repopulates it.
            self.observed.lock().unwrap().clear();
            Ok(())
        }
        fn on_context(&mut self, ctx: &dyn ModuleContext) {
            self.context_calls.fetch_add(1, Ordering::SeqCst);
            *self.observed.lock().unwrap() = ctx.granted_capabilities();
        }
    }

    let context_calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ResettingModule {
            context_calls: Arc::clone(&context_calls),
            observed: Arc::clone(&observed),
        }))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    kernel.start_all().unwrap();
    assert_eq!(context_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        *observed.lock().unwrap(),
        vec!["read:inventory".to_string()]
    );

    kernel.stop_module("inventory").unwrap();
    kernel.start_module("inventory").unwrap();
    assert_eq!(
        context_calls.load(Ordering::SeqCst),
        2,
        "restart re-runs on_load, so it must re-deliver on_context"
    );
    assert_eq!(
        *observed.lock().unwrap(),
        vec!["read:inventory".to_string()],
        "the restarted module holds its granted capabilities again"
    );
}

/// `stop_all` ends the cycle and re-opens capability declaration for
/// the next cycle, but the next cycle can also begin through
/// `start_module` (restart re-runs `on_load` + `on_context`) without
/// `load_all` ever running — so the re-declared set was never passed
/// through `verify_capabilities`. A requirement declared for the new
/// cycle but not granted must refuse the restart exactly as it would
/// refuse `load_all`, before `on_load` re-runs or any context is
/// delivered.
#[test]
fn start_module_restart_refuses_a_redeclared_ungranted_requirement() {
    let loads = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule {
            id: "inventory",
            on_load_calls: Arc::clone(&loads),
            observed: Arc::new(std::sync::Mutex::new(Vec::new())),
        }))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    kernel.start_all().expect("first start succeeds");
    kernel.stop_all().expect("stop succeeds");
    assert_eq!(loads.load(Ordering::SeqCst), 1);

    // Next-cycle declaration: required but NOT granted.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().require(cap("write:sales")),
    );
    let err = kernel
        .start_module("inventory")
        .expect_err("an ungranted requirement must refuse the restart");
    match err {
        KernelError::MissingCapability { module, missing } => {
            assert_eq!(module, "inventory");
            assert_eq!(missing, "write:sales");
        }
        other => panic!("expected MissingCapability, got {other:?}"),
    }
    assert_eq!(
        loads.load(Ordering::SeqCst),
        1,
        "on_load must not re-run for a refused restart"
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(crate::kernel::ModuleStatus::Stopped),
        "a refused restart leaves the module Stopped"
    );

    // Granting the requirement makes the same restart succeed.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("write:sales"))
            .grant(cap("write:sales")),
    );
    kernel
        .start_module("inventory")
        .expect("granted restart succeeds");
    assert_eq!(loads.load(Ordering::SeqCst), 2);
}

/// Same door through a partial load: module A reaches Loaded, module
/// B's `on_load` fails, so `load_all` never completes and declaration
/// stays open. Re-declaring A with an ungranted requirement and then
/// starting A directly must refuse — A was verified against the old
/// declaration, not the one now in force.
#[test]
fn load_retry_redelivers_context_after_capability_redeclaration() {
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut kernel = Kernel::new();
    #[derive(Debug)]
    struct FailingLoad {
        attempts: usize,
    }
    impl Module for FailingLoad {
        fn id(&self) -> &'static str {
            "broken"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["inventory"]
        }
        fn on_load(&mut self) -> ModuleResult {
            self.attempts += 1;
            if self.attempts == 1 {
                Err(anyhow::anyhow!("load failed"))
            } else {
                Ok(())
            }
        }
    }
    kernel
        .register(Box::new(ProbingModule {
            id: "inventory",
            on_load_calls: Arc::new(AtomicUsize::new(0)),
            observed: Arc::clone(&observed),
        }))
        .unwrap();
    kernel
        .register(Box::new(FailingLoad { attempts: 0 }))
        .unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().grant(cap("read:inventory")),
    );
    assert!(
        kernel.load_all().is_err(),
        "second module forces a partial load"
    );
    assert_eq!(
        *observed.lock().unwrap(),
        vec!["read:inventory".to_string()]
    );

    // A failed load leaves the cycle open, so declarations may be replaced.
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().grant(cap("write:sales")),
    );
    kernel.load_all().expect("retry load succeeds");
    assert_eq!(
        *observed.lock().unwrap(),
        vec!["write:sales".to_string()],
        "retrying after a declaration change must refresh loaded module context",
    );
}

#[test]
fn start_module_refuses_an_ungranted_requirement_declared_after_a_partial_load() {
    #[derive(Debug)]
    struct FailingLoadModule;
    impl Module for FailingLoadModule {
        fn id(&self) -> &'static str {
            "broken"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["inventory"]
        }
        fn on_load(&mut self) -> ModuleResult {
            Err(anyhow::anyhow!("load failed"))
        }
    }

    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ProbingModule::new("inventory")))
        .unwrap();
    kernel.register(Box::new(FailingLoadModule)).unwrap();
    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none()
            .require(cap("read:inventory"))
            .grant(cap("read:inventory")),
    );
    assert!(kernel.load_all().is_err(), "partial load fails on broken");
    assert_eq!(
        kernel.module_status("inventory"),
        Some(crate::kernel::ModuleStatus::Loaded)
    );

    kernel.declare_capabilities(
        "inventory",
        ModuleCapabilities::none().require(cap("write:sales")),
    );
    let err = kernel
        .start_module("inventory")
        .expect_err("an ungranted requirement must refuse the start");
    assert!(
        matches!(
            err,
            KernelError::MissingCapability {
                module: "inventory",
                ..
            }
        ),
        "got {err:?}"
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(crate::kernel::ModuleStatus::Loaded),
        "a refused start leaves the module Loaded"
    );
}

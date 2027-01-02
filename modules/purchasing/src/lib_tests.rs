//! Tests for the purchasing module stub lifecycle.

use super::*;
use platform_kernel::Kernel;

/// Minimal stand-in for a dependency the kernel must resolve.
#[derive(Debug)]
struct StubModule(&'static str);

impl Module for StubModule {
    fn id(&self) -> ModuleId {
        self.0
    }
}

fn kernel_with_deps() -> Kernel {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("inventory")))
        .expect("register inventory stub");
    kernel
}

#[test]
fn module_id_matches_manifest() {
    assert_eq!(PurchasingModule::new().id(), "purchasing");
    assert_eq!(MODULE_ID, "purchasing");
}

#[test]
fn declares_inventory_dependency() {
    assert_eq!(PurchasingModule::new().dependencies(), &["inventory"]);
}

#[test]
fn manifest_json_matches_module_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(parsed["id"], "purchasing");

    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, PurchasingModule::new().dependencies().to_vec());
}

#[test]
fn full_lifecycle_through_kernel() {
    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    assert!(kernel.is_registered("purchasing"));

    kernel.load_all().expect("load_all");
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("stop_all");

    assert!(kernel.is_registered("purchasing"));
}

/// Dependency stand-in whose load/start hooks fail while the shared
/// flags are set, so a test can observe whether purchasing's own hook
/// had already run when its dependency failed.
#[derive(Debug)]
struct FailingDependency {
    fail_load: std::sync::Arc<std::sync::atomic::AtomicBool>,
    fail_start: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Module for FailingDependency {
    fn id(&self) -> ModuleId {
        "inventory"
    }

    fn on_load(&mut self) -> ModuleResult {
        if self.fail_load.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow::anyhow!("inventory load failed (injected)"));
        }
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        if self.fail_start.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow::anyhow!("inventory start failed (injected)"));
        }
        Ok(())
    }
}

fn kernel_with_failing_dependency(
    fail_load: bool,
    fail_start: bool,
) -> (
    Kernel,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let fail_load = Arc::new(AtomicBool::new(fail_load));
    let fail_start = Arc::new(AtomicBool::new(fail_start));
    let mut kernel = Kernel::new();
    // Register purchasing FIRST: registration order must not decide
    // hook order, the declared dependency edge must.
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    kernel
        .register(Box::new(FailingDependency {
            fail_load: Arc::clone(&fail_load),
            fail_start: Arc::clone(&fail_start),
        }))
        .expect("register inventory stand-in");
    (kernel, fail_load, fail_start)
}

/// Ordering: the stub exists so the purchasing -> inventory edge is
/// exercised before any receiving logic depends on it, so inventory's
/// `on_load` must run before purchasing's. A failing dependency load
/// therefore leaves purchasing untouched (still Registered, its hook
/// never ran), and the retry after the dependency recovers loads both.
#[test]
fn loads_after_its_dependency() {
    use platform_kernel::{KernelError, ModuleStatus};
    use std::sync::atomic::Ordering;

    let (mut kernel, fail_load, _fail_start) = kernel_with_failing_dependency(true, false);

    let err = kernel.load_all().expect_err("dependency load failure");
    assert!(
        matches!(
            err,
            KernelError::LifecycleError {
                module: "inventory",
                operation: "load",
                ..
            }
        ),
        "expected inventory load LifecycleError, got {err:?}"
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Registered),
        "purchasing must not load before its dependency"
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Registered)
    );

    fail_load.store(false, Ordering::SeqCst);
    kernel.load_all().expect("load retry after recovery");
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Loaded)
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Loaded)
    );
}

/// Ordering, start phase: inventory's `on_start` runs before
/// purchasing's, so a dependency start failure leaves purchasing
/// Loaded (not Started, its hook never ran) and a retry once the
/// dependency recovers starts both — a partial start at the
/// dependency must not wedge the dependent.
#[test]
fn starts_after_its_dependency_and_recovers() {
    use platform_kernel::{KernelError, ModuleStatus};
    use std::sync::atomic::Ordering;

    let (mut kernel, _fail_load, fail_start) = kernel_with_failing_dependency(false, true);
    kernel.load_all().expect("load_all");

    let err = kernel.start_all().expect_err("dependency start failure");
    assert!(
        matches!(
            err,
            KernelError::LifecycleError {
                module: "inventory",
                operation: "start",
                ..
            }
        ),
        "expected inventory start LifecycleError, got {err:?}"
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Loaded),
        "purchasing must not start before its dependency"
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Loaded)
    );

    fail_start.store(false, Ordering::SeqCst);
    kernel.start_all().expect("start retry after recovery");
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Started)
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
    kernel.stop_all().expect("stop_all");
}

#[test]
fn missing_dependency_is_rejected() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    // `inventory` was never registered, so dependency resolution fails.
    assert!(kernel.load_all().is_err());
}

#[test]
fn duplicate_registration_fails() {
    use platform_kernel::{KernelError, ModuleStatus};

    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("first registration");
    // Exact variant, not just is_err: the refusal must name purchasing,
    // and it must not replace or wedge the original registration.
    let err = kernel
        .register(Box::new(PurchasingModule::new()))
        .expect_err("duplicate registration must be refused");
    assert!(
        matches!(err, KernelError::DuplicateModule("purchasing")),
        "expected DuplicateModule(purchasing), got {err:?}"
    );
    kernel
        .register(Box::new(StubModule("inventory")))
        .expect("register inventory after refused duplicate");
    kernel.start_all().expect("start after refused duplicate");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started),
        "the original registration must survive a refused duplicate"
    );
}

#[test]
fn lifecycle_hooks_are_individually_ok() {
    let mut module = PurchasingModule::new();
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn validation_error_carries_field_and_message() {
    let err = PurchasingError::validation("supplier_id", "must not be empty");
    assert!(err.to_string().contains("supplier_id"));
    assert!(err.to_string().contains("must not be empty"));
}

/// The manifest is the boot-time capability source for this module, so its
/// permission/capability surface is pinned exactly: widening it (for
/// example adding `write:inventory`, which the boot capability test does
/// not check because it only follows `read:` grants to dependencies) must
/// fail here rather than silently grant the stub a foreign write namespace
/// before any purchasing logic exists to justify it.
#[test]
fn manifest_permissions_and_capabilities_are_exactly_the_declared_surface() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");

    let strings = |key: &str| -> Vec<&str> {
        parsed[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} must be an array"))
            .iter()
            .map(|v| {
                v.as_str()
                    .unwrap_or_else(|| panic!("{key} entries must be strings"))
            })
            .collect()
    };

    assert_eq!(
        strings("permissions"),
        [
            "purchasing:view",
            "purchasing:order",
            "purchasing:receive",
            "purchasing:manage",
        ]
    );
    assert_eq!(
        strings("capabilities"),
        ["read:inventory", "read:purchasing", "write:purchasing"]
    );
}

fn kernel_with_purchasing() -> Kernel {
    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    kernel
}

/// Replay: a second `load_all` (retry after a partial failure, an
/// accidental double call, or a stray call after start) must neither
/// fail nor demote a started module back to Loaded. When this stub is
/// promoted, `on_load` is where event handlers register, so a replay
/// that re-ran it would double-register receipt handlers.
#[test]
fn load_replay_is_idempotent_and_never_demotes_started() {
    use platform_kernel::ModuleStatus;

    let mut kernel = kernel_with_purchasing();
    kernel.load_all().expect("first load_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Loaded)
    );

    kernel.load_all().expect("replayed load_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Loaded)
    );

    kernel.start_all().expect("start_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );

    kernel.load_all().expect("load_all replay after start");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started),
        "a load replay must not demote a started module"
    );
}

/// Dependency stand-in that counts its `on_start` calls, so a replay
/// test can observe whether the kernel re-ran a started module's hook.
#[derive(Debug)]
struct CountingDependency {
    starts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Module for CountingDependency {
    fn id(&self) -> ModuleId {
        "inventory"
    }

    fn on_start(&mut self) -> ModuleResult {
        self.starts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// Replay: starting an already-started kernel is refused. The
/// kernel start-retry contract resumes only after a partial start
/// (preserving the modules that already started); a replay after a
/// full start refuses instead of re-running any `on_start` -- the
/// safety property this pin exists for, since a promoted
/// purchasing `on_start` that re-registered receipt handlers could
/// receive a purchase order twice. The refusal must re-run no
/// hooks, leave the module Started, and a later clean stop must
/// still work.
#[test]
fn start_replay_refuses_double_start_and_never_reruns_hooks() {
    use platform_kernel::ModuleStatus;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let starts = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    // Register purchasing FIRST: hook order must come from the declared
    // dependency edge, not registration order.
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    kernel
        .register(Box::new(CountingDependency {
            starts: Arc::clone(&starts),
        }))
        .expect("register inventory stand-in");

    kernel.start_all().expect("first start_all");
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    let err = kernel
        .start_all()
        .expect_err("replayed start_all after a full start is refused");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    let err = kernel
        .start_all()
        .expect_err("second replayed start_all is refused the same way");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    assert_eq!(
        starts.load(Ordering::SeqCst),
        1,
        "a start replay must not re-run a started module hook"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Started)
    );

    kernel.stop_all().expect("stop after start replays");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Stopped)
    );
}

/// Replay/restart: stop is replayable, and a stopped module can be
/// started again (the shutdown-then-relaunch-in-process cycle) without
/// re-registering or reloading by hand.
#[test]
fn stop_replay_and_restart_cycle() {
    use platform_kernel::ModuleStatus;

    let mut kernel = kernel_with_purchasing();
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("first stop_all");
    kernel.stop_all().expect("replayed stop_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Stopped)
    );

    kernel.start_all().expect("restart after stop");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
    kernel.stop_all().expect("final stop_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Stopped)
    );
}

/// Failure injection/recovery: a load that fails because `inventory`
/// is missing must name purchasing/inventory, must not poison the
/// module's status, and must succeed on retry once the dependency is
/// registered — a failed first boot is recoverable, not terminal.
#[test]
fn missing_dependency_failure_recovers_once_dependency_registers() {
    use platform_kernel::{KernelError, ModuleStatus};

    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");

    let err = kernel.load_all().expect_err("load without inventory");
    assert!(
        matches!(
            err,
            KernelError::MissingDependency {
                module: "purchasing",
                dep: "inventory"
            }
        ),
        "expected MissingDependency purchasing->inventory, got {err:?}"
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Registered),
        "a failed load must not advance or poison the status"
    );

    kernel
        .register(Box::new(StubModule("inventory")))
        .expect("register inventory after failure");
    kernel.load_all().expect("load retry after recovery");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Loaded)
    );
    kernel.start_all().expect("start after recovery");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
}

/// Out-of-order stop: stopping before any start (shutdown racing a
/// failed/slow boot) must not wedge the module — a later start still
/// loads and starts it.
#[test]
fn stop_before_start_does_not_wedge_later_start() {
    use platform_kernel::ModuleStatus;

    let mut kernel = kernel_with_purchasing();
    kernel.stop_all().expect("stop before start");
    // Only Started/Loaded modules transition to Stopped; a module that
    // never loaded stays Registered, so the early stop is a no-op for
    // its status rather than a state it must be rescued from.
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Registered)
    );
    kernel.start_all().expect("start after early stop");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
}

/// Assertion strength: the substring test above cannot tell field from
/// message (swapping them keeps both substrings present). Pin the exact
/// variants callers match on, including the `Db` conversion, so a
/// field/message swap or a variant reshuffle fails here.
#[test]
fn error_variants_carry_exact_fields() {
    let err = PurchasingError::validation("supplier_id", "must not be empty");
    assert!(
        matches!(
            err,
            PurchasingError::Validation {
                field: "supplier_id",
                ref message
            } if message == "must not be empty"
        ),
        "validation must keep field and message in their own slots"
    );

    let err = PurchasingError::NotFound {
        entity: "purchase_order",
        id: "po-42".to_string(),
    };
    assert!(matches!(
        err,
        PurchasingError::NotFound {
            entity: "purchase_order",
            ref id
        } if id == "po-42"
    ));

    let err: PurchasingError = rusqlite::Error::QueryReturnedNoRows.into();
    assert!(
        matches!(
            err,
            PurchasingError::Db(rusqlite::Error::QueryReturnedNoRows)
        ),
        "rusqlite errors must convert into the Db variant unchanged"
    );
}

/// Dependency stand-in whose `on_stop` fails while the shared flag is
/// set, so a test can observe purchasing teardown when its dependency
/// refuses to stop cleanly.
#[derive(Debug)]
struct StopFailingDependency {
    fail_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Module for StopFailingDependency {
    fn id(&self) -> ModuleId {
        "inventory"
    }

    fn on_stop(&mut self) -> ModuleResult {
        if self.fail_stop.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow::anyhow!("inventory stop failed (injected)"));
        }
        Ok(())
    }
}

/// Failure injection, stop phase: load/start dependency failures are
/// pinned above, but a dependency that fails to STOP was not. Shutdown
/// must still tear purchasing down (reverse dependency order: the
/// dependent stops first, while inventory is still up), surface the
/// failure naming inventory/stop rather than swallowing it, and leave
/// the kernel restartable once the dependency stops cleanly — a failed
/// shutdown must not wedge the next boot in-process. When this stub is
/// promoted, purchasing teardown is where receipt handlers unregister;
/// skipping it because inventory failed would leak handlers into the
/// restarted kernel.
#[test]
fn dependency_stop_failure_still_stops_purchasing_and_recovers() {
    use platform_kernel::{KernelError, ModuleStatus};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fail_stop = Arc::new(AtomicBool::new(true));
    let mut kernel = Kernel::new();
    // Register purchasing FIRST: hook order must come from the declared
    // dependency edge, not registration order.
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    kernel
        .register(Box::new(StopFailingDependency {
            fail_stop: Arc::clone(&fail_stop),
        }))
        .expect("register inventory stand-in");
    kernel.start_all().expect("start_all");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );

    let err = kernel
        .stop_all()
        .expect_err("dependency stop failure must surface");
    assert!(
        matches!(
            err,
            KernelError::LifecycleError {
                module: "inventory",
                operation: "stop",
                ..
            }
        ),
        "expected inventory stop LifecycleError, got {err:?}"
    );
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Stopped),
        "purchasing must still stop when its dependency fails to"
    );
    assert!(!kernel.is_started(), "kernel must not report started");

    fail_stop.store(false, Ordering::SeqCst);
    kernel.stop_all().expect("stop retry after recovery");
    kernel.start_all().expect("restart after failed stop");
    assert_eq!(
        kernel.module_status("purchasing"),
        Some(ModuleStatus::Started)
    );
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Started)
    );
    kernel.stop_all().expect("final stop_all");
}

/// Assertion strength: variant-field pins cannot see the Display
/// template, and the substring pin cannot tell field from message, so
/// swapping the slots (or dropping the id) in a `#[error(...)]` string
/// survived mutation. Operators read these strings in logs when a
/// supplier/PO lookup or validation fails, so each field must render
/// in its own slot, and the Db variant must keep the wrapped rusqlite
/// error rather than a bare prefix.
#[test]
fn error_display_puts_each_field_in_its_own_slot() {
    assert_eq!(
        PurchasingError::validation("supplier_id", "must not be empty").to_string(),
        "validation error on supplier_id: must not be empty"
    );
    assert_eq!(
        PurchasingError::NotFound {
            entity: "purchase_order",
            id: "po-42".to_string(),
        }
        .to_string(),
        "not found: purchase_order po-42"
    );
    let db: PurchasingError = rusqlite::Error::QueryReturnedNoRows.into();
    assert_eq!(
        db.to_string(),
        format!("database error: {}", rusqlite::Error::QueryReturnedNoRows)
    );
}

/// `Default` is part of the public construction surface (the derive on
/// the unit struct); removing it compiled clean because every in-crate
/// caller uses `new()`. Pin the derive with a bound assertion and
/// construct via the unit struct itself
/// (clippy::default_constructed_unit_structs): same id, same dependency
/// edge, hooks Ok.
#[test]
fn default_construction_matches_new() {
    fn assert_default<T: Default>() {}
    assert_default::<PurchasingModule>();
    let mut module = PurchasingModule;
    assert_eq!(module.id(), PurchasingModule::new().id());
    assert_eq!(module.dependencies(), &["inventory"]);
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

/// The manifest is this stub's boot-time identity/capability source, and
/// the partial pins above only cover id, dependencies, permissions, and
/// capabilities. Mutation showed the rest could drift silently: a
/// `database_namespace` claim (this stub owns no tables, so claiming any
/// table prefix — let alone a foreign one like `sales_` — must be a
/// deliberate promotion step, and kernel validation only checks the
/// prefix format, not ownership), an unknown key, or a name/version/
/// description edit that contradicts the README module table and the
/// stub status. Pin the whole declared surface exactly so every such
/// change is a reviewed edit to this test.
#[test]
fn manifest_declared_surface_is_exactly_the_stub_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(
        parsed,
        serde_json::json!({
            "id": "purchasing",
            "name": "Purchasing",
            "version": "0.1.0",
            "description": "Supplier records, purchase orders, goods receipt, and landed-cost updates. Command DTOs and bodies below the bridge doors; supplier/PO tables stay in kasirmu-core.",
            "author": "kasir.mu contributors",
            "dependencies": ["inventory"],
            "permissions": [
                "purchasing:view",
                "purchasing:order",
                "purchasing:receive",
                "purchasing:manage",
            ],
            "capabilities": ["read:inventory", "read:purchasing", "write:purchasing"],
        }),
        "manifest drifted from the declared stub surface; if this is a \
         deliberate promotion step, update this pin in the same change"
    );
}

/// The exact-JSON pin above cannot see the kernel schema, mirroring the
/// promotions/reporting stubs: `ModuleManifest` denies unknown fields,
/// rejects a duplicated JSON key that generic `Value` parsing silently
/// collapses to the last value, and `validate` refuses an empty name, a
/// non-semver version, and malformed permission/capability/namespace
/// shapes. A manifest (or a kernel schema change: a renamed field, a new
/// required field, a tightened `validate`) drifting past those rules is
/// one boot tooling rejects while generic-JSON pins stay green, so parse
/// the shipped file through the kernel type itself and pin every typed
/// field exactly. In particular this stub owns no tables, so it must
/// claim no `database_namespace` table prefix: a foreign prefix such as
/// `sales_` passes kernel format validation while silently claiming
/// another module's namespace, and claiming any prefix at all must be a
/// deliberate promotion step. The description's placement claim is
/// pinned for the same reason: command DTOs and bodies sit below the
/// bridge doors while supplier/PO tables stay in kasirmu-core, and a
/// migration that moves those tables here must update it deliberately.
#[test]
fn manifest_passes_kernel_validation_with_exact_typed_fields() {
    use platform_kernel::ModuleManifest;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");

    assert_eq!(manifest.id, PurchasingModule::new().id());
    assert_eq!(manifest.name, "Purchasing");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(
        manifest.description,
        "Supplier records, purchase orders, goods receipt, and \
         landed-cost updates. Command DTOs and bodies below the bridge \
         doors; supplier/PO tables stay in kasirmu-core."
    );
    assert_eq!(manifest.author, "kasir.mu contributors");
    assert_eq!(
        manifest.dependencies,
        PurchasingModule::new().dependencies()
    );
    assert_eq!(
        manifest.permissions,
        [
            "purchasing:view",
            "purchasing:order",
            "purchasing:receive",
            "purchasing:manage",
        ]
    );
    assert_eq!(
        manifest.capabilities,
        ["read:inventory", "read:purchasing", "write:purchasing"]
    );
    assert!(manifest.database_namespace.is_empty());
}

/// The stub owns no stores and reads no foreign namespace — receiving
/// logic does not exist yet — so it must claim no namespace grants,
/// mirroring the promotions stub. The manifest's `read:inventory`
/// capability declares the future receiving dependency; it is not a
/// present-tense grant. Claiming `inventory` here would pass the
/// kernel's dependency check (inventory is a declared dependency) while
/// silently widening the namespace boundary for a module with no
/// repository to justify it — mutation-proven: that override passed
/// every other test in this crate — so the empty set is pinned exactly
/// and the migration that adds a repository must widen it deliberately.
#[test]
fn purchasing_module_claims_no_namespace_grants() {
    assert!(PurchasingModule::new().namespace_grants().is_empty());
    // Unit-struct construction (clippy::default_constructed_unit_structs);
    // the Default derive stays pinned by the bound assertion, since
    // removing it would otherwise compile clean.
    fn assert_default<T: Default>() {}
    assert_default::<PurchasingModule>();
    assert!(PurchasingModule.namespace_grants().is_empty());
}

/// Diagnostic contract: the variant/display pins above cannot see the
/// `std::error::Error::source` chain or the `validation` constructor's
/// input type. Both survived mutation (a manual `From` impl in place of
/// `#[from]` drops the source while keeping variant and display; a
/// `&str`-only constructor keeps every existing call compiling). When
/// this stub is promoted, receipt failures surface through `Db` and
/// operators need the wrapped rusqlite cause in the chain, while
/// validation messages are built with `format!` (owned text naming the
/// supplier/PO), so both halves are pinned: `Db` keeps its source,
/// the leaf variants claim none, and owned/borrowed text is accepted
/// verbatim.
#[test]
fn error_source_chain_and_owned_validation_text() {
    use std::error::Error as _;

    let db: PurchasingError = rusqlite::Error::QueryReturnedNoRows.into();
    let source = db
        .source()
        .expect("Db must keep the wrapped rusqlite error as its source");
    assert!(
        matches!(
            source.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::QueryReturnedNoRows)
        ),
        "Db source must be the original rusqlite error, got {source:?}"
    );
    assert!(
        PurchasingError::validation("supplier_id", "must not be empty")
            .source()
            .is_none(),
        "Validation is a leaf error and must claim no source"
    );
    assert!(
        PurchasingError::NotFound {
            entity: "purchase_order",
            id: "po-42".to_string(),
        }
        .source()
        .is_none(),
        "NotFound is a leaf error and must claim no source"
    );

    let owned = PurchasingError::validation(
        "received_qty",
        format!("exceeds ordered qty for {}", "po-42"),
    );
    assert!(
        matches!(
            owned,
            PurchasingError::Validation {
                field: "received_qty",
                ref message
            } if message == "exceeds ordered qty for po-42"
        ),
        "owned validation text must be carried verbatim"
    );
    let borrowed = PurchasingError::validation(
        "received_qty",
        std::borrow::Cow::Borrowed("must be positive"),
    );
    assert!(
        matches!(
            borrowed,
            PurchasingError::Validation { ref message, .. } if message == "must be positive"
        ),
        "borrowed validation text must be carried verbatim"
    );
}

/// The manifest capability list is pinned as strings above, but strings
/// alone do not prove what the kernel actually grants this module at
/// boot: `declare_from_manifest` parses each entry and registers it as
/// both required and granted, `load_all` refuses to load when a
/// requirement is ungranted, and the context handed to the module is
/// scoped to exactly that set. Pin the whole path for the shipped
/// manifest, mirroring the promotions stub: purchasing may read the
/// inventory levels a receipt will adjust and read/write its own
/// namespace, but it must never hold `write:inventory` (a receiving
/// module writing stock rows directly would bypass the stock ledger
/// and the single-transaction receipt invariant its promotion path
/// promises), the `purchasing:receive` *permission* must not leak
/// into the capability context, and none of the grant may bleed into
/// the inventory module's own context.
#[test]
fn manifest_capabilities_grant_exactly_the_declared_context() {
    use foundation::contracts::ModuleContext as _;
    use platform_kernel::ModuleManifest;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");

    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(PurchasingModule::new()))
        .expect("register purchasing");
    kernel
        .declare_from_manifest(MODULE_ID, &manifest.capabilities)
        .expect("shipped manifest capabilities must declare cleanly");

    // Load verifies every declared requirement is granted before any
    // on_load runs, so a clean load/start proves the declared set is
    // satisfiable as shipped, not merely well-formed text.
    kernel
        .load_all()
        .expect("load_all with declared capabilities");
    kernel
        .start_all()
        .expect("start_all with declared capabilities");

    let ctx = kernel.context_for(MODULE_ID);
    assert_eq!(
        ctx.granted_capabilities(),
        ["read:inventory", "read:purchasing", "write:purchasing"],
        "kernel must grant exactly the manifest capability set"
    );
    assert!(ctx.has_capability("read:inventory"));
    assert!(
        !ctx.has_capability("write:inventory"),
        "purchasing must never hold a write grant over inventory"
    );
    assert!(
        !ctx.has_capability("purchasing:receive"),
        "manifest permissions are not capabilities and must not be granted as such"
    );
    assert!(!ctx.has_capability("read:sales"));

    let inventory_ctx = kernel.context_for("inventory");
    assert!(
        inventory_ctx.granted_capabilities().is_empty(),
        "purchasing grant must not bleed into the inventory context"
    );

    kernel.stop_all().expect("stop_all");
}

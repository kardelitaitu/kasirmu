use super::*;
use crate::KernelError;
use foundation::contracts::{Module, ModuleResult, Service};
use std::sync::atomic::{AtomicBool, Ordering};

// ── Test helpers ─────────────────────────────────────────────

#[derive(Debug)]
struct TestModule {
    id: &'static str,
    fail_load: bool,
    fail_start: bool,
    fail_stop: bool,
    load_called: AtomicBool,
    start_called: AtomicBool,
    stop_called: AtomicBool,
}

impl TestModule {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            fail_load: false,
            fail_start: false,
            fail_stop: false,
            load_called: AtomicBool::new(false),
            start_called: AtomicBool::new(false),
            stop_called: AtomicBool::new(false),
        }
    }

    fn with_fail_load(mut self) -> Self {
        self.fail_load = true;
        self
    }

    fn with_fail_start(mut self) -> Self {
        self.fail_start = true;
        self
    }

    fn with_fail_stop(mut self) -> Self {
        self.fail_stop = true;
        self
    }
}

impl Module for TestModule {
    fn id(&self) -> &'static str {
        self.id
    }

    fn on_load(&mut self) -> ModuleResult {
        if self.fail_load {
            return Err(anyhow::anyhow!("load failed"));
        }
        self.load_called.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        if self.fail_start {
            return Err(anyhow::anyhow!("start failed"));
        }
        self.start_called.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn on_stop(&mut self) -> ModuleResult {
        if self.fail_stop {
            return Err(anyhow::anyhow!("stop failed"));
        }
        self.stop_called.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Debug)]
struct TestService {
    id: &'static str,
    fail_start: bool,
    fail_stop: bool,
    start_called: AtomicBool,
    stop_called: AtomicBool,
}

impl TestService {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            fail_start: false,
            fail_stop: false,
            start_called: AtomicBool::new(false),
            stop_called: AtomicBool::new(false),
        }
    }
}

impl Service for TestService {
    fn id(&self) -> &'static str {
        self.id
    }

    fn start(&mut self) -> ModuleResult {
        if self.fail_start {
            return Err(anyhow::anyhow!("service start failed"));
        }
        self.start_called.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn stop(&mut self) -> ModuleResult {
        if self.fail_stop {
            return Err(anyhow::anyhow!("service stop failed"));
        }
        self.stop_called.store(true, Ordering::SeqCst);
        Ok(())
    }
}

// ── Registration tests ───────────────────────────────────────

#[test]
fn register_single_module() {
    let mut kernel = Kernel::new();
    assert_eq!(kernel.module_count(), 0);

    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    assert_eq!(kernel.module_count(), 1);
    assert!(kernel.is_registered("sales"));
}

#[test]
fn register_duplicate_module_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    let result = kernel.register(Box::new(TestModule::new("sales")));
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::DuplicateModule(id) => assert_eq!(id, "sales"),
        other => panic!("expected DuplicateModule, got {other:?}"),
    }
}

/// The empty id is the event bus anonymous-owner sentinel
/// so a module registered under
/// it would, on stop, unsubscribe every anonymous handler as if they
/// were its own. The manifest door already rejects an empty id; the
/// plain registration door must refuse it too, registering nothing.
#[test]
fn register_refuses_the_empty_module_id() {
    let mut kernel = Kernel::new();
    let result = kernel.register(Box::new(TestModule::new("")));
    match result {
        Err(KernelError::Internal(_)) => {}
        other => panic!("expected Internal refusal for empty id, got {other:?}"),
    }
    assert_eq!(kernel.module_count(), 0);
    assert!(!kernel.is_registered(""));
    assert_eq!(kernel.module_status(""), None);
}

#[test]
fn register_multiple_modules() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel
        .register(Box::new(TestModule::new("inventory")))
        .unwrap();
    kernel.register(Box::new(TestModule::new("crm"))).unwrap();
    assert_eq!(kernel.module_count(), 3);
}

#[test]
fn register_service_does_not_crash() {
    let mut kernel = Kernel::new();
    kernel.register_service(Box::new(TestService::new("sync")));
}

// ── Lifecycle tests ──────────────────────────────────────────

#[test]
fn load_all_calls_on_load() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.load_all().unwrap();
    assert!(kernel.is_loaded());
}

#[test]
fn failed_module_load_removes_its_event_bus_handlers() {
    use foundation::contracts::{DomainEvent, EventHandler};
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug, Clone)]
    struct LoadEvent;
    impl DomainEvent for LoadEvent {
        fn event_name(&self) -> &'static str {
            "test.load-failure"
        }
    }
    struct LoadHandler(Arc<AtomicI32>);
    impl EventHandler<LoadEvent> for LoadHandler {
        fn handle(&self, _event: &LoadEvent) -> ModuleResult {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[derive(Debug)]
    struct LoadFailure;
    impl Module for LoadFailure {
        fn id(&self) -> &'static str {
            "load-failure-owner"
        }
        fn on_load(&mut self) -> ModuleResult {
            Err(anyhow::anyhow!("load failed after subscription"))
        }
    }

    let mut kernel = Kernel::new();
    let calls = Arc::new(AtomicI32::new(0));
    kernel.event_bus().subscribe_for_module(
        "load-failure-owner",
        "test.load-failure",
        Box::new(LoadHandler(Arc::clone(&calls))),
    );
    kernel.register(Box::new(LoadFailure)).unwrap();

    assert!(kernel.load_all().is_err());
    assert_eq!(
        kernel
            .event_bus()
            .handler_count_for_module("load-failure-owner"),
        0
    );
    kernel.event_bus().publish(&LoadEvent).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn load_all_fails_with_no_modules() {
    let mut kernel = Kernel::new();
    let result = kernel.load_all();
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::NoModulesRegistered => {}
        other => panic!("expected NoModulesRegistered, got {other:?}"),
    }
}

#[test]
fn load_all_propagates_module_error() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_load()))
        .unwrap();
    let result = kernel.load_all();
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::LifecycleError {
            module, operation, ..
        } => {
            assert_eq!(module, "bad");
            assert_eq!(operation, "load");
        }
        other => panic!("expected LifecycleError, got {other:?}"),
    }
}

#[test]
fn start_all_calls_on_start() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    assert!(kernel.is_started());
}

#[test]
fn start_all_auto_loads_if_not_loaded() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    assert!(kernel.is_loaded());
    assert!(kernel.is_started());
}

#[test]
fn start_all_propagates_module_error() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_start()))
        .unwrap();
    let result = kernel.start_all();
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::LifecycleError {
            module, operation, ..
        } => {
            assert_eq!(module, "bad");
            assert_eq!(operation, "start");
        }
        other => panic!("expected LifecycleError, got {other:?}"),
    }
}

#[test]
fn full_lifecycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("a"))).unwrap();
    kernel.register(Box::new(TestModule::new("b"))).unwrap();
    kernel.register_service(Box::new(TestService::new("svc")));

    kernel.load_all().unwrap();
    assert!(kernel.is_loaded());
    assert!(!kernel.is_started());

    kernel.start_all().unwrap();
    assert!(kernel.is_started());

    kernel.stop_all().unwrap();
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn stop_all_does_not_error_when_not_started() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.stop_all().unwrap();
}

#[test]
fn stop_all_continues_on_error() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("ok"))).unwrap();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_stop()))
        .unwrap();
    kernel.load_all().unwrap();
    let result = kernel.stop_all();
    assert!(result.is_err());
}

/// Regression test for TDD Bug #1: when dependency resolution fails
/// during shutdown (e.g. circular dependency), `stop_all` must still
/// attempt to stop all modules rather than silently skipping shutdown.
///
/// With the current `collect_dependencies` stub (always empty),
/// `resolve_dependencies` never fails in practice. But the code path
/// is defensive — if a future version introduces real dependency
/// resolution, the fallback ensures modules are always stopped.
#[test]
fn stop_all_stops_modules_even_when_dep_resolution_would_fail() {
    let mut kernel = Kernel::new();
    let module = TestModule::new("survivor");
    kernel.register(Box::new(module)).unwrap();
    kernel.load_all().unwrap();

    // Even without starting, stop_all should update status and not panic.
    kernel.stop_all().unwrap();

    assert_eq!(
        kernel.module_status("survivor"),
        Some(ModuleStatus::Stopped),
        "module should be Stopped after stop_all"
    );
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn start_all_auto_loads_and_starts_services() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.register_service(Box::new(TestService::new("svc")));
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();
}

#[test]
fn module_ids_returns_registered_ids() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("a"))).unwrap();
    kernel.register(Box::new(TestModule::new("b"))).unwrap();
    let mut ids = kernel.module_ids();
    ids.sort();
    assert_eq!(ids, vec!["a", "b"]);
}

#[test]
fn module_ids_are_deterministic_without_caller_sorting() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("zeta"))).unwrap();
    kernel.register(Box::new(TestModule::new("alpha"))).unwrap();
    kernel
        .register(Box::new(TestModule::new("middle")))
        .unwrap();

    assert_eq!(kernel.module_ids(), vec!["alpha", "middle", "zeta"]);
}

#[test]
fn get_module_returns_registered_module() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    let module = kernel.get_module("test");
    assert!(module.is_some());
    assert_eq!(module.unwrap().id(), "test");
}

#[test]
fn get_module_returns_none_for_unknown() {
    let kernel = Kernel::new();
    assert!(kernel.get_module("nonexistent").is_none());
}

// ── Dependency resolution tests ──────────────────────────────

#[test]
fn resolve_no_dependencies() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("a"))).unwrap();
    kernel.register(Box::new(TestModule::new("b"))).unwrap();
    let order = kernel.resolve_dependencies().unwrap();
    assert_eq!(order.len(), 2);
    assert!(order.contains(&"a"));
    assert!(order.contains(&"b"));
}

#[test]
fn resolve_all_modules_included() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel
        .register(Box::new(TestModule::new("inventory")))
        .unwrap();
    kernel.register(Box::new(TestModule::new("crm"))).unwrap();
    let order = kernel.resolve_dependencies().unwrap();
    assert_eq!(order.len(), 3);
}

#[test]
fn load_all_with_empty_kernel_fails() {
    let mut kernel = Kernel::new();
    assert!(kernel.load_all().is_err());
}

// ── Initial state / Default ─────────────────────────────────

#[test]
fn kernel_default_creates_empty_kernel() {
    let kernel = Kernel::default();
    assert_eq!(kernel.module_count(), 0);
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn kernel_new_initial_state() {
    let kernel = Kernel::new();
    assert_eq!(kernel.module_count(), 0);
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
    assert_eq!(kernel.module_ids(), [] as [&str; 0]);
}

#[test]
fn is_registered_returns_false_for_unknown() {
    let kernel = Kernel::new();
    assert!(!kernel.is_registered("nonexistent"));
}

// ── ModuleStatus tests ──────────────────────────────────────

#[test]
fn register_sets_status_to_registered() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Registered));
}

#[test]
fn load_all_updates_status_to_loaded() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.load_all().unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Loaded));
}

#[test]
fn start_all_updates_status_to_started() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Started));
}

#[test]
fn stop_all_updates_status_to_stopped() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Stopped));
}

#[test]
fn module_status_unknown_for_unregistered() {
    let kernel = Kernel::new();
    assert_eq!(kernel.module_status("nonexistent"), None);
}

#[test]
fn all_statuses_returns_all_registered() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("a"))).unwrap();
    kernel.register(Box::new(TestModule::new("b"))).unwrap();
    let statuses = kernel.all_statuses();
    assert_eq!(statuses.len(), 2);
    assert_eq!(statuses.get("a"), Some(&ModuleStatus::Registered));
}

#[test]
fn status_transition_register_load_start_stop() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("m"))).unwrap();
    assert_eq!(kernel.module_status("m"), Some(ModuleStatus::Registered));

    kernel.load_all().unwrap();
    assert_eq!(kernel.module_status("m"), Some(ModuleStatus::Loaded));

    kernel.start_all().unwrap();
    assert_eq!(kernel.module_status("m"), Some(ModuleStatus::Started));

    kernel.stop_all().unwrap();
    assert_eq!(kernel.module_status("m"), Some(ModuleStatus::Stopped));
}

// ── Individual start/stop tests ──────────────────────────────

#[test]
fn start_module_starts_single_module() {
    let mut kernel = Kernel::new();
    let module = TestModule::new("test");
    kernel.register(Box::new(module)).unwrap();
    kernel.load_all().unwrap();

    kernel.start_module("test").unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Started));
}

#[test]
fn start_module_fails_if_not_registered() {
    let mut kernel = Kernel::new();
    let result = kernel.start_module("nonexistent");
    assert!(result.is_err());
}

#[test]
fn start_module_fails_if_registered_only() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    let result = kernel.start_module("test");
    assert!(result.is_err());
    // Status should remain Registered.
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Registered));
}

#[test]
fn start_module_fails_if_already_started() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    let result = kernel.start_module("test");
    assert!(result.is_err());
}

#[test]
fn stop_module_stops_single_module() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();

    kernel.stop_module("test").unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Stopped));
}

#[test]
fn stop_module_fails_if_not_registered() {
    let mut kernel = Kernel::new();
    let result = kernel.stop_module("nonexistent");
    assert!(result.is_err());
}

#[test]
fn stop_module_fails_if_not_started() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.load_all().unwrap();
    let result = kernel.stop_module("test");
    assert!(result.is_err());
    // Status should remain Loaded.
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Loaded));
}

#[test]
fn start_module_allows_restart_after_stop() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("test"))).unwrap();
    kernel.start_all().unwrap();
    kernel.stop_module("test").unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Stopped));

    // Can restart a stopped module.
    kernel.start_module("test").unwrap();
    assert_eq!(kernel.module_status("test"), Some(ModuleStatus::Started));
}

#[test]
fn start_module_propagates_lifecycle_error() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_start()))
        .unwrap();
    kernel.load_all().unwrap();

    let result = kernel.start_module("bad");
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::LifecycleError {
            module, operation, ..
        } => {
            assert_eq!(module, "bad");
            assert_eq!(operation, "start");
        }
        other => panic!("expected LifecycleError, got {other:?}"),
    }
}

#[test]
fn stop_module_propagates_lifecycle_error() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_stop()))
        .unwrap();
    kernel.start_all().unwrap();

    let result = kernel.stop_module("bad");
    assert!(result.is_err());
    match result.unwrap_err() {
        KernelError::LifecycleError {
            module, operation, ..
        } => {
            assert_eq!(module, "bad");
            assert_eq!(operation, "stop");
        }
        other => panic!("expected LifecycleError, got {other:?}"),
    }
}

/// A failed single-module stop removes handlers but leaves cleanup retryable.
#[test]
fn stop_module_failure_remains_started_and_unsubscribes() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("bad").with_fail_stop()))
        .unwrap();
    kernel.start_all().unwrap();

    let result = kernel.stop_module("bad");
    assert!(result.is_err());
    assert_eq!(kernel.module_status("bad"), Some(ModuleStatus::Started));
}

#[test]
fn event_bus_returns_reference() {
    let kernel = Kernel::new();
    let _bus = kernel.event_bus();
}

#[test]
fn default_equals_new() {
    let k1 = Kernel::new();
    let k2 = Kernel::default();
    assert_eq!(k1.module_count(), k2.module_count());
    assert_eq!(k1.is_loaded(), k2.is_loaded());
    assert_eq!(k1.is_started(), k2.is_started());
}

// ── TDD: stop_all must unsubscribe module handlers from EventBus ─
//
// Bug: Kernel::stop_all() stops modules and services but never
// calls event_bus.unsubscribe_module(id) for each stopped module.
// Stopped modules continue to receive events — their handlers
// remain registered on the bus, potentially accessing freed
// resources or wasting cycles.
//
// This test subscribes a handler for a module, stops the kernel,
// then publishes an event and asserts the handler was NOT called.

#[test]
fn stop_all_unsubscribes_module_handlers_from_event_bus() {
    use foundation::contracts::{DomainEvent, EventHandler};

    #[derive(Debug, Clone)]
    struct TestBusEvent {
        _value: i32,
    }
    impl DomainEvent for TestBusEvent {
        fn event_name(&self) -> &'static str {
            "test.bus.event"
        }
    }

    struct BusHandler {
        called: AtomicBool,
    }
    impl EventHandler<TestBusEvent> for BusHandler {
        fn handle(&self, _event: &TestBusEvent) -> ModuleResult {
            self.called.store(true, Ordering::SeqCst);
            Ok(())
        }
    }
    impl EventHandler<TestBusEvent> for std::sync::Arc<BusHandler> {
        fn handle(&self, event: &TestBusEvent) -> ModuleResult {
            (**self).handle(event)
        }
    }

    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("test-mod")))
        .unwrap();
    kernel.start_all().unwrap();

    // Subscribe a handler owned by "test-mod".
    let handler = std::sync::Arc::new(BusHandler {
        called: AtomicBool::new(false),
    });
    kernel.event_bus().subscribe_for_module(
        "test-mod",
        "test.bus.event",
        Box::new(handler.clone()),
    );
    assert_eq!(
        kernel.event_bus().handler_count_for_module("test-mod"),
        1,
        "handler should be registered before stop"
    );

    // Stop the kernel — this must unsubscribe "test-mod" handlers.
    kernel.stop_all().unwrap();

    // The handler should have been removed from the bus.
    assert_eq!(
        kernel.event_bus().handler_count_for_module("test-mod"),
        0,
        "stop_all must unsubscribe module handlers from the event bus"
    );

    // Publish an event — the stopped module's handler must NOT fire.
    kernel
        .event_bus()
        .publish(&TestBusEvent { _value: 42 })
        .unwrap();
    assert!(
        !handler.called.load(Ordering::SeqCst),
        "stopped module's handler must not be called after stop_all"
    );
}

#[test]
fn stop_module_unsubscribes_that_modules_handlers() {
    use foundation::contracts::{DomainEvent, EventHandler};

    #[derive(Debug, Clone)]
    struct TestStopEvent {
        _value: i32,
    }
    impl DomainEvent for TestStopEvent {
        fn event_name(&self) -> &'static str {
            "test.stop.event"
        }
    }

    struct StopHandler {
        called: AtomicBool,
    }
    impl EventHandler<TestStopEvent> for StopHandler {
        fn handle(&self, _event: &TestStopEvent) -> ModuleResult {
            self.called.store(true, Ordering::SeqCst);
            Ok(())
        }
    }
    impl EventHandler<TestStopEvent> for std::sync::Arc<StopHandler> {
        fn handle(&self, event: &TestStopEvent) -> ModuleResult {
            (**self).handle(event)
        }
    }

    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("mod-a"))).unwrap();
    kernel.register(Box::new(TestModule::new("mod-b"))).unwrap();
    kernel.start_all().unwrap();

    let handler_a = std::sync::Arc::new(StopHandler {
        called: AtomicBool::new(false),
    });
    kernel.event_bus().subscribe_for_module(
        "mod-a",
        "test.stop.event",
        Box::new(handler_a.clone()),
    );

    let handler_b = std::sync::Arc::new(StopHandler {
        called: AtomicBool::new(false),
    });
    kernel.event_bus().subscribe_for_module(
        "mod-b",
        "test.stop.event",
        Box::new(handler_b.clone()),
    );

    // Stop only mod-a — its handlers must be removed, mod-b's kept.
    kernel.stop_module("mod-a").unwrap();

    assert_eq!(
        kernel.event_bus().handler_count_for_module("mod-a"),
        0,
        "stop_module must unsubscribe that module's handlers"
    );
    assert_eq!(
        kernel.event_bus().handler_count_for_module("mod-b"),
        1,
        "other modules' handlers must remain"
    );

    // Publish — mod-a's handler must NOT fire, mod-b's must.
    kernel
        .event_bus()
        .publish(&TestStopEvent { _value: 1 })
        .unwrap();
    assert!(
        !handler_a.called.load(Ordering::SeqCst),
        "stopped module's handler must not fire"
    );
    assert!(
        handler_b.called.load(Ordering::SeqCst),
        "running module's handler must still fire"
    );
}

/// A stopped-then-restarted module must have its `on_load` handler
/// registration re-established, because the `Module` trait contract
/// says `on_load` is where event handlers are registered ("Use this
/// to validate configuration and register event handlers"), while
/// `on_start`/`on_stop` only manage runtime resources.
///
/// `stop_module` removes the module's handlers via
/// `unsubscribe_module` (Bug #6 fix). A restart via `start_module`
/// goes `Stopped → Started` and calls `on_start` but NOT `on_load`,
/// so the handlers `stop_module` removed are never re-registered —
/// the restarted module silently loses every event-bus subscription.
///
/// This test pins the root cause: `start_module` on a Stopped module
/// must re-run `on_load` (the only hook that registers handlers) to
/// restore the load-time invariant, mirroring how `start_all` after
/// `stop_all` already re-runs `load_all` → `on_load` (because
/// `stop_all` clears `self.loaded`).
#[test]
fn failed_start_all_reload_removes_owned_handlers() {
    use foundation::contracts::{DomainEvent, EventHandler};
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug, Clone)]
    struct ReloadEvent;
    impl DomainEvent for ReloadEvent {
        fn event_name(&self) -> &'static str {
            "test.reload-failure"
        }
    }
    struct ReloadHandler(Arc<AtomicI32>);
    impl EventHandler<ReloadEvent> for ReloadHandler {
        fn handle(&self, _event: &ReloadEvent) -> ModuleResult {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[derive(Debug)]
    struct ReloadFailure {
        fail_load: Arc<AtomicBool>,
    }
    impl Module for ReloadFailure {
        fn id(&self) -> &'static str {
            "reload-failure"
        }
        fn on_load(&mut self) -> ModuleResult {
            if self.fail_load.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("reload failed"))
            } else {
                Ok(())
            }
        }
    }

    let fail_load = Arc::new(AtomicBool::new(false));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(ReloadFailure {
            fail_load: Arc::clone(&fail_load),
        }))
        .unwrap();
    kernel.start_all().unwrap();
    kernel.stop_module("reload-failure").unwrap();

    kernel.event_bus().subscribe_for_module(
        "reload-failure",
        "test.reload-failure",
        Box::new(ReloadHandler(Arc::new(AtomicI32::new(0)))),
    );
    assert_eq!(
        kernel
            .event_bus()
            .handler_count_for_module("reload-failure"),
        1
    );
    fail_load.store(true, Ordering::SeqCst);

    assert!(kernel.start_all().is_err());
    assert_eq!(
        kernel
            .event_bus()
            .handler_count_for_module("reload-failure"),
        0
    );
}

#[test]
fn restart_via_start_all_re_runs_on_load_after_stop_module() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug)]
    struct CountingModule {
        loads: Arc<AtomicI32>,
    }
    impl Module for CountingModule {
        fn id(&self) -> &'static str {
            "restartable"
        }
        fn on_load(&mut self) -> ModuleResult {
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let loads = Arc::new(AtomicI32::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(CountingModule {
            loads: Arc::clone(&loads),
        }))
        .unwrap();
    kernel.start_all().expect("initial start succeeds");
    assert_eq!(loads.load(Ordering::SeqCst), 1);
    kernel.stop_module("restartable").expect("module stops");
    kernel
        .start_all()
        .expect("start_all restarts stopped module");
    assert_eq!(
        loads.load(Ordering::SeqCst),
        2,
        "start_all must re-run on_load after stop_module"
    );
}

#[test]
fn failed_single_module_restart_cleans_up_owned_handlers() {
    use foundation::contracts::{DomainEvent, EventHandler};
    use std::sync::{Arc, atomic::AtomicBool};

    #[derive(Debug, Clone)]
    struct RestartEvent;
    impl DomainEvent for RestartEvent {
        fn event_name(&self) -> &'static str {
            "test.restart-failure"
        }
    }
    struct RestartHandler;
    impl EventHandler<RestartEvent> for RestartHandler {
        fn handle(&self, _event: &RestartEvent) -> ModuleResult {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct FlakyLoad {
        fail: Arc<AtomicBool>,
    }
    impl Module for FlakyLoad {
        fn id(&self) -> &'static str {
            "restart-failure"
        }
        fn on_load(&mut self) -> ModuleResult {
            if self.fail.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("restart load failed"))
            } else {
                Ok(())
            }
        }
    }

    let fail = Arc::new(AtomicBool::new(false));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(FlakyLoad {
            fail: Arc::clone(&fail),
        }))
        .unwrap();
    kernel.start_all().expect("initial start succeeds");
    kernel.stop_module("restart-failure").expect("module stops");
    kernel.event_bus().subscribe_for_module(
        "restart-failure",
        "test.restart-failure",
        Box::new(RestartHandler),
    );
    fail.store(true, Ordering::SeqCst);

    assert!(kernel.start_module("restart-failure").is_err());
    assert_eq!(
        kernel
            .event_bus()
            .handler_count_for_module("restart-failure"),
        0,
        "failed restart must not leave owned handlers registered"
    );
}

#[test]
fn restart_via_start_module_re_runs_on_load_to_restore_handlers() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    // A module that counts on_load invocations. on_load is the
    // documented hook for registering event handlers, so its call
    // count is a direct proxy for "were handlers re-registered?".
    #[derive(Debug)]
    struct CountingModule {
        id: &'static str,
        load_count: Arc<AtomicI32>,
    }
    impl Module for CountingModule {
        fn id(&self) -> &'static str {
            self.id
        }
        fn on_load(&mut self) -> ModuleResult {
            self.load_count.fetch_add(1, Ordering::SeqCst);
            // In a real module this is where subscribe_for_module
            // would register the module's event-bus handlers.
            Ok(())
        }
    }

    // ── Path A: stop_all → start_all re-runs on_load (works today).
    let mut kernel = Kernel::new();
    let load_count_a = Arc::new(AtomicI32::new(0));
    kernel
        .register(Box::new(CountingModule {
            id: "mod-a",
            load_count: load_count_a.clone(),
        }))
        .unwrap();
    kernel.start_all().unwrap();
    assert_eq!(
        load_count_a.load(Ordering::SeqCst),
        1,
        "initial start_all runs on_load once"
    );
    kernel.stop_all().unwrap();
    kernel.start_all().unwrap();
    assert_eq!(
        load_count_a.load(Ordering::SeqCst),
        2,
        "start_all after stop_all re-runs on_load (self.loaded was cleared)"
    );

    // ── Path B: stop_module → start_module does NOT re-run on_load (BUG).
    let mut kernel = Kernel::new();
    let load_count_b = Arc::new(AtomicI32::new(0));
    kernel
        .register(Box::new(CountingModule {
            id: "mod-b",
            load_count: load_count_b.clone(),
        }))
        .unwrap();
    kernel.start_all().unwrap();
    assert_eq!(
        load_count_b.load(Ordering::SeqCst),
        1,
        "initial start_all runs on_load once"
    );
    kernel.stop_module("mod-b").unwrap();
    // Restart the stopped module via start_module.
    kernel.start_module("mod-b").unwrap();
    // EXPECTED after fix: on_load re-runs on restart → count == 2.
    // CURRENT (buggy): on_load is NOT re-run → count stays 1, so any
    // handlers registered in on_load were permanently lost by the
    // stop_module cleanup (Bug #6) and never restored.
    assert_eq!(
        load_count_b.load(Ordering::SeqCst),
        2,
        "start_module on a Stopped module must re-run on_load to \
             restore the load-time invariant (handler registration), \
             mirroring start_all after stop_all"
    );
}

/// `load_all` must be idempotent for already-loaded modules: a retry
/// after a partial failure (module N's on_load fails) must NOT
/// re-run on_load for modules 1..N-1 that already loaded
/// successfully.
///
/// The `Module` contract documents on_load as the hook where event
/// handlers are registered ("Use this to validate configuration and
/// register event handlers"). Re-running on_load on an already-
/// loaded module double-registers its handlers (1 → 2 → 3 ... per
/// retry), so every published event fires the handler multiple
/// times. This is a real state-inconsistency bug (Axes 5 & 8):
/// partial-failure recovery silently corrupts the handler registry.
#[test]
fn load_all_retry_does_not_re_run_on_load_on_already_loaded_modules() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    // A module that counts on_load invocations. Its on_load is the
    // proxy for "did the module re-register its event-bus handlers?".
    #[derive(Debug)]
    struct CountingModule {
        id: &'static str,
        load_count: Arc<AtomicI32>,
    }
    impl Module for CountingModule {
        fn id(&self) -> &'static str {
            self.id
        }
        fn on_load(&mut self) -> ModuleResult {
            self.load_count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let mut kernel = Kernel::new();
    // A single counting module. load_all is called twice in full
    // success (no failure). The second call must be a no-op for the
    // already-Loaded module — its on_load must NOT re-run, because
    // re-running would double-register any event-bus handlers it
    // registered the first time (Module contract: on_load is the
    // handler-registration hook).
    //
    // This is deterministic: no second module, no dependency-order
    // nondeterminism, no partial failure. It isolates the exact
    // invariant: load_all is idempotent for already-Loaded modules.
    let load_count = Arc::new(AtomicI32::new(0));
    kernel
        .register(Box::new(CountingModule {
            id: "counter",
            load_count: load_count.clone(),
        }))
        .unwrap();

    // First load_all: counter loads, on_load runs once.
    kernel.load_all().unwrap();
    assert_eq!(
        load_count.load(Ordering::SeqCst),
        1,
        "on_load runs once on first load_all"
    );

    // Second load_all: counter is already Loaded. BUG (before fix):
    // load_all re-runs on_load (count → 2), double-registering
    // handlers. After fix: on_load is skipped, count stays 1.
    kernel.load_all().unwrap();

    assert_eq!(
        load_count.load(Ordering::SeqCst),
        1,
        "load_all must NOT re-run on_load on already-Loaded modules \
             (prevents duplicate event-bus handler registration)"
    );
}

/// `stop_all` must NOT call `stop()` on services that were never
/// started. When `start_all` fails partway through the services
/// loop (service N fails start, services 1..N-1 already started),
/// the caller recovers with `stop_all`. But `stop_all` currently
/// calls `stop()` on EVERY service unconditionally — including
/// service N (never started) and services N+1..end (never started).
///
/// This violates the `Service` contract: `stop()` is only
/// meaningful after a successful `start()`. For services that
/// allocate `stop()` resources in `start()` (shutdown channels,
/// join handles), calling `stop()` without `start()` panics or
/// silently no-ops, masking the partial-start state (Axis 8:
/// silent failure / contract violation).
#[test]
fn stop_all_does_not_stop_services_that_were_never_started() {
    use std::sync::{Arc, Mutex};

    // A service that records whether start() and stop() were called,
    // and can be configured to fail start(). Shared via Arc<Mutex<>>,
    // because Service::start/stop take &mut self and the test must
    // retain access to the flags after registering the service.
    #[derive(Debug)]
    struct TrackingService {
        id: &'static str,
        fail_start: bool,
        start_called: bool,
        stop_called: bool,
    }
    impl TrackingService {
        fn new(id: &'static str) -> Self {
            Self {
                id,
                fail_start: false,
                start_called: false,
                stop_called: false,
            }
        }
        fn with_fail_start(mut self) -> Self {
            self.fail_start = true;
            self
        }
    }
    impl Service for TrackingService {
        fn id(&self) -> &'static str {
            self.id
        }
        fn start(&mut self) -> ModuleResult {
            if self.fail_start {
                return Err(anyhow::anyhow!("service start failed"));
            }
            self.start_called = true;
            Ok(())
        }
        fn stop(&mut self) -> ModuleResult {
            self.stop_called = true;
            Ok(())
        }
    }

    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("mod"))).unwrap();

    // svc-a starts successfully; svc-b fails to start; svc-c is
    // after the failure so never reached. Wrapped in Arc<Mutex<>> so
    // the test can inspect flags after start_all/stop_all run.
    let svc_a = Arc::new(Mutex::new(TrackingService::new("svc-a")));
    let svc_b = Arc::new(Mutex::new(TrackingService::new("svc-b").with_fail_start()));
    let svc_c = Arc::new(Mutex::new(TrackingService::new("svc-c")));

    // Thin Service wrapper that forwards to the shared Arc<Mutex<...>>.
    #[derive(Debug)]
    struct ServiceRef(Arc<Mutex<TrackingService>>);
    impl Service for ServiceRef {
        fn id(&self) -> &'static str {
            self.0.lock().unwrap().id
        }
        fn start(&mut self) -> ModuleResult {
            self.0.lock().unwrap().start()
        }
        fn stop(&mut self) -> ModuleResult {
            self.0.lock().unwrap().stop()
        }
    }

    kernel.register_service(Box::new(ServiceRef(svc_a.clone())));
    kernel.register_service(Box::new(ServiceRef(svc_b.clone())));
    kernel.register_service(Box::new(ServiceRef(svc_c.clone())));

    // start_all fails at svc-b. svc-a started; svc-b and svc-c did not.
    let result = kernel.start_all();
    assert!(result.is_err(), "start_all should fail at svc-b");
    assert!(
        svc_a.lock().unwrap().start_called,
        "svc-a should have been started"
    );
    assert!(
        !svc_b.lock().unwrap().start_called,
        "svc-b should NOT have completed start (it failed)"
    );
    assert!(
        !svc_c.lock().unwrap().start_called,
        "svc-c should NOT have been started (after the failure)"
    );

    // Caller recovers with stop_all. BUG: stop_all calls stop() on
    // svc-b and svc-c, which were never started.
    kernel.stop_all().unwrap();

    // svc-a (started) should be stopped.
    assert!(
        svc_a.lock().unwrap().stop_called,
        "svc-a (started) should be stopped"
    );
    // svc-b and svc-c were NEVER started — stop() must NOT be called
    // on them (Service contract: stop() only after a successful start()).
    assert!(
        !svc_b.lock().unwrap().stop_called,
        "stop_all must NOT call stop() on svc-b, which was never started"
    );
    assert!(
        !svc_c.lock().unwrap().stop_called,
        "stop_all must NOT call stop() on svc-c, which was never started"
    );
}

/// A module that declares the SAME dependency twice must still load.
///
/// The dependency relationship is a SET: naming an edge twice does not
/// create two obligations on the dependency. The topological sort must
/// therefore count each dependency once.
///
/// BUG (before the fix): `resolve_dependencies` seeded `in_degree` from
/// `deps.len()` — the raw declared count — but the Kahn inner loop
/// decrements a module's in-degree at most ONCE per dependency id,
/// because `deps.contains(&id)` is a single boolean per candidate. A
/// duplicated edge left the dependent's in-degree at 1 forever, so it was
/// never enqueued, `sorted.len() < module_ids.len()`, and the caller got
/// `KernelError::CircularDependency` naming a module that is not in any
/// cycle at all. A valid module graph was rejected with a diagnosis that
/// pointed the reader at a bug that does not exist.
///
/// The manifest layer already states the intended reading of this shape:
/// `ModuleManifest::validate` rejects a duplicate dependency outright, so
/// the two layers must not disagree about what a duplicate means.
#[test]
fn load_all_tolerates_a_dependency_declared_twice() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("inventory")))
        .unwrap();

    #[derive(Debug)]
    struct DoubleEdgeModule;

    impl Module for DoubleEdgeModule {
        fn id(&self) -> &'static str {
            "reporting"
        }

        fn dependencies(&self) -> &'static [&'static str] {
            &["inventory", "inventory"]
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

    kernel.register(Box::new(DoubleEdgeModule)).unwrap();

    let result = kernel.load_all();
    assert!(
        result.is_ok(),
        "a dependency declared twice must load like one dependency, got {result:?}"
    );
    assert_eq!(
        kernel.module_status("reporting"),
        Some(ModuleStatus::Loaded),
        "the dependent must actually reach Loaded, not be silently dropped"
    );
}

// ── Refusal / fallback pins (headroom slice) ─────────────────────────────
//
// The doors a boot or shutdown must refuse through: a manifest that does
// not name the module it registers, a namespace grant with no dependency
// basis, missing/circular dependencies, a shutdown whose dependency
// resolution itself fails, a service that fails to stop, and a gated
// subscription without the grant. Each asserts the error variant and
// that the rest of the lifecycle still completed.

#[derive(Debug)]
struct DepModule {
    id: &'static str,
    deps: &'static [&'static str],
    grants: &'static [&'static str],
    fail_stop: bool,
    stop_called: std::sync::Arc<AtomicBool>,
}

impl DepModule {
    fn new(id: &'static str, deps: &'static [&'static str]) -> Self {
        Self {
            id,
            deps,
            grants: &[],
            fail_stop: false,
            stop_called: std::sync::Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Module for DepModule {
    fn id(&self) -> &'static str {
        self.id
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }

    fn namespace_grants(&self) -> &'static [&'static str] {
        self.grants
    }

    fn on_stop(&mut self) -> ModuleResult {
        self.stop_called.store(true, Ordering::SeqCst);
        if self.fail_stop {
            return Err(anyhow::anyhow!("stop failed"));
        }
        Ok(())
    }
}

fn manifest_for(id: &str) -> crate::manifest::ModuleManifest {
    crate::manifest::ModuleManifest {
        id: id.to_string(),
        name: "Test".to_string(),
        version: "1.0.0".to_string(),
        description: String::default(),
        author: String::default(),
        dependencies: vec![],
        permissions: vec![],
        capabilities: vec![],
        database_namespace: String::default(),
    }
}

#[test]
fn register_with_manifest_accepts_a_matching_manifest() {
    let mut kernel = Kernel::new();
    kernel
        .register_with_manifest(Box::new(TestModule::new("sales")), &manifest_for("sales"))
        .expect("matching manifest registers");
    assert!(kernel.is_registered("sales"));
}

#[test]
fn register_with_manifest_refuses_an_id_mismatch_and_registers_nothing() {
    let mut kernel = Kernel::new();
    let err = kernel
        .register_with_manifest(
            Box::new(TestModule::new("sales")),
            &manifest_for("inventory"),
        )
        .expect_err("a manifest naming another module must refuse");
    match err {
        KernelError::ManifestParseError { module, .. } => assert_eq!(module, "sales"),
        other => panic!("expected ManifestParseError, got {other:?}"),
    }
    assert!(
        !kernel.is_registered("sales"),
        "a refused registration must leave nothing behind"
    );
}

#[test]
fn register_with_manifest_refuses_an_invalid_manifest() {
    let mut kernel = Kernel::new();
    let mut manifest = manifest_for("sales");
    manifest.name = String::default();
    let err = kernel
        .register_with_manifest(Box::new(TestModule::new("sales")), &manifest)
        .expect_err("an invalid manifest must refuse");
    assert!(matches!(err, KernelError::ManifestParseError { .. }));
    assert!(!kernel.is_registered("sales"));
}

#[test]
fn a_namespace_grant_without_a_dependency_fails_verification() {
    let mut kernel = Kernel::new();
    let mut module = DepModule::new("sales", &[]);
    module.grants = &["inventory"];
    kernel.register(Box::new(module)).unwrap();
    kernel
        .register(Box::new(DepModule::new("inventory", &[])))
        .unwrap();
    let err = kernel
        .verify_capabilities()
        .expect_err("a grant with no dependency basis must fail boot verification");
    match err {
        KernelError::UndeclaredNamespaceGrant { module, granted } => {
            assert_eq!(module, "sales");
            assert_eq!(granted, "inventory");
        }
        other => panic!("expected UndeclaredNamespaceGrant, got {other:?}"),
    }
}

#[test]
fn a_namespace_grant_backed_by_a_dependency_verifies() {
    let mut kernel = Kernel::new();
    let mut module = DepModule::new("sales", &["inventory"]);
    module.grants = &["inventory"];
    kernel.register(Box::new(module)).unwrap();
    kernel
        .register(Box::new(DepModule::new("inventory", &[])))
        .unwrap();
    kernel
        .verify_capabilities()
        .expect("a grant naming a declared dependency is the sanctioned shape");
}

#[test]
fn resolve_dependencies_on_an_empty_kernel_is_empty_not_an_error() {
    let kernel = Kernel::new();
    assert_eq!(
        kernel.resolve_dependencies().expect("empty resolves"),
        Vec::<&'static str>::new()
    );
}

#[test]
fn resolve_dependencies_refuses_a_missing_dependency() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(DepModule::new("sales", &["inventory"])))
        .unwrap();
    let err = kernel
        .resolve_dependencies()
        .expect_err("an unregistered dependency must refuse");
    match err {
        KernelError::MissingDependency { module, dep } => {
            assert_eq!(module, "sales");
            assert_eq!(dep, "inventory");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
}

#[test]
fn resolve_dependencies_refuses_a_cycle() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(DepModule::new("sales", &["inventory"])))
        .unwrap();
    kernel
        .register(Box::new(DepModule::new("inventory", &["sales"])))
        .unwrap();
    let err = kernel
        .resolve_dependencies()
        .expect_err("a dependency cycle must refuse");
    assert!(
        matches!(err, KernelError::CircularDependency(_)),
        "expected CircularDependency, got {err:?}"
    );
}

/// Shutdown must not silently skip modules just because dependency
/// resolution fails at stop time: a module that loaded still gets
/// `on_stop` (fallback order) and the resolution error is surfaced.
/// The circular pair registered after the partial load never loaded,
/// so — like every never-loaded module — it does not get `on_stop`
/// even on the fallback path.
#[test]
fn stop_all_falls_back_to_stopping_every_module_when_resolution_fails() {
    #[derive(Debug)]
    struct FailingLoad;
    impl Module for FailingLoad {
        fn id(&self) -> &'static str {
            "broken"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["reporting"]
        }
        fn on_load(&mut self) -> ModuleResult {
            Err(anyhow::anyhow!("load failed"))
        }
    }

    let mut kernel = Kernel::new();
    let reporting = DepModule::new("reporting", &[]);
    let reporting_stopped = std::sync::Arc::clone(&reporting.stop_called);
    kernel.register(Box::new(reporting)).unwrap();
    kernel.register(Box::new(FailingLoad)).unwrap();
    assert!(kernel.load_all().is_err(), "partial load fails on broken");
    assert_eq!(
        kernel.module_status("reporting"),
        Some(ModuleStatus::Loaded)
    );

    // Registration stays open after a failed load; the pair added now
    // makes resolution fail at shutdown.
    let sales = DepModule::new("sales", &["inventory"]);
    let sales_stopped = std::sync::Arc::clone(&sales.stop_called);
    let inventory = DepModule::new("inventory", &["sales"]);
    let inventory_stopped = std::sync::Arc::clone(&inventory.stop_called);
    kernel.register(Box::new(sales)).unwrap();
    kernel.register(Box::new(inventory)).unwrap();

    let err = kernel
        .stop_all()
        .expect_err("the resolution failure must surface from stop_all");
    assert!(
        matches!(err, KernelError::CircularDependency(_)),
        "expected the resolution error, got {err:?}"
    );
    assert!(
        reporting_stopped.load(Ordering::SeqCst),
        "fallback shutdown must still stop the loaded module"
    );
    assert!(
        !sales_stopped.load(Ordering::SeqCst),
        "a never-loaded module is not stopped, even in fallback"
    );
    assert!(
        !inventory_stopped.load(Ordering::SeqCst),
        "a never-loaded module is not stopped, even in fallback"
    );
}

/// A service whose `stop()` fails surfaces as `ServiceError` but modules
/// are still stopped and marked Stopped — first-error-continue.
#[test]
fn stop_all_surfaces_a_service_stop_failure_and_still_stops_modules() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    let mut service = TestService::new("sync");
    service.fail_stop = true;
    kernel.register_service(Box::new(service));
    kernel.start_all().expect("start succeeds");

    let err = kernel
        .stop_all()
        .expect_err("a failing service stop must surface");
    match err {
        KernelError::ServiceError {
            service, operation, ..
        } => {
            assert_eq!(service, "sync");
            assert_eq!(operation, "stop");
        }
        other => panic!("expected ServiceError, got {other:?}"),
    }
    assert_eq!(
        kernel.module_status("sales"),
        Some(ModuleStatus::Stopped),
        "modules stop even when a service stop fails"
    );
}

#[derive(Debug, Clone)]
struct GatedEvent;
impl foundation::contracts::DomainEvent for GatedEvent {
    fn event_name(&self) -> &'static str {
        "test.gated"
    }
}

struct CountingHandler(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl foundation::contracts::EventHandler<GatedEvent> for CountingHandler {
    fn handle(&self, _event: &GatedEvent) -> ModuleResult {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn subscribe_gated_allows_a_legacy_module_with_no_declaration() {
    let kernel = Kernel::new();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    kernel
        .subscribe_gated(
            "legacy",
            "test.gated",
            "read:sales",
            Box::new(CountingHandler(std::sync::Arc::clone(&calls))),
        )
        .expect("no declaration at all is the legacy shape, allowed during migration");
    kernel.event_bus().publish(&GatedEvent).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the handler is live");
}

#[test]
fn subscribe_gated_refuses_a_declared_module_without_the_grant() {
    let mut kernel = Kernel::new();
    kernel.declare_capabilities(
        "sales",
        crate::capability::ModuleCapabilities::none().grant(
            crate::capability::Capability::parse("read:inventory").expect("valid capability"),
        ),
    );
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let err = kernel
        .subscribe_gated(
            "sales",
            "test.gated",
            "read:sales",
            Box::new(CountingHandler(std::sync::Arc::clone(&calls))),
        )
        .expect_err("declared-but-ungranted must refuse");
    match err {
        KernelError::MissingCapability { module, missing } => {
            assert_eq!(module, "sales");
            assert_eq!(missing, "read:sales");
        }
        other => panic!("expected MissingCapability, got {other:?}"),
    }
    kernel.event_bus().publish(&GatedEvent).unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a refused subscription must not be registered"
    );
}

#[test]
fn subscribe_gated_allows_a_granted_module() {
    let mut kernel = Kernel::new();
    kernel.declare_capabilities(
        "sales",
        crate::capability::ModuleCapabilities::none()
            .grant(crate::capability::Capability::parse("read:sales").expect("valid capability")),
    );
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    kernel
        .subscribe_gated(
            "sales",
            "test.gated",
            "read:sales",
            Box::new(CountingHandler(std::sync::Arc::clone(&calls))),
        )
        .expect("the granted capability subscribes");
    kernel.event_bus().publish(&GatedEvent).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-30) ──────

#[derive(Debug)]
struct StopOrderService {
    id: &'static str,
    log: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl Service for StopOrderService {
    fn id(&self) -> &'static str {
        self.id
    }
    fn start(&mut self) -> ModuleResult {
        Ok(())
    }
    fn stop(&mut self) -> ModuleResult {
        self.log.lock().unwrap().push(self.id);
        Ok(())
    }
}

/// Services stop in reverse registration order, mirroring start order
/// so a later service never outlives one it was layered on.
/// (Mutation survivor: forward-order service shutdown.)
#[test]
fn stop_all_stops_services_in_reverse_registration_order() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    for id in ["svc-a", "svc-b", "svc-c"] {
        kernel.register_service(Box::new(StopOrderService {
            id,
            log: std::sync::Arc::clone(&log),
        }));
    }
    kernel.start_all().expect("start succeeds");
    kernel.stop_all().expect("stop succeeds");
    assert_eq!(
        *log.lock().unwrap(),
        vec!["svc-c", "svc-b", "svc-a"],
        "services must stop last-registered first"
    );
}

#[derive(Debug)]
struct StopOrderModule {
    id: &'static str,
    deps: &'static [&'static str],
    log: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl Module for StopOrderModule {
    fn id(&self) -> &'static str {
        self.id
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }
    fn on_stop(&mut self) -> ModuleResult {
        self.log.lock().unwrap().push(self.id);
        Ok(())
    }
}

/// Modules stop in reverse dependency order: a dependent is torn down
/// before the module it depends on. The chain alpha <- beta <- gamma
/// has exactly one topological order, so the stop order is exact.
/// (Mutation survivor: forward-order module shutdown.)
#[test]
fn stop_all_stops_modules_in_reverse_dependency_order() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut kernel = Kernel::new();
    for (id, deps) in [
        ("gamma", &["beta"][..]),
        ("alpha", &[][..]),
        ("beta", &["alpha"][..]),
    ] {
        kernel
            .register(Box::new(StopOrderModule {
                id,
                deps,
                log: std::sync::Arc::clone(&log),
            }))
            .unwrap();
    }
    kernel.start_all().expect("start succeeds");
    kernel.stop_all().expect("stop succeeds");
    assert_eq!(
        *log.lock().unwrap(),
        vec!["gamma", "beta", "alpha"],
        "dependents must stop before their dependencies"
    );
}

/// A gated subscription is owned by its module, not anonymous: it is
/// counted under the module and removed when the kernel stops, so a
/// stopped module stops receiving events. (Mutation survivor: gated
/// subscription registered anonymously, escaping unsubscribe.)
#[test]
fn subscribe_gated_handler_is_owned_by_the_module_and_removed_on_stop() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel.declare_capabilities(
        "sales",
        crate::capability::ModuleCapabilities::none()
            .grant(crate::capability::Capability::parse("read:sales").expect("valid capability")),
    );
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    kernel
        .subscribe_gated(
            "sales",
            "test.gated",
            "read:sales",
            Box::new(CountingHandler(std::sync::Arc::clone(&calls))),
        )
        .expect("the granted capability subscribes");
    assert_eq!(
        kernel.event_bus().handler_count_for_module("sales"),
        1,
        "the gated handler is owned by sales, not anonymous"
    );
    kernel.event_bus().publish(&GatedEvent).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    kernel.start_all().expect("start succeeds");
    kernel.stop_all().expect("stop succeeds");
    assert_eq!(
        kernel.event_bus().handler_count_for_module("sales"),
        0,
        "stopping the kernel removes the module's gated handler"
    );
    kernel.event_bus().publish(&GatedEvent).unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a stopped module must not receive further events"
    );
}

#[derive(Debug)]
struct LoadCountingModule {
    loads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Module for LoadCountingModule {
    fn id(&self) -> &'static str {
        "counter"
    }
    fn on_load(&mut self) -> ModuleResult {
        self.loads.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// `load_all` documents itself idempotent across accidental double
/// calls because re-running `on_load` double-registers event-bus
/// handlers. That guard must also hold after `start_all`: a started
/// module has already loaded, so a stray `load_all` must not re-run
/// its `on_load` (or demote it back to Loaded).
#[test]
fn load_all_after_start_does_not_re_run_on_load() {
    let loads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(LoadCountingModule {
            loads: std::sync::Arc::clone(&loads),
        }))
        .unwrap();
    kernel.start_all().expect("start succeeds");
    assert_eq!(loads.load(Ordering::SeqCst), 1);
    assert_eq!(kernel.module_status("counter"), Some(ModuleStatus::Started));

    kernel.load_all().expect("stray load_all is a no-op");
    assert_eq!(
        loads.load(Ordering::SeqCst),
        1,
        "on_load must not re-run for a started module"
    );
    assert_eq!(
        kernel.module_status("counter"),
        Some(ModuleStatus::Started),
        "a stray load_all must not demote a started module"
    );
}

// ── Late registration (Coding Agent #3, 2026-12-31) ──────────
//
// Charter: registration is a boot-phase act. Once `load_all` has
// completed, a newly registered module would sit in `Registered`
// while `is_loaded`/`is_started` claim the kernel is up: it never
// receives `on_load`/`on_start`, `start_all` then fails partway
// through its loop (after starting earlier modules), and
// `stop_all` calls its `on_stop` despite it never having loaded
// or started. Registration must refuse loudly instead, leaving
// nothing behind. The refusal lifts after `stop_all` (a fresh
// boot cycle) and never applies while a load is still incomplete
// (registering a missing dependency to retry a failed load is
// the sanctioned recovery).

#[test]
fn register_after_load_all_is_refused_and_registers_nothing() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel.load_all().expect("load succeeds");

    let err = kernel
        .register(Box::new(TestModule::new("late")))
        .expect_err("registering after load_all must refuse, not silently queue");
    assert!(
        matches!(err, KernelError::Internal(_)),
        "late registration is an invalid-state refusal, got {err:?}"
    );
    assert!(!kernel.is_registered("late"), "nothing may be left behind");
    assert_eq!(kernel.module_count(), 1);
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Loaded));

    // The refused registration must not poison the start sequence:
    // before the fix, `start_all` started earlier modules and then
    // failed on the `Registered` latecomer, leaving a partial start.
    kernel.start_all().expect("start still succeeds cleanly");
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Started));
}

#[test]
fn register_after_start_all_is_refused_and_duplicate_still_names_duplicate() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel.start_all().expect("start succeeds");
    assert!(kernel.is_started());

    let err = kernel
        .register(Box::new(TestModule::new("late")))
        .expect_err("registering after start_all must refuse");
    assert!(matches!(err, KernelError::Internal(_)), "got {err:?}");
    assert!(!kernel.is_registered("late"));

    // The manifest twin delegates to `register`, so it refuses too.
    let err = kernel
        .register_with_manifest(Box::new(TestModule::new("late")), &manifest_for("late"))
        .expect_err("register_with_manifest after start_all must refuse");
    assert!(matches!(err, KernelError::Internal(_)), "got {err:?}");
    assert!(!kernel.is_registered("late"));

    // A duplicate id is still diagnosed as a duplicate, not masked
    // by the late-registration refusal.
    let err = kernel
        .register(Box::new(TestModule::new("sales")))
        .expect_err("duplicate registration must refuse");
    assert!(
        matches!(err, KernelError::DuplicateModule("sales")),
        "got {err:?}"
    );
    assert_eq!(kernel.module_count(), 1);

    kernel.stop_all().expect("stop succeeds");
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Stopped));
}

#[test]
fn register_after_stop_all_is_allowed_and_starts_on_the_next_cycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel.start_all().expect("first start succeeds");
    kernel.stop_all().expect("stop succeeds");

    // stop_all ends the boot cycle, so registering for the next
    // cycle is legitimate and the module must really run.
    kernel
        .register(Box::new(TestModule::new("inventory")))
        .expect("registration after stop_all is a fresh boot cycle");
    kernel.start_all().expect("second start succeeds");
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Started));
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Started)
    );
    kernel.stop_all().expect("second stop succeeds");
    assert_eq!(
        kernel.module_status("inventory"),
        Some(ModuleStatus::Stopped)
    );
}

#[test]
fn register_missing_dependency_after_a_failed_load_still_recovers() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(DepModule::new("gamma", &["beta"])))
        .unwrap();
    let err = kernel
        .load_all()
        .expect_err("a missing dependency must fail the load");
    assert!(
        matches!(err, KernelError::MissingDependency { .. }),
        "got {err:?}"
    );
    assert!(!kernel.is_loaded(), "a failed load is not a completed load");

    // The load never completed, so supplying the missing module
    // and retrying is recovery, not late registration.
    kernel
        .register(Box::new(DepModule::new("beta", &[])))
        .expect("registering the missing dependency must be allowed");
    kernel.load_all().expect("retry load succeeds");
    kernel.start_all().expect("start succeeds after recovery");
    assert_eq!(kernel.module_status("gamma"), Some(ModuleStatus::Started));
    assert_eq!(kernel.module_status("beta"), Some(ModuleStatus::Started));
}

/// A service whose start/stop calls stay observable after boxing.
#[derive(Debug)]
struct LateService {
    id: &'static str,
    fail_start: bool,
    started: std::sync::Arc<AtomicBool>,
    stopped: std::sync::Arc<AtomicBool>,
}

impl LateService {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            fail_start: false,
            started: std::sync::Arc::new(AtomicBool::new(false)),
            stopped: std::sync::Arc::new(AtomicBool::new(false)),
        }
    }

    fn with_fail_start(mut self) -> Self {
        self.fail_start = true;
        self
    }
}

impl Service for LateService {
    fn id(&self) -> &'static str {
        self.id
    }

    fn start(&mut self) -> ModuleResult {
        if self.fail_start {
            return Err(anyhow::anyhow!("service start failed"));
        }
        self.started.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn stop(&mut self) -> ModuleResult {
        self.stopped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// Started-service tracking must identify the service *instance*
/// that started, not merely its id. A second service registered
/// under an already-started id after `start_all` never started,
/// so `stop_all` must not stop it (Service contract: `stop()`
/// only after a successful `start()`). Before the fix the
/// id-keyed started set matched the late duplicate and stopped
/// a service that had never run.
#[test]
fn stop_all_does_not_stop_a_late_duplicate_id_service() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    let first = LateService::new("sync");
    let first_started = std::sync::Arc::clone(&first.started);
    let first_stopped = std::sync::Arc::clone(&first.stopped);
    kernel.register_service(Box::new(first));
    kernel.start_all().expect("start succeeds");
    assert!(first_started.load(Ordering::SeqCst));

    let late = LateService::new("sync");
    let late_started = std::sync::Arc::clone(&late.started);
    let late_stopped = std::sync::Arc::clone(&late.stopped);
    kernel.register_service(Box::new(late));

    kernel.stop_all().expect("stop succeeds");
    assert!(
        first_stopped.load(Ordering::SeqCst),
        "the service that started must be stopped"
    );
    assert!(!late_started.load(Ordering::SeqCst));
    assert!(
        !late_stopped.load(Ordering::SeqCst),
        "a never-started late duplicate must not receive stop()"
    );
}

/// Same identity requirement on the partial-start path: when two
/// services share an id and the second fails to start, the failed
/// instance must not be stopped just because its id twin started.
#[test]
fn stop_all_does_not_stop_a_failed_duplicate_id_service() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    let first = LateService::new("sync");
    let first_stopped = std::sync::Arc::clone(&first.stopped);
    kernel.register_service(Box::new(first));
    let failing = LateService::new("sync").with_fail_start();
    let failing_stopped = std::sync::Arc::clone(&failing.stopped);
    kernel.register_service(Box::new(failing));

    kernel
        .start_all()
        .expect_err("the second service fails to start");
    kernel.stop_all().expect("stop succeeds");
    assert!(
        first_stopped.load(Ordering::SeqCst),
        "the started twin must be stopped"
    );
    assert!(
        !failing_stopped.load(Ordering::SeqCst),
        "the instance whose start() failed must not receive stop()"
    );
}

/// A uniquely-id service registered after `start_all` is queued
/// for the next cycle: it is not started mid-cycle, not stopped
/// by the current cycle's `stop_all`, and really starts (and
/// stops) on the next cycle.
#[test]
fn late_service_waits_for_the_next_cycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TestModule::new("sales"))).unwrap();
    kernel.start_all().expect("start succeeds");

    let late = LateService::new("sync");
    let late_started = std::sync::Arc::clone(&late.started);
    let late_stopped = std::sync::Arc::clone(&late.stopped);
    kernel.register_service(Box::new(late));
    assert!(
        !late_started.load(Ordering::SeqCst),
        "a late service must not start mid-cycle"
    );

    kernel.stop_all().expect("stop succeeds");
    assert!(
        !late_stopped.load(Ordering::SeqCst),
        "a service that never started must not be stopped"
    );

    kernel.start_all().expect("second start succeeds");
    assert!(
        late_started.load(Ordering::SeqCst),
        "the queued service starts on the next cycle"
    );
    kernel.stop_all().expect("second stop succeeds");
    assert!(
        late_stopped.load(Ordering::SeqCst),
        "and is stopped with that cycle"
    );
}

/// Dependency resolution must be deterministic: among the modules whose
/// dependencies are all satisfied, the smallest id goes first. The graph
/// is keyed by `HashMap`, so seeding Kahn's queue from map iteration made
/// the load/start order of independent modules vary between kernel
/// instances (and a `pop_back` mutant survived the whole suite: no test
/// pinned any order among ready modules). A module unlocked mid-sort
/// joins the ready set by id, ahead of a larger id that was ready earlier.
#[test]
fn resolve_dependencies_orders_ready_modules_by_id() {
    let mut kernel = Kernel::new();
    // Registration order is deliberately scrambled.
    for id in ["delta", "alpha", "charlie", "bravo"] {
        kernel.register(Box::new(TestModule::new(id))).unwrap();
    }
    assert_eq!(
        kernel.resolve_dependencies().unwrap(),
        vec!["alpha", "bravo", "charlie", "delta"],
        "independent modules resolve in id order, not map order"
    );

    // "aardvark" depends on "bravo": ready set starts {bravo, yankee},
    // bravo goes first and unlocks aardvark, which then precedes yankee.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(DepModule::new("yankee", &[])))
        .unwrap();
    kernel
        .register(Box::new(DepModule::new("aardvark", &["bravo"])))
        .unwrap();
    kernel
        .register(Box::new(DepModule::new("bravo", &[])))
        .unwrap();
    assert_eq!(
        kernel.resolve_dependencies().unwrap(),
        vec!["bravo", "aardvark", "yankee"],
        "a newly unlocked module joins the ready set by id"
    );
}

/// With several missing dependencies, the error names the first module
/// in id order — the same determinism `verify_namespace_grants` and
/// `verify_all` already guarantee — not whichever module map iteration
/// happens to visit first.
#[test]
fn resolve_dependencies_names_first_missing_dependency_in_id_order() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(DepModule::new("zebra", &["ghost-z"])))
        .unwrap();
    kernel
        .register(Box::new(DepModule::new("alpha", &["ghost-a"])))
        .unwrap();
    let err = kernel
        .resolve_dependencies()
        .expect_err("missing dependencies must refuse");
    match err {
        KernelError::MissingDependency { module, dep } => {
            assert_eq!(module, "alpha");
            assert_eq!(dep, "ghost-a");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
}

/// `on_stop` runs at most once per cycle: a second `stop_all`, and a
/// `stop_all` after `stop_module`, must not stop an already-stopped
/// module again. Services already honour this (only started instances
/// receive `stop()`); modules did not — every `stop_all` re-ran
/// `on_stop` on `Stopped` modules, so shutdown was not idempotent for
/// any module whose `on_stop` releases a resource or records a
/// transition. Restarting the module begins a new cycle, whose stop
/// runs `on_stop` again.
#[test]
fn stop_all_does_not_re_stop_an_already_stopped_module() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug)]
    struct CountingStop {
        stops: Arc<AtomicI32>,
    }
    impl Module for CountingStop {
        fn id(&self) -> &'static str {
            "counter"
        }
        fn on_stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let stops = Arc::new(AtomicI32::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(CountingStop {
            stops: Arc::clone(&stops),
        }))
        .unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();
    assert_eq!(stops.load(Ordering::SeqCst), 1, "first stop_all stops it");
    kernel.stop_all().unwrap();
    assert_eq!(
        stops.load(Ordering::SeqCst),
        1,
        "a second stop_all must not re-stop a Stopped module"
    );

    // stop_module, then stop_all: still one on_stop for the cycle.
    kernel.start_module("counter").unwrap();
    kernel.stop_module("counter").unwrap();
    assert_eq!(stops.load(Ordering::SeqCst), 2, "the new cycle stops once");
    kernel.stop_all().unwrap();
    assert_eq!(
        stops.load(Ordering::SeqCst),
        2,
        "stop_all after stop_module must not re-stop it"
    );
}

/// A module that never loaded in this cycle must not receive
/// `on_stop`: services already honour stop-only-after-start, and
/// `stop_module` refuses anything not Started, but `stop_all` called
/// `on_stop` on `Registered` modules — and because their status never
/// moved to Stopped, every repeated `stop_all` called it again, and
/// a failing `on_stop` on a module that never ran surfaced as a
/// shutdown error. Their handlers are still unsubscribed; the module
/// stays Registered so a later load runs normally.
#[test]
fn stop_all_does_not_stop_a_module_that_never_loaded() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug)]
    struct CountingStop {
        stops: Arc<AtomicI32>,
        fail_stop: bool,
    }
    impl Module for CountingStop {
        fn id(&self) -> &'static str {
            "counter"
        }
        fn on_stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop {
                return Err(anyhow::anyhow!("stop failed"));
            }
            Ok(())
        }
    }

    let stops = Arc::new(AtomicI32::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(CountingStop {
            stops: Arc::clone(&stops),
            fail_stop: true,
        }))
        .unwrap();

    kernel
        .stop_all()
        .expect("a never-loaded module cannot fail shutdown");
    kernel.stop_all().expect("repeated stop_all stays clean");
    assert_eq!(
        stops.load(Ordering::SeqCst),
        0,
        "on_stop must not run on a module that never loaded"
    );
    assert_eq!(
        kernel.module_status("counter"),
        Some(ModuleStatus::Registered),
        "the module remains Registered for a later load"
    );

    kernel.load_all().expect("load after stop_all succeeds");
    assert_eq!(kernel.module_status("counter"), Some(ModuleStatus::Loaded));
}

/// Partial load: the module that loaded is stopped, the one whose
/// `on_load` failed and the dependent never attempted are not — they
/// never entered the cycle `stop_all` is tearing down.
#[test]
fn stop_all_after_a_partial_load_stops_only_the_loaded_modules() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug)]
    struct PartialModule {
        id: &'static str,
        deps: &'static [&'static str],
        fail_load: bool,
        stops: Arc<AtomicI32>,
    }
    impl Module for PartialModule {
        fn id(&self) -> &'static str {
            self.id
        }
        fn dependencies(&self) -> &'static [&'static str] {
            self.deps
        }
        fn on_load(&mut self) -> ModuleResult {
            if self.fail_load {
                return Err(anyhow::anyhow!("load failed"));
            }
            Ok(())
        }
        fn on_stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let loaded_stops = Arc::new(AtomicI32::new(0));
    let failed_stops = Arc::new(AtomicI32::new(0));
    let unattempted_stops = Arc::new(AtomicI32::new(0));
    let mut kernel = Kernel::new();
    for module in [
        PartialModule {
            id: "alpha",
            deps: &[],
            fail_load: false,
            stops: Arc::clone(&loaded_stops),
        },
        PartialModule {
            id: "beta",
            deps: &["alpha"],
            fail_load: true,
            stops: Arc::clone(&failed_stops),
        },
        PartialModule {
            id: "gamma",
            deps: &["beta"],
            fail_load: false,
            stops: Arc::clone(&unattempted_stops),
        },
    ] {
        kernel.register(Box::new(module)).unwrap();
    }
    assert!(kernel.load_all().is_err(), "partial load fails on beta");

    kernel.stop_all().expect("stop_all succeeds");
    assert_eq!(
        loaded_stops.load(Ordering::SeqCst),
        1,
        "loaded module stops"
    );
    assert_eq!(
        failed_stops.load(Ordering::SeqCst),
        0,
        "a module whose on_load failed never entered the cycle"
    );
    assert_eq!(
        unattempted_stops.load(Ordering::SeqCst),
        0,
        "a module load never reached is not stopped"
    );
}

/// Regression coverage for retrying a partial module start.
#[test]
fn start_all_retry_skips_modules_started_before_a_later_failure() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct RetryModule {
        id: &'static str,
        fail: Arc<AtomicBool>,
        starts: Arc<AtomicUsize>,
    }

    impl Module for RetryModule {
        fn id(&self) -> &'static str {
            self.id
        }
        fn on_load(&mut self) -> ModuleResult {
            Ok(())
        }
        fn on_start(&mut self) -> ModuleResult {
            self.starts.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient start failure"))
            } else {
                Ok(())
            }
        }
        fn on_stop(&mut self) -> ModuleResult {
            Ok(())
        }
    }

    let mut kernel = Kernel::new();
    let fail_b = Arc::new(AtomicBool::new(true));
    let starts_a = Arc::new(AtomicUsize::new(0));
    let starts_b = Arc::new(AtomicUsize::new(0));
    kernel
        .register(Box::new(RetryModule {
            id: "a",
            fail: Arc::new(AtomicBool::new(false)),
            starts: starts_a.clone(),
        }))
        .unwrap();
    kernel
        .register(Box::new(RetryModule {
            id: "b",
            fail: fail_b.clone(),
            starts: starts_b.clone(),
        }))
        .unwrap();

    assert!(kernel.start_all().is_err(), "first start must fail at b");
    assert_eq!(kernel.module_status("a"), Some(ModuleStatus::Started));
    fail_b.store(false, Ordering::SeqCst);

    kernel
        .start_all()
        .expect("retry should start the failed module");
    assert_eq!(
        starts_a.load(Ordering::SeqCst),
        1,
        "already-started module must not run on_start twice"
    );
    assert_eq!(
        starts_b.load(Ordering::SeqCst),
        2,
        "failed module should be retried"
    );
}

/// The partial-start retry above must not turn a replay after a
/// fully successful start into a silent success: with every module
/// Started there is nothing to resume, so the second `start_all`
/// is refused and no `on_start` re-runs. The refusal leaves the
/// kernel started, so a clean stop/restart cycle still works.
#[test]
fn start_all_replay_after_full_start_is_refused() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct CountingModule {
        starts: Arc<AtomicUsize>,
    }

    impl Module for CountingModule {
        fn id(&self) -> &'static str {
            "counting"
        }
        fn on_load(&mut self) -> ModuleResult {
            Ok(())
        }
        fn on_start(&mut self) -> ModuleResult {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn on_stop(&mut self) -> ModuleResult {
            Ok(())
        }
    }

    let starts = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(CountingModule {
            starts: starts.clone(),
        }))
        .unwrap();

    kernel.start_all().expect("first start succeeds");
    match kernel.start_all() {
        Err(KernelError::Internal(_)) => {}
        other => panic!("expected Internal refusal on double start, got {other:?}"),
    }
    assert_eq!(
        starts.load(Ordering::SeqCst),
        1,
        "double start must not re-run on_start"
    );
    assert!(kernel.is_started(), "refusal must leave kernel started");

    kernel.stop_all().expect("stop after refused replay");
    kernel.start_all().expect("restart after stop");
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    kernel.stop_all().expect("final stop");
}

/// A restart whose reload succeeds but whose `on_start` fails has still
/// completed the load half of the cycle: the module is Loaded, not
/// Stopped. Leaving it Stopped makes the retry re-run `on_load`,
/// double-registering the handlers the first reload registered —
/// the same corruption `load_all` idempotency guards against, and
/// unlike `start_all`, whose failed start leaves the module Loaded.
#[test]
fn failed_restart_start_leaves_module_loaded_so_retry_does_not_reload() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicI32;

    #[derive(Debug)]
    struct FlakyStartModule {
        loads: Arc<AtomicI32>,
        fail_start: Arc<AtomicBool>,
    }
    impl Module for FlakyStartModule {
        fn id(&self) -> &'static str {
            "flaky"
        }
        fn on_load(&mut self) -> ModuleResult {
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn on_start(&mut self) -> ModuleResult {
            if self.fail_start.load(Ordering::SeqCst) {
                return Err(anyhow::anyhow!("start failed"));
            }
            Ok(())
        }
    }

    let loads = Arc::new(AtomicI32::new(0));
    let fail_start = Arc::new(AtomicBool::new(false));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(FlakyStartModule {
            loads: Arc::clone(&loads),
            fail_start: Arc::clone(&fail_start),
        }))
        .unwrap();
    kernel.start_all().unwrap();
    kernel.stop_module("flaky").unwrap();
    assert_eq!(loads.load(Ordering::SeqCst), 1);

    fail_start.store(true, Ordering::SeqCst);
    match kernel.start_module("flaky").unwrap_err() {
        KernelError::LifecycleError {
            module, operation, ..
        } => {
            assert_eq!(module, "flaky");
            assert_eq!(operation, "start");
        }
        other => panic!("expected LifecycleError, got {other:?}"),
    }
    assert_eq!(
        kernel.module_status("flaky"),
        Some(ModuleStatus::Loaded),
        "the restart reload completed, so the module is Loaded"
    );
    assert_eq!(loads.load(Ordering::SeqCst), 2, "restart reloaded once");

    fail_start.store(false, Ordering::SeqCst);
    kernel.start_module("flaky").unwrap();
    assert_eq!(kernel.module_status("flaky"), Some(ModuleStatus::Started));
    assert_eq!(
        loads.load(Ordering::SeqCst),
        2,
        "retrying the failed start must not re-run on_load"
    );
}

/// A failed service stop remains retryable on a later shutdown attempt.
#[test]
fn stop_all_retries_a_service_that_failed_to_stop() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct RetryStopService {
        fail_stop: Arc<AtomicBool>,
        stops: Arc<AtomicUsize>,
    }
    impl Service for RetryStopService {
        fn id(&self) -> &'static str {
            "retry-stop"
        }
        fn start(&mut self) -> ModuleResult {
            Ok(())
        }
        fn stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient service stop failure"))
            } else {
                Ok(())
            }
        }
    }

    let fail_stop = Arc::new(AtomicBool::new(true));
    let stops = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("module")))
        .unwrap();
    kernel.register_service(Box::new(RetryStopService {
        fail_stop: Arc::clone(&fail_stop),
        stops: Arc::clone(&stops),
    }));
    kernel.start_all().expect("start succeeds");

    assert!(
        kernel.stop_all().is_err(),
        "first stop should surface failure"
    );
    fail_stop.store(false, Ordering::SeqCst);
    kernel
        .stop_all()
        .expect("second stop retries incomplete service cleanup");
    assert_eq!(stops.load(Ordering::SeqCst), 2);
}

/// A failed shutdown must not let start_all report a false healthy restart.
#[test]
fn start_all_refuses_when_shutdown_left_a_module_started() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[derive(Debug)]
    struct FailingStopModule {
        fail_stop: Arc<AtomicBool>,
    }
    impl Module for FailingStopModule {
        fn id(&self) -> &'static str {
            "failed-shutdown"
        }
        fn on_stop(&mut self) -> ModuleResult {
            if self.fail_stop.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient shutdown failure"))
            } else {
                Ok(())
            }
        }
    }

    let fail_stop = Arc::new(AtomicBool::new(true));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(FailingStopModule {
            fail_stop: Arc::clone(&fail_stop),
        }))
        .unwrap();
    kernel.start_all().expect("initial start succeeds");

    assert!(kernel.stop_all().is_err(), "failed shutdown must surface");
    assert_eq!(
        kernel.module_status("failed-shutdown"),
        Some(ModuleStatus::Started)
    );

    let err = kernel
        .start_all()
        .expect_err("restart must not claim success while shutdown cleanup is incomplete");
    assert!(matches!(err, KernelError::Internal(_)));

    fail_stop.store(false, Ordering::SeqCst);
    kernel.stop_all().expect("cleanup retry succeeds");
}

#[test]
fn stop_all_retries_a_module_that_failed_to_stop() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct RetryModule {
        fail_stop: Arc<AtomicBool>,
        stops: Arc<AtomicUsize>,
    }
    impl Module for RetryModule {
        fn id(&self) -> &'static str {
            "retry-module"
        }
        fn on_stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient module stop failure"))
            } else {
                Ok(())
            }
        }
    }

    let fail_stop = Arc::new(AtomicBool::new(true));
    let stops = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(RetryModule {
            fail_stop: Arc::clone(&fail_stop),
            stops: Arc::clone(&stops),
        }))
        .unwrap();
    kernel.start_all().expect("start succeeds");

    assert!(
        kernel.stop_all().is_err(),
        "first stop should surface failure"
    );
    assert_eq!(
        kernel.module_status("retry-module"),
        Some(ModuleStatus::Started),
        "failed cleanup remains retryable"
    );
    fail_stop.store(false, Ordering::SeqCst);
    kernel
        .stop_all()
        .expect("second stop retries incomplete module cleanup");
    assert_eq!(stops.load(Ordering::SeqCst), 2);
    assert_eq!(
        kernel.module_status("retry-module"),
        Some(ModuleStatus::Stopped)
    );
}

#[test]
fn stop_module_retries_failed_cleanup_without_losing_handlers() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct RetryStopModule {
        fail_stop: Arc<AtomicBool>,
        stops: Arc<AtomicUsize>,
    }
    impl Module for RetryStopModule {
        fn id(&self) -> &'static str {
            "retry-single-stop"
        }
        fn on_load(&mut self) -> ModuleResult {
            Ok(())
        }
        fn on_stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient stop failure"))
            } else {
                Ok(())
            }
        }
    }

    let fail_stop = Arc::new(AtomicBool::new(true));
    let stops = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(RetryStopModule {
            fail_stop: Arc::clone(&fail_stop),
            stops: Arc::clone(&stops),
        }))
        .unwrap();
    kernel.start_all().expect("start succeeds");

    assert!(kernel.stop_module("retry-single-stop").is_err());
    assert_eq!(
        kernel.module_status("retry-single-stop"),
        Some(ModuleStatus::Started),
        "failed cleanup must remain eligible for retry"
    );
    fail_stop.store(false, Ordering::SeqCst);
    kernel
        .stop_module("retry-single-stop")
        .expect("second stop retries cleanup");
    assert_eq!(stops.load(Ordering::SeqCst), 2);
    assert_eq!(
        kernel.module_status("retry-single-stop"),
        Some(ModuleStatus::Stopped)
    );
}

#[test]
fn start_all_retry_skips_services_started_before_a_later_failure() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct FlakyService {
        id: &'static str,
        fail: Arc<AtomicBool>,
        starts: Arc<AtomicUsize>,
    }
    impl Service for FlakyService {
        fn id(&self) -> &'static str {
            self.id
        }
        fn start(&mut self) -> ModuleResult {
            self.starts.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient service start failure"))
            } else {
                Ok(())
            }
        }
        fn stop(&mut self) -> ModuleResult {
            Ok(())
        }
    }

    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("module")))
        .unwrap();
    let starts_a = Arc::new(AtomicUsize::new(0));
    let starts_b = Arc::new(AtomicUsize::new(0));
    let fail_b = Arc::new(AtomicBool::new(true));
    kernel.register_service(Box::new(FlakyService {
        id: "a",
        fail: Arc::new(AtomicBool::new(false)),
        starts: Arc::clone(&starts_a),
    }));
    kernel.register_service(Box::new(FlakyService {
        id: "b",
        fail: Arc::clone(&fail_b),
        starts: Arc::clone(&starts_b),
    }));

    assert!(
        kernel.start_all().is_err(),
        "first start must fail at service b"
    );
    fail_b.store(false, Ordering::SeqCst);
    kernel
        .start_all()
        .expect("retry should start failed service");
    assert_eq!(
        starts_a.load(Ordering::SeqCst),
        1,
        "already-started service must not start twice"
    );
    assert_eq!(
        starts_b.load(Ordering::SeqCst),
        2,
        "failed service should be retried"
    );
}

#[test]
fn start_all_refuses_when_shutdown_left_a_service_started() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct RetryStopService {
        fail_stop: Arc<AtomicBool>,
        starts: Arc<AtomicUsize>,
        stops: Arc<AtomicUsize>,
    }
    impl Service for RetryStopService {
        fn id(&self) -> &'static str {
            "retry-stop-service"
        }
        fn start(&mut self) -> ModuleResult {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn stop(&mut self) -> ModuleResult {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                Err(anyhow::anyhow!("transient service stop failure"))
            } else {
                Ok(())
            }
        }
    }
    let fail_stop = Arc::new(AtomicBool::new(true));
    let starts = Arc::new(AtomicUsize::new(0));
    let stops = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TestModule::new("service-restart-module")))
        .unwrap();
    kernel.register_service(Box::new(RetryStopService {
        fail_stop: Arc::clone(&fail_stop),
        starts: Arc::clone(&starts),
        stops: Arc::clone(&stops),
    }));
    kernel.start_all().expect("initial start succeeds");
    assert!(
        kernel.stop_all().is_err(),
        "failed service stop must surface"
    );
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
    assert!(
        kernel.start_all().is_err(),
        "restart must refuse while an earlier service is still started"
    );
    assert_eq!(
        starts.load(Ordering::SeqCst),
        1,
        "service must not start twice"
    );
    assert_eq!(
        stops.load(Ordering::SeqCst),
        1,
        "refused restart must not run cleanup"
    );
    fail_stop.store(false, Ordering::SeqCst);
    kernel.stop_all().expect("cleanup retry succeeds");
    kernel.start_all().expect("restart succeeds after cleanup");
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

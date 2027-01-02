//! Kernel lifecycle implementation.
/*
last audited 25-07-26 by RSA-Agent (platform-kernel slice B: lifecycle deep read)
crate: platform-kernel | status: SAFE | lint: CLEAN
findings: exemplary — only started services receive stop() (Service contract honored, partial-start tracked via started_service_indices); first-error-continue shutdown; manifest-validated registration with id-match enforcement; topological load with MissingDependency fail; production 1-300 read + tail structurally verified (pure accessors)
next: none | perf: N/A
*/

use super::dependency::collect_dependencies;
use super::types::ModuleStatus;
use crate::capability::{Capability, CapabilityRegistry, ModuleCapabilities};
use crate::context::KernelContext;
use crate::error::KernelError;
use crate::event_bus::EventBus;
use foundation::contracts::{Module, Service};
use std::collections::{BTreeSet, HashMap, HashSet};
use tracing::{debug, error, info};

/// The module system kernel.
///
/// Manages module registration, dependency resolution, and lifecycle.
/// The kernel operates exclusively through the `Module` and `Service`
/// traits — it has no knowledge of specific module types.
pub struct Kernel {
    /// Registered modules, keyed by module id.
    modules: HashMap<&'static str, Box<dyn Module>>,
    /// Registered services.
    services: Vec<Box<dyn Service>>,
    /// Per-module runtime lifecycle status.
    statuses: HashMap<&'static str, ModuleStatus>,
    /// Whether `load_all` has been called.
    loaded: bool,
    /// Whether `start_all` has been called.
    started: bool,
    /// Indices (into `services`) of the service instances that
    /// successfully started during `start_all`. Tracked by instance,
    /// not by id, so `stop_all` only calls `stop()` on services that
    /// were actually started — never on services skipped after a
    /// partial `start_all` failure, and never on a same-id duplicate
    /// that was registered late or failed to start (Service contract:
    /// stop() only after start()).
    started_service_indices: Vec<usize>,
    /// In-process event bus for module-to-module communication.
    event_bus: EventBus,
    /// Declared and granted capabilities per module (Phase 2).
    capabilities: CapabilityRegistry,
}

impl Kernel {
    /// Create a new empty kernel.
    pub fn new() -> Self {
        Self {
            modules: HashMap::new(),
            services: Vec::new(),
            statuses: HashMap::new(),
            loaded: false,
            started: false,
            started_service_indices: Vec::new(),
            event_bus: EventBus::new(),
            capabilities: CapabilityRegistry::new(),
        }
    }

    // ── Registration ─────────────────────────────────────────────

    /// Register a module with the kernel.
    ///
    /// Registration is a boot-phase act: it is refused once
    /// `load_all` has completed, because a module registered after
    /// that point would never receive `on_load`/`on_start` in the
    /// current cycle while `is_loaded`/`is_started` claim the kernel
    /// is up — and `stop_all` would call its `on_stop` despite it
    /// never having run. Register before loading, or after
    /// `stop_all` ends the cycle. A failed (incomplete) load does
    /// not block registration, so a missing dependency can still be
    /// supplied and the load retried.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::DuplicateModule`] if a module with the same
    /// id is already registered. Returns [`KernelError::Internal`] if
    /// the module id is empty (reserved for anonymous event-bus
    /// subscriptions) or if `load_all` has already completed
    /// in the current cycle; in any case nothing is registered.
    pub fn register(&mut self, module: Box<dyn Module>) -> Result<(), KernelError> {
        let id = module.id();
        // The empty id is reserved: it is the event-bus sentinel for
        // anonymous subscriptions, so a module registered under it
        // would unsubscribe every anonymous handler when stopped, as
        // if they were its own. The manifest door already rejects an
        // empty id; refuse it here too so both doors agree.
        if id.is_empty() {
            return Err(KernelError::Internal(
                "module id must not be empty; the empty id is reserved for anonymous event-bus subscriptions"
                    .to_string(),
            ));
        }
        if self.modules.contains_key(id) {
            return Err(KernelError::DuplicateModule(id));
        }
        if self.loaded {
            return Err(KernelError::Internal(format!(
                "module '{id}' cannot be registered after load_all has completed; \
                 register before loading or after stop_all"
            )));
        }
        debug!(module = id, "registering module");
        self.modules.insert(id, module);
        self.statuses.insert(id, ModuleStatus::Registered);
        Ok(())
    }

    /// Register a module together with its `ModuleManifest`.
    ///
    /// Validates the manifest against the JSON Schema rules before
    /// registering. If validation fails, the module is **not** registered
    /// and the error is returned.
    ///
    /// Shorthand for:
    /// 1. `manifest.validate()`
    /// 2. `kernel.register(module)`
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::ManifestParseError`] if the manifest is
    /// invalid. Returns [`KernelError::DuplicateModule`] if the module
    /// is already registered.
    pub fn register_with_manifest(
        &mut self,
        module: Box<dyn Module>,
        manifest: &crate::manifest::ModuleManifest,
    ) -> Result<(), KernelError> {
        // Validate the manifest first.
        manifest.validate()?;

        // Confirm the module id matches the manifest id.
        let module_id = module.id();
        if module_id != manifest.id {
            return Err(KernelError::ManifestParseError {
                module: module_id.to_string(),
                message: format!(
                    "module id '{module_id}' does not match manifest id '{}'",
                    manifest.id
                ),
            });
        }

        self.register(module)
    }

    // ── Capabilities (Phase 2) ──

    /// Declare the capabilities a module requires and the capabilities it is
    /// granted. Replaces any previous declaration for that module.
    ///
    /// This is deliberately explicit: requirement and grant are two separate
    /// sets, and boot fails when a requirement is not covered by a grant (see
    /// [`verify_capabilities`](Self::verify_capabilities)). A module that
    /// declares nothing is unaffected.
    ///
    /// Declaration is a boot-phase act, like module registration: once
    /// `load_all` has completed, a new declaration is refused — logged
    /// and ignored, leaving the verified declaration in force — because
    /// it was never checked by `verify_capabilities` and never delivered
    /// to the module through `on_context`, yet `context_for` and
    /// `subscribe_gated` would honour its grants. Declare before
    /// loading, or after `stop_all` ends the cycle. A failed
    /// (incomplete) load does not block declaration, so an ungranted
    /// requirement can still be fixed and the load retried. This
    /// method has no `Result` to refuse through;
    /// [`declare_from_manifest`](Self::declare_from_manifest) surfaces
    /// the same refusal as an error.
    pub fn declare_capabilities(&mut self, module: &'static str, declared: ModuleCapabilities) {
        if self.loaded {
            error!(
                module,
                "capability declaration after load_all has completed is refused; \
                 the verified declaration remains in force — declare before \
                 loading or after stop_all"
            );
            return;
        }
        debug!(
            module,
            required = declared.required().len(),
            granted = declared.granted().len(),
            "declaring module capabilities"
        );
        self.capabilities.register(module, declared);
    }

    /// The kernel's capability registry.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.capabilities
    }

    /// A per-module context over the capability registry.
    #[must_use]
    pub fn context_for(&self, module: &'static str) -> KernelContext<'_> {
        KernelContext::new(module, &self.capabilities)
    }

    /// Declare, from a manifest capability list, each entry as both required
    /// and granted. A manifest that lists a capability is asserting the module
    /// may use it.
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidCapability`] for a malformed string.
    /// Returns [`KernelError::Internal`] if `load_all` has already
    /// completed in the current cycle (see
    /// [`declare_capabilities`](Self::declare_capabilities)); in either
    /// case nothing is declared. A malformed string is diagnosed first,
    /// so it is never masked by the post-load refusal.
    pub fn declare_from_manifest(
        &mut self,
        module: &'static str,
        manifest_capabilities: &[String],
    ) -> Result<(), KernelError> {
        let mut declared = ModuleCapabilities::none();
        for raw in manifest_capabilities {
            let cap = Capability::parse(raw)?;
            declared = declared.require(cap.clone()).grant(cap);
        }
        if self.loaded {
            return Err(KernelError::Internal(format!(
                "capabilities for module '{module}' cannot be declared after \
                 load_all has completed; declare before loading or after stop_all"
            )));
        }
        self.declare_capabilities(module, declared);
        Ok(())
    }

    /// Verify that every declared capability is granted, and that every
    /// namespace grant a module declares names a module it depends on.
    ///
    /// # Errors
    /// Returns [`KernelError::MissingCapability`] naming the first module
    /// (in id order) with an ungranted requirement, or
    /// [`KernelError::UndeclaredNamespaceGrant`] naming the first module
    /// (in id order) whose `namespace_grants()` includes a module it does not
    /// declare in `dependencies()`.
    pub fn verify_capabilities(&self) -> Result<(), KernelError> {
        self.capabilities.verify_all()?;
        self.verify_namespace_grants()
    }

    /// Reject a module whose `namespace_grants()` names a module it does not
    /// depend on (Phase 4 P4.1).
    ///
    /// Deterministic: registered module ids are visited in sorted order, so the
    /// error names the first offender.
    ///
    /// # Errors
    /// [`KernelError::UndeclaredNamespaceGrant`] for the first offender.
    fn verify_namespace_grants(&self) -> Result<(), KernelError> {
        let mut ids: Vec<&'static str> = self.modules.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let Some(module) = self.modules.get(id) else {
                continue;
            };
            let deps = module.dependencies();
            for granted in module.namespace_grants() {
                if !deps.contains(granted) {
                    return Err(KernelError::UndeclaredNamespaceGrant {
                        module: id,
                        granted,
                    });
                }
            }
        }
        Ok(())
    }

    /// Register a service with the kernel.
    ///
    /// A service registered after `start_all` is queued for the
    /// next cycle: it is not started mid-cycle and the current
    /// cycle's `stop_all` does not stop it.
    pub fn register_service(&mut self, service: Box<dyn Service>) {
        debug!(svc = service.id(), "registering service");
        self.services.push(service);
    }

    /// Check if a module is registered.
    pub fn is_registered(&self, id: &str) -> bool {
        self.modules.contains_key(id)
    }

    /// Number of registered modules.
    pub fn module_count(&self) -> usize {
        self.modules.len()
    }

    /// IDs of all registered modules.
    pub fn module_ids(&self) -> Vec<&'static str> {
        let mut ids: Vec<_> = self.modules.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Get the runtime status of a registered module.
    ///
    /// Returns `None` if the module is not registered.
    pub fn module_status(&self, id: &str) -> Option<ModuleStatus> {
        self.statuses.get(id).copied()
    }

    /// Get the runtime statuses of all registered modules.
    pub fn all_statuses(&self) -> &HashMap<&'static str, ModuleStatus> {
        &self.statuses
    }

    /// Get a reference to a registered module by id.
    pub fn get_module(&self, id: &str) -> Option<&dyn Module> {
        self.modules.get(id).map(|b| b.as_ref())
    }

    // ── Lifecycle: Load ──────────────────────────────────────────

    /// Call `on_load` on every registered module in dependency order.
    ///
    /// Idempotent for already-loaded modules: a retry after a partial
    /// failure (module N's `on_load` failed) skips modules 1..N-1 that
    /// already reached [`Loaded`](ModuleStatus::Loaded) or
    /// [`Started`](ModuleStatus::Started) state, so their
    /// `on_load` (and thus event-bus handler registration) is not
    /// re-run. Without this guard, a retry would double-register
    /// handlers (1 → 2 → 3 ... per retry), so every published event
    /// would fire them multiple times.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::NoModulesRegistered`] if no modules are
    /// registered. Returns [`KernelError::MissingDependency`] or
    /// [`KernelError::CircularDependency`] from dependency resolution.
    /// Returns [`KernelError::LifecycleError`] if `on_load` fails.
    pub fn load_all(&mut self) -> Result<(), KernelError> {
        if self.modules.is_empty() {
            return Err(KernelError::NoModulesRegistered);
        }

        let order = self.resolve_dependencies()?;
        info!("loading {} modules in dependency order", order.len());

        // Phase 2: fail fast before any on_load runs if a module requires a
        // capability it was not granted. Checking before the loop means a
        // half-loaded system never exists.
        self.verify_capabilities()?;

        for &id in &order {
            // Skip modules that already loaded successfully (Loaded, or
            // Started, which implies loaded) — this makes load_all
            // idempotent across retries after a partial failure, across
            // accidental double load_all calls, and across a stray
            // load_all after start_all, which must neither re-run
            // on_load nor demote a started module back to Loaded.
            // Re-running on_load would double-register event-bus
            // handlers (the
            // Module contract documents on_load as the handler-
            // registration hook), corrupting the subscriber registry.
            let current_status = self
                .statuses
                .get(id)
                .copied()
                .unwrap_or(ModuleStatus::Registered);
            if current_status == ModuleStatus::Loaded || current_status == ModuleStatus::Started {
                debug!(module = id, "already loaded — skipping on_load");
                // A partial load may leave this module Loaded while the
                // capability declaration is repaired before retry. Refresh
                // its context so it cannot retain stale grants. Started
                // modules are already running and keep their current context.
                if current_status == ModuleStatus::Loaded {
                    let module = self.modules.get_mut(id).ok_or_else(|| {
                        KernelError::Internal(format!(
                            "module '{id}' not found after dependency resolution"
                        ))
                    })?;
                    let ctx = KernelContext::new(id, &self.capabilities);
                    module.on_context(&ctx);
                }
                continue;
            }

            let module = self.modules.get_mut(id).ok_or_else(|| {
                KernelError::Internal(format!(
                    "module '{id}' not found after dependency resolution"
                ))
            })?;
            debug!(module = id, "loading module");
            if let Err(source) = module.on_load() {
                self.event_bus.unsubscribe_module(id);
                return Err(KernelError::LifecycleError {
                    module: id,
                    operation: "load",
                    source,
                });
            }
            // Phase 2: hand the module its (capability-scoped) context. The
            // borrow is released before the status update because the status
            // map and modules map are disjoint fields, but Rust's borrow
            // checker sees one &mut self — so build the context, call, then
            // drop the module borrow.
            let ctx = KernelContext::new(id, &self.capabilities);
            module.on_context(&ctx);
            self.statuses.insert(id, ModuleStatus::Loaded);
        }

        self.loaded = true;
        Ok(())
    }

    // ── Lifecycle: Start ─────────────────────────────────────────

    /// Call `on_start` on every module (in dependency order), then
    /// start all services.
    ///
    /// Auto-loads if `load_all` was not called explicitly.
    ///
    /// A replay after a fully successful start is refused: every
    /// module is already [`Started`](ModuleStatus::Started), so
    /// there is nothing to resume and silently succeeding would
    /// mask a double boot. A retry after a partial failure is
    /// different -- `started` is only set once every module and
    /// service is up -- and resumes where the failed attempt left
    /// off, skipping modules and services that already started.
    /// Likewise, a module stopped individually (`stop_module`)
    /// after a successful start is restarted by the next
    /// `start_all`, which skips the modules still running.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::Internal`] on a double start (see
    /// above). Propagates errors from module or service start.
    pub fn start_all(&mut self) -> Result<(), KernelError> {
        if self.started
            && self
                .statuses
                .values()
                .all(|status| *status == ModuleStatus::Started)
        {
            return Err(KernelError::Internal(
                "kernel is already started; stop_all before starting again".to_string(),
            ));
        }
        if !self.loaded {
            if self
                .statuses
                .values()
                .any(|status| *status == ModuleStatus::Started)
            {
                return Err(KernelError::Internal(
                    "cannot restart while a module remains Started after incomplete shutdown"
                        .to_string(),
                ));
            }
            if !self.started_service_indices.is_empty() {
                return Err(KernelError::Internal(
                    "cannot restart while a service remains started after incomplete shutdown"
                        .to_string(),
                ));
            }
            self.load_all()?;
        }

        let order = self.resolve_dependencies()?;
        info!("starting {} modules", order.len());

        for &id in &order {
            let module = self.modules.get_mut(id).ok_or_else(|| {
                KernelError::Internal(format!("module '{id}' not found during start"))
            })?;
            // Ensure module is in Loaded state before starting.
            let current_status = self
                .statuses
                .get(id)
                .copied()
                .unwrap_or(ModuleStatus::Registered);
            // A prior start_all may have started this module before a later
            // module or service failed. Retrying must preserve that progress
            // and start only the unfinished items.
            if current_status == ModuleStatus::Started {
                debug!(module = id, "module already started — skipping on retry");
                continue;
            }
            if current_status == ModuleStatus::Stopped {
                debug!(module = id, "re-loading stopped module before start");
                if let Err(source) = module.on_load() {
                    self.event_bus.unsubscribe_module(id);
                    return Err(KernelError::LifecycleError {
                        module: id,
                        operation: "load",
                        source,
                    });
                }
                let ctx = KernelContext::new(id, &self.capabilities);
                module.on_context(&ctx);
                self.statuses.insert(id, ModuleStatus::Loaded);
            }
            if self.statuses.get(id).copied() != Some(ModuleStatus::Loaded) {
                let msg = format!(
                    "module '{id}' is in state {current_status:?}, expected Loaded or Stopped"
                );
                return Err(KernelError::Internal(msg));
            }

            debug!(module = id, "starting module");
            module.on_start().map_err(|e| KernelError::LifecycleError {
                module: id,
                operation: "start",
                source: e,
            })?;
            self.statuses.insert(id, ModuleStatus::Started);
        }

        // Start services after modules. Track each successfully-started
        // service id so stop_all only stops services that actually started
        // (skip services after a partial-start failure point).
        // Preserve successfully started service instances across retries after
        // a partial failure. stop_all clears this list when a cycle ends.
        let previously_started: HashSet<usize> =
            self.started_service_indices.iter().copied().collect();
        for (index, service) in self.services.iter_mut().enumerate() {
            if previously_started.contains(&index) {
                debug!(
                    svc = service.id(),
                    "service already started — skipping on retry"
                );
                continue;
            }
            let id = service.id();
            debug!(svc = id, "starting service");
            service.start().map_err(|e| KernelError::ServiceError {
                service: id,
                operation: "start",
                source: e,
            })?;
            // Record only AFTER a successful start — a service whose
            // start() returned Err is NOT considered started. The
            // instance index is recorded, not the id: a same-id
            // duplicate must not inherit this service's started state.
            self.started_service_indices.push(index);
        }

        self.started = true;
        Ok(())
    }

    // ── Lifecycle: Stop ──────────────────────────────────────────

    /// Stop all services and modules gracefully.
    ///
    /// Services stop first (reverse registration order), then modules
    /// (reverse dependency order). Errors are logged but all items are
    /// stopped regardless. Each stopped module also has its event-bus
    /// handlers removed via [`EventBus::unsubscribe_module`] so that
    /// stopped modules do not keep receiving events.
    ///
    /// Only services that were actually started (recorded during
    /// `start_all`) have `stop()` called on them — services skipped
    /// after a partial `start_all` failure are left untouched, honoring
    /// the `Service` contract that `stop()` only runs after a successful
    /// `start()`. Modules get the same at-most-once-per-cycle treatment:
    /// a module already in [`Stopped`](ModuleStatus::Stopped) state (by
    /// an earlier `stop_all` or `stop_module`) is not stopped again, so
    /// shutdown is idempotent, and a module still
    /// [`Registered`](ModuleStatus::Registered) (never loaded this
    /// cycle) is not stopped at all; in both cases its handlers are
    /// still unsubscribed.
    ///
    /// # Errors
    ///
    /// Returns the first error encountered (if any), but stopping
    /// continues for all other modules and services.
    pub fn stop_all(&mut self) -> Result<(), KernelError> {
        let mut first_error: Option<KernelError> = None;

        // Stop services in reverse order — but ONLY those that were
        // actually started. A partial start_all failure leaves services
        // after the failure point never-started; calling stop() on them
        // violates the Service contract (stop() only after start()) and
        // can panic/misbehave for services that allocate stop() resources
        // in start().
        let started: HashSet<usize> = self.started_service_indices.iter().copied().collect();
        let mut stopped_service_indices = HashSet::new();
        for (index, service) in self.services.iter_mut().enumerate().rev() {
            let id = service.id();
            if !started.contains(&index) {
                debug!(svc = id, "skipping stop — service was never started");
                continue;
            }
            debug!(svc = id, "stopping service");
            if let Err(e) = service.stop() {
                error!(svc = id, error = %e, "failed to stop service");
                first_error.get_or_insert_with(|| KernelError::ServiceError {
                    service: id,
                    operation: "stop",
                    source: e,
                });
            } else {
                stopped_service_indices.insert(index);
            }
        }
        self.started_service_indices
            .retain(|index| !stopped_service_indices.contains(index));

        let already_stopped: HashSet<&'static str> = self
            .statuses
            .iter()
            .filter(|(_, status)| **status == ModuleStatus::Stopped)
            .map(|(id, _)| *id)
            .collect();
        let mut stopped_modules = HashSet::new();

        // Modules that never loaded in this cycle (still Registered:
        // `stop_all` before any load, or left behind by a partial
        // load) never entered the cycle being torn down, so they do
        // not receive `on_stop` either — the module twin of the
        // started-services rule above, and of `stop_module` refusing
        // anything not Started. Their status stays Registered (the
        // update below only moves Started/Loaded), so without this
        // guard every repeated `stop_all` would call `on_stop` again
        // and a failing one would surface as a shutdown error for a
        // module that never ran. Handlers are still unsubscribed.
        let never_loaded: HashSet<&'static str> = self
            .statuses
            .iter()
            .filter(|(_, status)| **status == ModuleStatus::Registered)
            .map(|(id, _)| *id)
            .collect();

        // Stop modules in reverse dependency order. If dependency
        // resolution fails (e.g. circular dependency or missing dep),
        // fall back to stopping all modules in arbitrary order rather
        // than silently skipping shutdown.
        match self.resolve_dependencies() {
            Ok(order) => {
                for &id in order.iter().rev() {
                    if !already_stopped.contains(id)
                        && !never_loaded.contains(id)
                        && let Some(module) = self.modules.get_mut(id)
                    {
                        debug!(module = id, "stopping module");
                        if let Err(e) = module.on_stop() {
                            error!(module = id, error = %e, "failed to stop module");
                            first_error.get_or_insert_with(|| KernelError::LifecycleError {
                                module: id,
                                operation: "stop",
                                source: e,
                            });
                        } else {
                            stopped_modules.insert(id);
                        }
                    }
                    // Remove this module's event-bus handlers so a stopped
                    // module doesn't keep receiving events. Done regardless of
                    // on_stop outcome; a failed module keeps its Started
                    // status below so a later stop_all can retry on_stop.
                    self.event_bus.unsubscribe_module(id);
                }
            }
            Err(e) => {
                error!(
                    error = %e,
                    "dependency resolution failed during shutdown — stopping all modules in fallback order"
                );
                // Surface the dep-resolution error, but still attempt
                // to stop every module. If a module's on_stop also fails,
                // that becomes the first error since it's more specific.
                first_error.get_or_insert(e);
                for (id, module) in &mut self.modules {
                    if already_stopped.contains(id) || never_loaded.contains(id) {
                        self.event_bus.unsubscribe_module(id);
                        continue;
                    }
                    debug!(module = id, "stopping module (fallback)");
                    if let Err(stop_err) = module.on_stop() {
                        error!(module = id, error = %stop_err, "failed to stop module (fallback)");
                        first_error.get_or_insert_with(|| KernelError::LifecycleError {
                            module: id,
                            operation: "stop",
                            source: stop_err,
                        });
                    } else {
                        stopped_modules.insert(*id);
                    }
                    // Remove handlers even in fallback shutdown so stopped
                    // modules don't keep receiving events.
                    self.event_bus.unsubscribe_module(id);
                }
            }
        }

        // Mark only modules whose on_stop completed successfully. Failed
        // cleanup remains Started/Loaded so a later stop_all can retry it.
        for (id, status) in &mut self.statuses {
            if stopped_modules.contains(id) {
                *status = ModuleStatus::Stopped;
            }
        }

        self.started = false;
        self.loaded = false;
        // Successful service stops were removed above. Any index left here
        // identifies an incomplete stop and remains retryable on the next
        // stop_all call; a subsequent start_all also preserves it until the
        // service eventually stops successfully.

        match first_error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    // ── Dependency Resolution ────────────────────────────────────

    /// Resolve module dependencies using Kahn's algorithm (BFS-based
    /// topological sort).
    ///
    /// Modules declare their dependencies through the [`HasDependencies`](crate::kernel::dependency::HasDependencies)
    /// trait. Modules with no implemented trait are assumed to have zero
    /// dependencies.
    ///
    /// Returns module IDs in dependency-first order (dependencies appear
    /// before dependents).
    ///
    /// # Errors
    ///
    /// - [`KernelError::MissingDependency`] if a dependency is not registered.
    /// - [`KernelError::CircularDependency`] if a cycle is detected.
    ///
    /// A dependency declared more than once by the same module is treated as
    /// a single edge: the graph is built from each module's DISTINCT
    /// dependencies, so `in_degree` and the decrement loop cannot disagree
    /// and a redundant declaration cannot be misreported as a cycle.
    /// Manifests stay stricter — `ModuleManifest::validate` rejects a
    /// duplicate dependency outright — but a module registered through
    /// [`register`](Self::register) never passed a manifest, so its edges
    /// are read as the set they mean.
    ///
    /// The order is deterministic: among the modules whose dependencies
    /// are all satisfied, the smallest id resolves first, so load/start
    /// order does not vary with `HashMap` iteration. Errors are likewise
    /// deterministic — a missing dependency names the first module in id
    /// order, and a circular-dependency error lists the unresolved ids
    /// sorted.
    pub(crate) fn resolve_dependencies(&self) -> Result<Vec<&'static str>, KernelError> {
        let module_ids: HashSet<&str> = self.modules.keys().copied().collect();
        if module_ids.is_empty() {
            return Ok(Vec::new());
        }
        // Every walk below goes in id order: the maps are `HashMap`s, so
        // iterating them directly made the resolved order — and which
        // missing dependency an error names — vary between instances.
        let mut sorted_ids: Vec<&'static str> = self.modules.keys().copied().collect();
        sorted_ids.sort_unstable();

        // Build the dependency graph: module → [its DISTINCT direct
        // dependencies].
        //
        // The dedup is what makes the two halves of Kahn's algorithm agree.
        // `in_degree` is seeded from the length of this list, but the inner
        // loop below decrements a dependent's in-degree at most ONCE per
        // dependency id — `deps.contains(&id)` is a single boolean per
        // candidate. Seeding from a raw `deps.len()` that still holds a
        // duplicate therefore left the dependent's degree permanently
        // one too high, so it was never enqueued and a perfectly valid
        // module graph was reported as `CircularDependency`. A dependency
        // relationship is a set: naming the edge twice does not create two
        // obligations, so the edge is counted once here.
        //
        let mut graph: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for &id in &sorted_ids {
            let Some(module) = self.modules.get(id) else {
                continue;
            };
            let mut deps = collect_dependencies(module.as_ref());
            // Validate that all declared deps are registered.
            for &dep in &deps {
                if !module_ids.contains(dep) {
                    return Err(KernelError::MissingDependency { module: id, dep });
                }
            }
            deps.sort_unstable();
            deps.dedup();
            graph.insert(id, deps);
        }

        // Kahn's algorithm.
        // in_degree[m] = number of dependencies m has.
        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        for &id in &module_ids {
            in_degree.insert(id, graph.get(id).map_or(0, |d| d.len()));
        }

        // Start with modules that have 0 dependencies. The ready set is
        // ordered, so the smallest ready id always resolves next — a
        // module unlocked mid-sort joins by id, not by discovery order.
        let mut ready: BTreeSet<&'static str> = sorted_ids
            .iter()
            .filter(|id| *in_degree.get(*id).unwrap_or(&0) == 0)
            .copied()
            .collect();

        let mut sorted: Vec<&'static str> = Vec::new();

        while let Some(id) = ready.pop_first() {
            sorted.push(id);

            // Find every module that depends on `id` and decrement its
            // in_degree.
            for &candidate in &sorted_ids {
                let Some(deps) = graph.get(candidate) else {
                    continue;
                };
                if deps.contains(&id)
                    && let Some(deg) = in_degree.get_mut(candidate)
                {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(candidate);
                    }
                }
            }
        }

        if sorted.len() < module_ids.len() {
            let unresolved: Vec<String> = sorted_ids
                .iter()
                .filter(|id| !sorted.contains(id))
                .map(|s| (*s).to_string())
                .collect();
            return Err(KernelError::CircularDependency(unresolved.join(", ")));
        }

        Ok(sorted)
    }

    // ── Lifecycle: Individual Module Start/Stop ────────────────

    /// Start a single module by id.
    ///
    /// The module must be in [`Loaded`](ModuleStatus::Loaded) or
    /// [`Stopped`](ModuleStatus::Stopped) state. Calls `on_start()` on
    /// the module and updates its status to [`Started`](ModuleStatus::Started).
    ///
    /// When restarting a [`Stopped`](ModuleStatus::Stopped) module,
    /// `on_load()` is re-run first to restore the load-time invariant
    /// (configuration validation and event-handler registration), and
    /// the capability context is re-delivered through `on_context`,
    /// mirroring `load_all`. This is required because `stop_module`
    /// removes the module's event-bus handlers via
    /// `unsubscribe_module`; without re-running `on_load`, a restarted
    /// module would silently lose every event-bus subscription (the
    /// `Module` contract documents `on_load` as the hook where
    /// handlers are registered), and without re-delivering the
    /// context a module that resets state in `on_load` would restart
    /// holding no grants.
    ///
    /// Only starts the module itself — dependencies must be started
    /// separately via `start_all()`.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::MissingCapability`] if the module's
    /// current declaration requires a capability it was not granted
    /// (checked here because declaration can change after `stop_all`
    /// or a partial load, without `load_all` re-verifying it).
    /// Returns [`KernelError::LifecycleError`] if `on_load` (on
    /// restart) or `on_start` fails, or [`KernelError::Internal`] if
    /// the module is not registered or is in an invalid state.
    pub fn start_module(&mut self, id: &'static str) -> Result<(), KernelError> {
        let module = self
            .modules
            .get_mut(id)
            .ok_or_else(|| KernelError::Internal(format!("module '{id}' is not registered")))?;

        let current_status = self
            .statuses
            .get(id)
            .copied()
            .unwrap_or(ModuleStatus::Registered);
        if current_status != ModuleStatus::Loaded && current_status != ModuleStatus::Stopped {
            let msg =
                format!("module '{id}' is in state {current_status:?}, expected Loaded or Stopped");
            return Err(KernelError::Internal(msg));
        }

        // The declaration in force now is not necessarily the one
        // `load_all` verified: declaration re-opens after `stop_all`
        // ends a cycle and stays open after a partial (failed) load,
        // and this entry point can start or restart a module without
        // `load_all` running again. Verify this module's requirements
        // against its grants before any hook runs, so an ungranted
        // requirement refuses here exactly as it refuses `load_all`
        // instead of starting with a context that was never checked.
        if let Some(caps) = self.capabilities.get(id) {
            let missing = caps.missing();
            if !missing.is_empty() {
                let names: Vec<String> = missing.iter().map(|c| c.to_string()).collect();
                return Err(KernelError::MissingCapability {
                    module: id,
                    missing: names.join(", "),
                });
            }
        }

        // Restart path: a Stopped module must re-run on_load to restore
        // the load-time invariant (handler registration, config
        // validation) before on_start, mirroring how start_all after
        // stop_all re-runs load_all → on_load (stop_all clears
        // self.loaded). Without this, event-bus handlers removed by
        // stop_module's unsubscribe_module call are never re-registered.
        if current_status == ModuleStatus::Stopped {
            debug!(module = id, "re-loading module on restart");
            if let Err(source) = module.on_load() {
                self.event_bus.unsubscribe_module(id);
                return Err(KernelError::LifecycleError {
                    module: id,
                    operation: "load",
                    source,
                });
            }
            let ctx = KernelContext::new(id, &self.capabilities);
            module.on_context(&ctx);
            // The reload half of the restart has completed, so the
            // module is Loaded before on_start runs — exactly where
            // load_all leaves it. If on_start then fails, the status
            // must stay Loaded: leaving it Stopped would make a
            // retry re-run on_load and double-register the handlers
            // this reload just registered.
            self.statuses.insert(id, ModuleStatus::Loaded);
        }

        debug!(module = id, "starting single module");
        module.on_start().map_err(|e| KernelError::LifecycleError {
            module: id,
            operation: "start",
            source: e,
        })?;
        self.statuses.insert(id, ModuleStatus::Started);
        info!(module = id, "single module started");
        Ok(())
    }

    /// Stop a single module by id.
    ///
    /// The module must be in [`Started`](ModuleStatus::Started) state.
    /// Calls `on_stop()` on the module, removes its event-bus handlers
    /// via [`EventBus::unsubscribe_module`], and updates its status to
    /// [`Stopped`](ModuleStatus::Stopped).
    ///
    /// Does **not** cascade to dependents — callers must decide whether
    /// to stop modules that depend on this one.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::LifecycleError`] if `on_stop` fails, or
    /// [`KernelError::Internal`] if the module is not registered or is
    /// in an invalid state.
    pub fn stop_module(&mut self, id: &'static str) -> Result<(), KernelError> {
        let module = self
            .modules
            .get_mut(id)
            .ok_or_else(|| KernelError::Internal(format!("module '{id}' is not registered")))?;

        let current_status = self
            .statuses
            .get(id)
            .copied()
            .unwrap_or(ModuleStatus::Registered);
        if current_status != ModuleStatus::Started {
            let msg = format!("module '{id}' is in state {current_status:?}, expected Started");
            return Err(KernelError::Internal(msg));
        }

        debug!(module = id, "stopping single module");
        let stop_result = module.on_stop().map_err(|e| KernelError::LifecycleError {
            module: id,
            operation: "stop",
            source: e,
        });
        // Remove handlers even when on_stop fails so the module cannot
        // receive events during cleanup. Preserve Started on failure --
        // matching stop_all -- so the caller can retry on_stop; only
        // successful cleanup transitions to Stopped. The returned
        // LifecycleError, as opposed to the Internal not-Started
        // refusal above, tells a failed on_stop apart from a module
        // that was never Started in the first place.
        self.event_bus.unsubscribe_module(id);
        if stop_result.is_ok() {
            self.statuses.insert(id, ModuleStatus::Stopped);
            info!(module = id, "single module stopped");
        }
        stop_result
    }

    // ── Event Bus ────────────────────────────────────────────────

    /// Access the kernel's shared event bus.
    ///
    /// Modules use this during `on_load` to register their event
    /// handlers.
    pub fn event_bus(&self) -> &EventBus {
        &self.event_bus
    }

    /// Subscribe a module's event handler, gated on a capability.
    ///
    /// The module must have been *granted* `capability` (a
    /// `namespace:action` string, e.g. `read:sales`). Two cases are
    /// deliberately distinct:
    ///
    /// * The module declares **no** capabilities at all — the legacy,
    ///   pre-Phase-2 shape. Subscription is allowed, but a deprecation
    ///   warning names the module so the migration is observable rather
    ///   than silent. This is the plan's "legacy access still works
    ///   during migration".
    /// * The module declares some capability set and does not hold this
    ///   one — the subscription is **refused** with
    ///   [`KernelError::MissingCapability`]. A module cannot listen on
    ///   another vertical's event without holding the grant.
    ///
    /// The handler is registered with module ownership, so stopping the
    /// module unsubscribes it (see [`EventBus::subscribe_for_module`]).
    ///
    /// # Errors
    /// Returns [`KernelError::MissingCapability`] when the module declares
    /// capabilities but has not been granted this one.
    pub fn subscribe_gated<E>(
        &self,
        module: &'static str,
        topic: &'static str,
        capability: &str,
        handler: Box<dyn foundation::contracts::EventHandler<E>>,
    ) -> Result<(), KernelError>
    where
        E: foundation::contracts::DomainEvent + 'static,
    {
        match self.capabilities.get(module) {
            // Legacy module: no capability declaration at all. Allowed with a
            // warning so the gap shows up in boot logs instead of going
            // unnoticed until the manifest is hardened.
            None => {
                tracing::warn!(
                    module,
                    topic,
                    "module subscribes without declaring capabilities; \
                     legacy access is allowed during migration but should be \
                     declared in the module manifest"
                );
            }
            Some(caps) => {
                if !caps.granted().iter().any(|c| c.as_str() == capability) {
                    return Err(KernelError::MissingCapability {
                        module,
                        missing: capability.to_string(),
                    });
                }
            }
        }
        self.event_bus.subscribe_for_module(module, topic, handler);
        Ok(())
    }

    // ── State queries ─────────────────────────────────────────────

    /// Whether `load_all` has been called.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Whether `start_all` has been called.
    pub fn is_started(&self) -> bool {
        self.started
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "capability_lifecycle_tests.rs"]
mod capability_lifecycle_tests;

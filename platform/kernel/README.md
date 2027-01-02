# platform-kernel

The module system: lifecycle, dependency resolution and the event bus.

- **Package:** `platform-kernel` · **Tier:** `platform/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** `foundation`

## Purpose

The kernel is how the POS becomes modular. A module registers, declares its
dependencies, and the kernel loads and starts the set in dependency order. Modules
talk through the event bus instead of calling each other.

## Public surface

| Item | What it does |
|---|---|
| `Kernel` | Registration, lifecycle (register → load → start → stop) and dependency resolution by topological sort. |
| `ModuleStatus` | Lifecycle state of one module. |
| `EventBus` | Topic-based dispatch for module-to-module events. |
| `ModuleManifest` | JSON manifest parsing and validation, mirroring the JSON Schema. |
| `Capability`, `CapabilityRegistry`, `ModuleCapabilities` | Capability declaration and lookup. |
| `KernelContext` | The context a module receives. |
| `KernelError` | Error type, including `MissingDependency`. |

## Invariants

- **A module missing a declared dependency fails to start** (`MissingDependency`),
  rather than starting in a half-wired state.
- **Registration and capability declaration are boot-phase acts.** After `load_all` completes, `register` refuses a new module (`KernelError::Internal`; duplicate ids still answer `DuplicateModule`; the empty id refuses `KernelError::Internal` — it is reserved as the anonymous event-bus subscription sentinel, so a module registered under it would unsubscribe every anonymous handler when stopped) and capability declarations are refused — `declare_capabilities` logs and ignores, leaving the verified declaration in force, `declare_from_manifest` returns `Internal` — until `stop_all` ends the cycle; a failed load blocks neither, so a missing dependency or ungranted requirement can be fixed and retried.
- **Partial starts are tracked by instance.** Only started services receive `stop`, tracked by service **instance**, so a same-id duplicate that registered late or failed to start never receives `stop`; a service registered after `start_all` queues for the next cycle and is not stopped in this one. A `start_all` retry after a partial failure preserves that progress: modules already `Started` are skipped (not re-`on_start`) and services already started are skipped by instance, so only the unfinished items start. Pinned by `start_all_retry_skips_modules_started_before_a_later_failure` and `start_all_retry_skips_services_started_before_a_later_failure`.
- **A failed `load_all` leaves no live handlers for the failed module.** If `on_load` errors inside `load_all` (including the auto-load inside `start_all`), every event-bus handler registered under that module id — including any registered before the load — is unsubscribed before `KernelError::LifecycleError` (`operation: "load"`) returns, so a half-loaded module never receives events; modules already `Loaded` stay loaded and a retry re-runs only the failed module's `on_load`; a `Loaded` module skipped on that retry is re-delivered its context through `on_context` from the declarations now in force, so a capability redeclaration made while repairing a partial load replaces its grants instead of leaving stale ones (a `Started` module keeps its running context). Pinned by `failed_module_load_removes_its_event_bus_handlers` and `load_retry_redelivers_context_after_capability_redeclaration`.
- **Dependency order is deterministic and shutdown is idempotent.** `Kernel::module_ids` returns ids sorted, with no caller sorting needed (pinned by `module_ids_are_deterministic_without_caller_sorting`). Among modules whose dependencies are satisfied the smallest id loads/starts first, and missing-dependency/circular errors name modules in id order. `stop_all` never re-stops an already-`Stopped` module (handlers still unsubscribed), and restarting a stopped module via `start_module` — or via `start_all`, which reloads any `Stopped` module the same way before `on_start` — re-runs `on_load` and re-delivers the capability context through `on_context`. Once that reload half completes the module is `Loaded` before `on_start` runs, so if `on_start` then fails the module stays `Loaded` and a retry goes straight to `on_start` without re-running `on_load` and double-registering the handlers the reload just registered; an `on_load` failure itself leaves the module `Stopped`, so its retry does reload; that failure also unsubscribes every handler under the module id — on both the `start_module` and `start_all` reload paths — so a half-reloaded module receives no events behind the error. Pinned by `failed_restart_start_leaves_module_loaded_so_retry_does_not_reload`, `failed_single_module_restart_cleans_up_owned_handlers`, and `failed_start_all_reload_removes_owned_handlers`.
- **Failed stops stay retryable; restart refuses over an incomplete shutdown.** A module whose `on_stop` errors — in `stop_module` or `stop_all` — keeps its `Started`/`Loaded` status (handlers still unsubscribed, error returned), so a later `stop_module`/`stop_all` retries only the failures; only a successful `on_stop` marks `Stopped`. After such a `stop_all`, `start_all` refuses `KernelError::Internal` while any module remains `Started` rather than restarting over it. Failed service stops likewise stay tracked and retryable, and an intervening `start_all` refuses `KernelError::Internal` outright while any service remains started — nothing restarts and no cleanup runs until a retrying `stop_all` succeeds. Pinned additionally by `start_all_refuses_when_shutdown_left_a_service_started`. Pinned by `stop_all_retries_a_module_that_failed_to_stop`, `stop_module_failure_remains_started_and_unsubscribes`, `start_all_refuses_when_shutdown_left_a_module_started`.
- **The event bus cannot deadlock on a reentrant handler.** The handler list is
  snapshotted under a short-lived read lock.
- **Unsubscribing mid-dispatch skips not-yet-run handlers.** `publish` snapshots the handler list, but `unsubscribe_module` flips each snapshotted entry's active flag, so that module's handlers not yet invoked are skipped (a handler already running completes; other modules continue). Pinned by `unsubscribed_module_is_not_started_after_unsubscribe_returns`.
- **Capabilities have exactly one separator.** `Capability::parse` rejects empty halves and extra `:` separators (`read:sales:extra`, `read:sales:`), matching manifest validation. Pinned by `parse_rejects_extra_namespace_action_separators` and `declare_from_manifest_rejects_a_capability_with_multiple_colons`.
- **A panicking handler does not take the process down** (`catch_unwind`), and
  poison is recovered through `into_inner`.
- **Manifest versions are strict SemVer core:** leading-zero components
  (`01.0.0`) refuse validation; every production manifest must declare at
  least one capability (test-enforced), though the runtime still tolerates an
  empty declaration on the legacy path.
- `#![deny(unsafe_code)]` at the crate root.

## How to test

```bash
cargo test -p platform-kernel
```

## Related

- [`foundation/README.md`](../../foundation/README.md) — the `Module`, `Service` and `EventHandler` traits.
- [`docs/architecture/module-boot-sequence.md`](../../docs/architecture/module-boot-sequence.md) — the boot order.
- [`docs/architecture/module-namespace-firewall.md`](../../docs/architecture/module-namespace-firewall.md) — what a module may reach.
- [`docs/decisions/2026-01-15-module-system-design.md`](../../docs/decisions/2026-01-15-module-system-design.md) — the design decision.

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
- **Dependency order is deterministic and shutdown is idempotent.** Among modules whose dependencies are satisfied the smallest id loads/starts first, and missing-dependency/circular errors name modules in id order. `stop_all` never re-stops an already-`Stopped` module (handlers still unsubscribed), and restarting a stopped module via `start_module` — or via `start_all`, which reloads any `Stopped` module the same way before `on_start` — re-runs `on_load` and re-delivers the capability context through `on_context`. Once that reload half completes the module is `Loaded` before `on_start` runs, so if `on_start` then fails the module stays `Loaded` and a retry goes straight to `on_start` without re-running `on_load` and double-registering the handlers the reload just registered; an `on_load` failure itself leaves the module `Stopped`, so its retry does reload. Pinned by `failed_restart_start_leaves_module_loaded_so_retry_does_not_reload`.
- **Failed stops still tear down, and failed service stops stay retryable.** `stop_module` whose `on_stop` errors still unsubscribes the module's handlers and leaves it `Stopped`, returning the error — a failed cleanup never leaves a module receiving events. In `stop_all`, only services that stopped successfully leave the started set; a service whose `stop` failed stays tracked, so the next `stop_all` retries it and an intervening `start_all` does not re-start it.
- **The event bus cannot deadlock on a reentrant handler.** The handler list is
  snapshotted under a short-lived read lock.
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

<!-- Audited — full stamp history: docs/records/audits/architecture-module-boot-sequence-audit-stamps.md -->

# Module Boot Sequence

<!-- Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · Repaired: (1) the title read "(Phase 2)" while Phase 4 has landed — retitled, with a historical-scope note above; (2) the "Raw connection access" bullet described `NamespacedStore::raw` in the present tense while the very next paragraph said it was removed 2026-10-03, and `fn raw` no longer exists in `crates/kasirmu-core/src/db/namespaced.rs` (0 hits) — rewritten to past tense. Path references repointed this pass: `docs/architecture/phase2-implementation-tickets.md` and `namespaced-store-api-draft.md` -> `docs/records/superseded/` (both verified present). · Repaired against branch `0.0.41` at `134aaed1b`. -->


<!-- Historical scope: written at Phase 2, and the body below still describes that state. Phase 4 has
     since landed (namespace governance runs `--strict` in the `namespace governance` step of
     `scripts/check.sh`; capability parity is the `capability parity` step), so read the Phase-2
     markers as the snapshot they are. Re-anchored 2026-12-08 (codebase-docs): these were line
     numbers (`:845`/`:868`, then `:872`/`:895`) and every docs step added above them shifted the
     pair again — the step NAME is the contract, the line is not. Corrected 2026-10-08: the `raw()`
     bullet is now past tense, matching the removal the next paragraph already recorded.
     RE-MEASURED 2026-10-25 (round 224): both coordinates had drifted. `:777` is a comment above the
     gate-completeness step and `:768` is a comment above the gate-roster self-test, so the sentence
     was citing two comments. `check-cite-lines.py` reported the first as DRIFTED and the second was
     caught by reading it: the checker grades a citation only when a backticked SYMBOL nearby names
     the thing, and `--strict` is not named on the line, so `:768` graded as OK against whatever
     symbol it borrowed. Both are now the step lines that actually run the two gates. -->

<!-- Re-verified 11-10-26: every line anchor above was re-read at HEAD and ELEVEN had drifted
     (lifecycle.rs load_all 234->267, resolve_dependencies 487->520, verify_capabilities 245->278,
     the pre-loop check 247->280, on_load 270->303, KernelContext 280->313, on_context 281->314,
     start_all 299->332, stop_all 374->407, subscribe_gated 696->729; contracts.rs on_context
     88->102). The SEQUENCE and every symbol name are unchanged — only the coordinates moved as
     the files grew. The narrative is otherwise accurate: register/declare/load/start all exist at
     the named functions. -->

This page describes what actually happens between `init_module_system` being
called and the first domain event being delivered, naming the real functions and
line anchors on the commit that landed Phase 2. It is the narrative companion to
the machine-checked rules in `docs/architecture/module-namespace-governance.md`
and to the tickets in `docs/records/superseded/phase2-implementation-tickets.md`.

## 1. The sequence at a glance

```
init_module_system(kernel, db_path)          platform/startup/src/lib.rs:110
  │
  ├─ register 15 modules                     platform/startup/src/lib.rs:151-173
  │    Kernel::register                      platform/kernel/src/kernel/lifecycle.rs:85
  │
  ├─ declare the wiring owner's capabilities platform/startup/src/lib.rs:183
  │    Kernel::declare_capabilities          platform/kernel/src/kernel/lifecycle.rs:173
  │
  ├─ load_all                               platform/startup/src/lib.rs:185
  │    │  Kernel::load_all                   platform/kernel/src/kernel/lifecycle.rs:340
  │    ├─ resolve_dependencies (topo sort)   platform/kernel/src/kernel/lifecycle.rs:727
  │    ├─ verify_capabilities (FAIL FAST)    platform/kernel/src/kernel/lifecycle.rs:351
  │    ├─ per module, in order:
  │    │    on_load                          platform/kernel/src/kernel/lifecycle.rs:393
  │    │    on_context(KernelContext)        platform/kernel/src/kernel/lifecycle.rs:407
  │    └─ finish
  │
  ├─ start_all                              platform/startup/src/lib.rs:186
  │    Kernel::start_all                    platform/kernel/src/kernel/lifecycle.rs:425
  │    per module, in order: on_start
  │
  ├─ subscribe_gated (12 sites)             platform/kernel/src/kernel/lifecycle.rs:1006
  │    KernelError::MissingCapability on an ungranted topic
  │
  └─ init_pending_sale_reaper               platform/startup/src/lib.rs:372
```

## 2. Registration

`init_module_system` (`platform/startup/src/lib.rs:110`) registers the 15 vertical
modules with `Kernel::register` (`platform/kernel/src/kernel/lifecycle.rs:85`) in a
fixed order (`platform/startup/src/lib.rs:151-173`). Registration is deterministic
by construction: the calls are literal, in source order, and the kernel rejects a
duplicate id with `KernelError::DuplicateModule`, and refuses the empty id with `KernelError::Internal` — the empty id is reserved as the anonymous event-bus subscription sentinel (`platform/kernel/src/kernel/lifecycle.rs:92`), so a module registered under it would unsubscribe every anonymous handler when stopped; the manifest door rejects it too. Registration is a boot-phase act: after `load_all` completes, `register` refuses a new module with `KernelError::Internal` (duplicates still answer `DuplicateModule`) until `stop_all` ends the cycle; a failed load does not block registration, so a missing dependency can be fixed and retried. Which modules exist is pinned
against `modules/*/manifest.json` by `every_module_manifest_is_registered`
(`platform/startup/src/startup_tests.rs`).

## 3. Capability declaration

Before loading, `init_module_system` declares the *wiring owner's* capabilities
(`platform/startup/src/lib.rs:183`): the event-handler subscriptions in this crate
are owned by the `startup` identity (`STARTUP_WIRING_OWNER`,
`platform/startup/src/lib.rs:83`) rather than by a vertical module. The four topics
it may listen on are named once in `STARTUP_WIRING_CAPABILITIES`
(`platform/startup/src/lib.rs:90`): `subscribe:sale.completed`,
`subscribe:product.created`, `subscribe:stock.adjusted`, `subscribe:settings.updated`.
Each is declared as both required and granted via `Kernel::declare_capabilities`
(`platform/kernel/src/kernel/lifecycle.rs:173`). A module that wants to subscribe
must make the same declaration in its manifest `capabilities` list. Declaration is likewise boot-phase: after `load_all`, `declare_capabilities` logs and ignores a late declaration (the verified declaration stays in force) and `declare_from_manifest` returns `KernelError::Internal`, until `stop_all`.

## 4. Dependency sort and the capability check

`Kernel::load_all` (`platform/kernel/src/kernel/lifecycle.rs:340`) first resolves
the dependency graph with `resolve_dependencies`
(`platform/kernel/src/kernel/lifecycle.rs:727`) — a Kahn topological sort over the
`dependencies` each module returns (`foundation/src/contracts.rs:64`). A missing
dependency is `KernelError::MissingDependency`; a cycle is
`KernelError::CircularDependency`. A dependency's `on_load`/`on_start` always runs
before its dependents'. The order is deterministic: among modules whose dependencies are all satisfied, the smallest id resolves first, so load/start order never varies with hash-map iteration; errors are deterministic too — a missing dependency names the first module in id order and a cycle error lists the unresolved ids sorted.

Immediately after the sort, and **before any `on_load` runs**, `load_all` calls
`verify_capabilities` (`platform/kernel/src/kernel/lifecycle.rs:351`). This is the
fail-fast point: a module that declared a required capability it was not granted
stops the boot with `KernelError::MissingCapability { module, missing }` naming
both. Because the check runs before the load loop
(`load_all` at `platform/kernel/src/kernel/lifecycle.rs:340`), a half-loaded system never exists.
An empty registry is not an error; a module that declares nothing is simply
unconstrained (the legacy path, §7).

## 5. Load, context, and start

For each module in dependency order, `load_all` calls `on_load`
(`platform/kernel/src/kernel/lifecycle.rs:393`), then builds a `KernelContext` <!-- dead-ref: ok: cites the CALL SITE of on_load/stop_all, verified 2026-10-19; the definition line is a different number -->
scoped to that module (`platform/kernel/src/kernel/lifecycle.rs:406`) and hands it
over through `Module::on_context` (`platform/kernel/src/kernel/lifecycle.rs:407`).
`on_context` is a default no-op on the `Module` trait
(`foundation/src/contracts.rs:102`), so existing modules compile unchanged; a module
that needs a platform service overrides it. The context is the `dyn`-compatible
`ModuleContext` trait (`foundation/src/contracts.rs:35`); `load_all` skips a module
already in `Loaded` or `Started` status, which keeps a retry idempotent and ensures a stray `load_all` after `start_all` neither re-runs `on_load` nor demotes a started module back to `Loaded`. A `Loaded` module skipped on such a retry is re-delivered its context through `on_context` built from the declarations now in force, so a capability redeclaration made while repairing a partial load replaces its grants instead of leaving stale ones; a `Started` module keeps its running context, and neither status re-runs `on_load`. Pinned by `load_retry_redelivers_context_after_capability_redeclaration`. If a module's `on_load` fails, `load_all` unsubscribes every handler under that module's id before returning the `LifecycleError`, so the failed module receives no events behind the error and a retry re-registers from clean.

`Kernel::start_all` (`platform/kernel/src/kernel/lifecycle.rs:425`) then calls
`on_start` in the same order, auto-loading first if needed. `stop_all`
(`platform/kernel/src/kernel/lifecycle.rs:555`) runs `on_stop` in reverse, but never re-stops a module already in `Stopped` state (by an earlier `stop_all` or `stop_module`) in either the ordered or the fallback path — shutdown is idempotent, and the already-stopped module's handlers are still unsubscribed. A module whose `on_stop` errors keeps its `Started`/`Loaded` status (handlers still unsubscribed, first error returned), so a later `stop_all`/`stop_module` retries only the failures, and `start_all` refuses `KernelError::Internal` while any module remains `Started` after such an incomplete shutdown rather than restarting over it. Restarting a single stopped module via `start_module` (`platform/kernel/src/kernel/lifecycle.rs:852`) re-runs `on_load` and re-delivers the capability context through `on_context` (`platform/kernel/src/kernel/lifecycle.rs:905`), mirroring `load_all`, so a module that resets state in `on_load` does not restart holding no grants. If that reload `on_load` fails, the module's handlers are unsubscribed before the `LifecycleError` returns, on the `start_all` reload path as well. <!-- dead-ref: ok: cites the CALL SITE of on_load/stop_all, verified 2026-10-19; the definition line is a different number -->

## 6. Gated subscriptions

Handler wiring does not use the raw bus. Each of the 12 subscription sites calls
`Kernel::subscribe_gated`
(`platform/kernel/src/kernel/lifecycle.rs:1006`) with the module id, topic, and the
`subscribe:<event>` capability it needs:

```rust
k.subscribe_gated::<SaleCompleted>(
    STARTUP_WIRING_OWNER,
    "sale.completed",
    "subscribe:sale.completed",
    Box::new(SaleSyncEnqueuer::new(handler_conn.clone())),
)?;
```

The gate has three outcomes:

1. the module declares capabilities and holds the grant — the handler is
   registered under module ownership, so stopping the module unsubscribes it;
2. the module declares capabilities and does **not** hold the grant — the
   subscription is refused with `KernelError::MissingCapability`;
3. the module declares nothing — the subscription is allowed, and a deprecation
   warning names the module (the legacy path, §7).

The capability vocabulary (`namespace:action`) is the plan's: `read:<module>`,
`write:<module>`, `subscribe:<event>`, `use:reporting_facade`. A three-segment spelling such as `use:lua_hook:<name>` is not a valid capability — exactly one separator is allowed. `Capability::parse` (`platform/kernel/src/capability.rs:29`) rejects anything that is not `<namespace>:<action>` with non-empty parts and no extra `:`;
`CapabilityRegistry::verify_all`
(`platform/kernel/src/capability.rs:164`) reports the first unsatisfied module in
id order.

## 7. The compatibility window

Two compatibility doors are open on purpose, and both log rather than silently
pass:

- **Undeclared capabilities.** A module whose manifest declares none still
  boots at runtime (legacy path); its gated subscriptions take outcome 3 above
  and each logs a deprecation warning naming the module. But no production
  module may use it: every `modules/*/manifest.json` must declare at least one
  capability, enforced by `every_manifest_declares_at_least_one_capability`
  (`platform/kernel/tests/module_manifests.rs:197`), so an empty list can no
  longer silently skip capability enforcement for a shipped module.
- **Raw connection access (REMOVED).** `NamespacedStore::raw`
  (`crates/kasirmu-core/src/db/namespaced.rs`) used to run the namespace check and
  return the SQL unchanged — an escape hatch that let the Phase 1 code keep
  compiling while it migrated. It no longer exists in the file (P4.3, 2026-10-03).
  `Grants` has no `write` field, so there is no sanctioned cross-namespace write
  to open.

Phase 4 closes both: `raw()` was **removed 2026-10-03** (P4.3) and strict namespace enforcement
(reject unauthorised cross-namespace access) replaces the soft posture. The
frozen record of what is tolerated until then is
`scripts/namespace-governance-baseline.json`, checked by
`scripts/verify/verify-namespace-governance.py`.

## 8. Where each piece is tested

| Behaviour | Test |
|-----------|------|
| A required-but-ungranted capability fails the boot path, naming module + capability | `platform/startup/tests/boot_capability.rs` (`boot_fails_when_a_required_capability_is_ungranted`) |
| The same module loads once granted | `platform/startup/tests/boot_capability.rs` (`boot_succeeds_once_the_requirement_is_granted`) |
| Boot is deterministic across two runs | `platform/startup/tests/boot_capability.rs` (`real_boot_is_deterministic_across_two_runs`) |
| A foreign read without a grant is refused at the store boundary | `platform/startup/tests/boot_capability.rs` (`namespaced_store_refuses_a_foreign_read_without_a_grant`) |
| An ungranted subscription is refused; a granted one is accepted; undeclared is allowed | `platform/startup/src/startup_tests.rs` (P3 tests) |
| The registry fails fast and names the first unsatisfied module | `platform/kernel/src/capability_tests.rs`, `platform/kernel/src/kernel/capability_lifecycle_tests.rs` |
| Manifest ids match the registered set | `platform/startup/src/startup_tests.rs` (`every_module_manifest_is_registered`) |
| Every production manifest declares a capability | `platform/kernel/tests/module_manifests.rs` (`every_manifest_declares_at_least_one_capability`) |

## 9. Firewall completion criteria

What the namespace firewall as a whole now guarantees — and the one named runtime gap
(P4.1 partial) — is stated on one page:
[`module-namespace-firewall.md`](module-namespace-firewall.md).

## References

- `docs/records/superseded/phase2-implementation-tickets.md` — the P1–P5 tickets
- `docs/architecture/module-namespace-governance.md` — the soft-governance rules
- `docs/records/superseded/namespaced-store-api-draft.md` — the store design
- `platform/kernel/src/kernel/lifecycle.rs` — register / declare / verify / load / start
- `platform/kernel/src/capability.rs` — the capability vocabulary and registry
- `foundation/src/contracts.rs` — `Module`, `ModuleContext`, `EventHandler`
- `platform/startup/src/lib.rs` — the real boot path
- `scripts/verify/verify-namespace-governance.py` — the checker

---

> last audited 21-12-26 by docs-auditor

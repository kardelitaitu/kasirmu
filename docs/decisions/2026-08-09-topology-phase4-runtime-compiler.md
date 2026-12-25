<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-topology-phase4-runtime-compiler-audit-stamps.md -->

# ADR: Topology Phase 4 — Runtime Route Compiler

**Date:** 2026-08-09
**Status:** Implemented

## Problem

The topology Apply flow persisted semantic wires only inside the editor diagram. Runtime code had no stable artifact containing operational routes, so a valid stock, transfer, ticket, hardware, or Restaurant POS → KDS connection could be visually correct while runtime adapters had nothing to consume.

## Decision

Every topology save now compiles non-location semantic wires into a branch-scoped runtime plan:

```text
oz-pos/topology-runtime/<branch-id>
```

The unscoped compatibility path is `oz-pos/topology-runtime`. Each route stores only stable runtime fields:

- wire ID;
- source workspace/instance ID;
- target workspace/instance ID;
- source and target semantic port IDs;
- relationship type.

Canvas coordinates, display names, labels, and geometric anchors are intentionally excluded. The diagram and runtime plan are written in the same SQLite transaction, and saving an empty operational graph replaces the prior plan with an empty route list so removed wires do not remain active in the runtime artifact.

The compiler runs after semantic and structural validation, so direct IPC callers cannot inject invalid runtime routes. Branch-scoped keys preserve the Phase 1 isolation guarantee.

## Follow-up

> **Closed (2026-10-11, docs-auditor).** The consumer this section asks for now
> exists, so read it as a record of what was open when the phase landed rather
> than as a live item: `runtime_kds_target_instances(plan, source_instance_id)`
> and `resolve_runtime_kds_plan(conn, store_id)` in
> `crates/kasirmu-bridge/src/kds.rs:33,63` are exactly the "KDS ticket target
> selection" consumer named here, reading the plan under the same
> `oz-pos/topology-runtime/<store_id>` key the compiler writes
> (`kds.rs:67`). The literals MUST stay byte-identical across the two files
> (`kds.rs:26` says so). The end-to-end behavior test is present too — see the
> stress/integration suites under `crates/kasirmu-bridge/src/topology/`.

Runtime adapters still need to consume the compiled plan. The next runtime slice should connect one consumer, beginning with KDS ticket target selection or inventory route resolution, and add an end-to-end behavior test.

## Verification

- Runtime-plan compilation test covers Restaurant POS → KDS operation routing.
- Branch isolation test covers separate runtime keys for separate branches.
- Rust topology tests and formatting pass.

> last audited 11-10-26 by docs-auditor

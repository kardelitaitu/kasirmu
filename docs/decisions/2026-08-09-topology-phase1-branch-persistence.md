<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-topology-phase1-branch-persistence-audit-stamps.md -->

# ADR: Topology Phase 1 — Branch-Scoped Persistence

**Date:** 2026-08-09
**Status:** Implemented

## Problem

Topology diagrams were persisted under one global `oz-pos/topology` settings key. Selecting a different Branch Location changed the editor view, but saving one branch could overwrite the diagram for every other branch.

## Decision

Branch-aware topology commands derive a dedicated settings key:

```text
oz-pos/topology/<branch-id>
```

The UI passes the active branch through load and Apply IPC calls. The backend validates the branch identifier, persists the diagram under that branch key, and rejects an Apply when the requested branch differs from the semantic Branch Location in the graph.

> *Re-verified coordinates (2026-10-11, docs-auditor):* the unscoped key is
> `pub const TOPOLOGY_SETTING_KEY: &str = "oz-pos/topology"` at
> `crates/kasirmu-bridge/src/topology/model.rs:257`; the test-only legacy writer that
> serialises under it is documented at
> `apps/desktop-tauri/src/commands/topology/persistence.rs:231-240`; and the
> `store_profile_id` ownership gate that refuses a legacy diagram belonging to
> another branch is `crates/kasirmu-bridge/src/topology/persistence.rs:726`
> ("Branch Location references unknown store_profile_id"). Apply recovery journals
> under `TOPOLOGY_APPLY_RECOVERY_KEY` (`model.rs:261`, "oz-pos/topology/apply-recovery"),
> written and cleared at `persistence.rs:488`/:496 and read back at :512/:539.

The old unscoped key remains available for compatibility with legacy callers. A legacy diagram is read for a branch only when its canonical `store_profile_id` proves that it belongs to that branch; ambiguous geometry is never copied into a branch by guesswork.

Apply recovery journals the branch identity so compensation restores the same branch-specific key after a failed cross-database mutation.

## Verification

- UI IPC contract tests cover branch arguments.
- The editor passes the active branch to topology loading.
- TopologyScreen passes the selected branch to Apply.
- Rust unit tests cover key isolation, invalid key characters, legacy branch matching, and the Tauri command round trip.
- `cargo test -p kasirmu-bridge topology::persistence::topology_persistence_tests --lib`
- `cargo test -p kasirmu-bridge topology::model::topology_command_tests --lib`
- `npm run test -- src/__tests__/api-ipc-contract.test.ts src/__tests__/TopologyScreen.test.tsx`
- `npm run typecheck`
- `npm run lint -- --quiet`

> last audited 11-10-26 by docs-auditor

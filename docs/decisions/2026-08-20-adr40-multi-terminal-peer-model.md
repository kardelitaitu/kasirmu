---
num: 40
area: topology
title: ADR #40: Multi-Terminal Peer Model
status: Implemented (2026-08-20)
---

<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-20-adr40-multi-terminal-peer-model-audit-stamps.md -->

# ADR #40: Multi-Terminal Peer Model

**Status:** Implemented (2026-08-20)
**Date:** 2026-08-20
**Author:** Architecture Team & kasir.mu Contributors
**Tags:** multi-terminal, peer-model, session, topology, KDS

---

## Context

kasir.mu already supports multiple POS terminals through its existing
multi-store scoping (ADR #7) and terminal registration system. However,
the peer-terminal model was implicit — documented only through code
conventions rather than an explicit architectural record.

This ADR formalizes the multi-terminal peer model and documents the
verification results from testing 15 concrete multi-terminal scenarios at the time of writing
(the suite has since grown to 22 — see **Test Coverage**; the count is a dated reading, not an
invariant).

**Key facts verified against the schema and codebase:**

| Claim | Evidence | Status |
|-------|----------|--------|
| Terminals are peers within a store | `terminals.bound_store_id` allows multiple terminals per store | ✅ Verified |
| Sessions carry terminal_id | `SessionContext.terminal_id` set during `staff_login` | ✅ Verified |
| Shifts are terminal-isolated | `shifts.terminal_id TEXT REFERENCES terminals(id)` | ✅ Verified |
| Cash payouts are terminal-isolated | `cash_payouts.shift_id → shifts.terminal_id` (indirect) | ✅ Verified |
| Inventory is shared (by design) | `inventory` has no terminal_id; qty is global per product | ✅ Verified |
| Held carts are workspace-instance-isolated | `active_carts` uses workspace_instance_id | ✅ Verified |
| Stock concurrency is safe | `inventory.qty CHECK (qty >= 0)` prevents negative stock | ✅ Verified |
| Reporting can filter by terminal | `sales.user_id` and `shifts.terminal_id` available for grouping | ✅ Verified |

---

## Decision

### 1. Peer Terminal Model

Multiple Retail POS terminals operate as **equal peers** within the same
store. There is no hierarchical relationship between terminals.

**Isolation model:**

| Data Type | Isolation Mechanism | Scope |
|-----------|-------------------|-------|
| Product catalog | Global within store | Shared |
| Inventory levels | `product_id` PK | Shared |
| Customer data | `store_id` | Shared |
| Shift information | `terminal_id` | Terminal-isolated |
| Cash payouts | `shift_id → terminal_id` | Terminal-isolated |
| Held carts | workspace_instance_id | Workspace-isolated |
| Sales | `terminal_id` in sale record | Per-sale |
| KDS orders | `store_id` | Shared |

### 2. Session Scoping

Each terminal runs its own process with its own `AppState`. At startup,
the terminal is identified by `device_id` (hostname) and mapped to a
`terminal_id`. The session carries `terminal_id` for all API calls.

```
(terminal_id, store_id) → unique terminal instance within a store
```

### 3. Stock Concurrency

Two terminals selling the last unit simultaneously:
1. Both read `inventory.qty = 1`
2. First to commit wins: `UPDATE inventory SET qty = qty - 1` → qty = 0
3. Second gets `CHECK (qty >= 0)` constraint violation → rollback
4. Business error: "insufficient stock"

SQLite's row-level locking and CHECK constraints provide safe concurrency
without application-level locks.

### 4. Topology Peer Grouping

Workspace nodes in the topology editor support an optional `peerGroup`
metadata field for visual grouping of multi-POS terminals. This is
backward-compatible (optional, stored in existing `metadata` JSON).

### 5. KDS Multi-Device Routing

KDS devices register with `station_ids` mapping to product `kitchen_zone`
values. The routing engine (`resolve_kds_targets`) maps SKU → kitchen_zone
→ device station_ids using a 3-phase approach. *(Located at HEAD in
`crates/kasirmu-lan/src/kds_sync.rs` and `crates/kasirmu-bridge/src/kds_routing.rs`;
this record named no path, and the engine has since been split across the LAN
and bridge crates.)*
1. Station-targeted: only devices whose `station_ids` contain the zone
2. Broadcast: if no station-targeted device, all active devices
3. Catch-all: inactive devices excluded

---

## Consequences

### Positive

- **Zero migration required**: Existing deployments continue unchanged
- **Proven infrastructure**: Uses existing terminal registration, session
  scoping, and SQLite concurrency
- **Tested**: **22** multi-terminal test cases (measured 2026-10-11; the
  record said 17, and the suite has grown since) covering shift isolation, cash
  drawer isolation, concurrent stock, held cart isolation, reporting, and
  KDS routing
- **Backward compatible**: peer_group metadata is optional; all existing
  integrations remain compatible

### Negative

- **Held cart limitation**: Two terminals sharing the same workspace
  instance would see each other's held carts. Mitigated by each terminal
  using a unique workspace instance in practice.
- **No cross-terminal cart transfer**: A cart held on Terminal A cannot be
  restored on Terminal B. This is by design — each terminal manages its
  own held carts.

### Risks

- **Network partitions**: Terminals operate independently during
  partitions. Stock may diverge temporarily until sync reconciles. This
  is the expected offline-first behavior.

---

## Implementation

> **Path correction (2026-10-11).** This section named the pre-restructure crate and app
> directories (`crates/oz-core/`, `apps/desktop-client/`). Neither exists: the workspace was
> renamed to `kasirmu-*` and the Tauri shells are `apps/desktop-tauri` and `apps/mobile-tauri`.
> The list below is repointed to the files that carry the same code today — the decision itself
> is unchanged, and the entries are the record of where its implementation lives. Re-derive:
> `ls crates/kasirmu-core/src/{session.rs,db/terminals.rs,db/shifts.rs,db/sales.rs}`.

### Backend Files

- `crates/kasirmu-core/src/session.rs` — SessionContext with terminal_id
- `crates/kasirmu-core/src/db/terminals.rs` — Terminal registration, binding
- `crates/kasirmu-core/src/db/shifts.rs` — Terminal-isolated shifts
- `crates/kasirmu-core/src/db/sales.rs` — Sale completion with terminal_id
- `apps/desktop-tauri/src/state.rs` — Terminal ID resolution at startup
- `apps/desktop-tauri/src/commands/pos.rs` — Terminal-scoped POS operations
- `apps/desktop-tauri/src/commands/terminals.rs` — Terminal CRUD

### Frontend Files

- `ui/src/features/locations/NodeTopologyEditor.tsx` — peer_group inspector field
- `ui/src/features/locations/topologyNodeCard.tsx` — peer_group badge rendering

### Test Coverage

**22** multi-terminal test cases in `crates/kasirmu-core/src/db/multi_terminal_tests.rs`
(recounted 2026-10-11: 22 `#[test]`/`#[tokio::test]` functions; the record listed 14 and
said 17). The fourteen the record enumerated are all still present and still pass by name,
starting with `two_terminals_bound_to_same_store`; the suite has since gained the
integration, e2e and edge-case cases named below. Re-derive:
`grep -c '#\[tokio::test\]\|#\[test\]' crates/kasirmu-core/src/db/multi_terminal_tests.rs`.

1. Two terminals bound to same store
2. Terminal listing shows all per store
3. Shift isolation between terminals
4. Cash payout isolated by shift
5. Concurrent sale — last unit, second fails
6. Concurrent sale — sufficient stock, both succeed
7. Held cart isolated by workspace instance
8. Inventory shared across terminals
9. Stock never goes negative
10. Report can filter by terminal
11. Report aggregates across terminals
12. KDS order routed from any terminal
13. Same user login on two terminals
14. Terminal crash loses unsaved cart

**Added since the record was written** (present at HEAD, listed so the count reconciles):
`same_user_opens_shift_on_both_terminals`, `integration_full_multi_terminal_workflow`,
`integration_kds_routing_from_multiple_terminals`, `integration_held_cart_same_workspace_shared`,
`integration_terminal_deactivation`, `integration_stock_not_deducted_on_payment_mismatch`,
`e2e_three_terminal_restaurant`, `e2e_network_partition_stock_visibility`.

> last audited 11-10-26 by docs-auditor

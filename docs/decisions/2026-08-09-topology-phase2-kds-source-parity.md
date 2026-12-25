<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-topology-phase2-kds-source-parity-audit-stamps.md -->

# ADR: Topology Phase 2 — KDS Operation Source Parity

**Date:** 2026-08-09
**Status:** Implemented

## Problem

The editor pairing table allowed `location-out → operation-in`, and both frontend and backend validation accepted any `generic → operation-in` wire for a KDS. This allowed a Branch Location or a non-restaurant workspace to appear operationally connected to a KDS, even though the intended contract is Restaurant POS `operation-out → operation-in`.

## Decision

A KDS Operation In connection is valid only when:

- the wire relationship is `generic`;
- the source port is `operation-out`; and
- the source workspace has `typeKey = restaurant-pos`.

The Branch Location pairing to `operation-in` is removed. Both the pure frontend contract and the Rust Apply boundary report `invalid-operation-source` for an invalid source, while preserving the existing missing and multiple input errors.

> **Where the Rust rule is actually enforced (2026-10-11, docs-auditor).** This
> record and its siblings describe the boundary as `kasirmu-bridge`'s
> `topology/semantics.rs`. That file is real and is the IPC-boundary adapter —
> `validate_semantic_json` maps a core failure onto the wire error
> (`crates/kasirmu-bridge/src/topology/semantics.rs:39-40`) — but it **delegates**:
> the code that decides `invalid-operation-source` is
> `crates/kasirmu-core/src/topology.rs:761`, and the whole semantic engine lives
> there. So the claim "the Rust Apply boundary reports invalid-operation-source"
> is TRUE; only the named module is one level up the stack from where the rule is
> written. Read `semantics.rs` as the adapter and `kasirmu_core::topology` as the
> engine.

## Verification

- Frontend semantic contract and pairing tests cover invalid sources.
- Rust semantic save tests cover invalid and valid Restaurant POS sources.
- English and Indonesian validation messages remain bundle-parity complete.
- `npm run test -- src/__tests__/topologyCard.test.ts src/__tests__/topologyContract.test.ts`
- `cargo test -p kasirmu-bridge semantic_save_rejects_operation_feed_from_non_restaurant_pos --lib`
- `cargo test -p kasirmu-bridge semantic_save_accepts_kds_operation_feed_from_restaurant_pos --lib`
- `npm run typecheck`
- `npm run lint -- --quiet`

> last audited 11-10-26 by docs-auditor

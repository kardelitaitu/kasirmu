<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-topology-phase6-legacy-wire-hardening-audit-stamps.md -->

# ADR: Topology Phase 6 — Legacy Wire Hardening

**Date:** 2026-08-09
**Status:** Implemented

## Problem

Legacy topology rows may contain only geometric endpoints. Known identities can be migrated safely, but an arbitrary workspace-to-workspace wire has no reliable semantic meaning. The frontend already folded these rows to `legacy-out → legacy-in`, while the backend's legacy compatibility path could still persist them because semantic validation was skipped when no semantic fields were present.

## Decision

Known legacy identities remain loadable and saveable:

- Branch Location → workspace → Location;
- workspace → warehouse → stock routing;
- Restaurant POS → KDS → operation feed;
- KDS → hardware → ticket routing.

> *Test-location correction (2026-10-11, docs-auditor):* the frontend coverage for
> this rule moved. `ui/src/__tests__/NodeTopologyEditor.test.tsx`, named in the
> 2026-09-29 stamp, was **deleted and split** by `20da3835c` ("test(locations):
> split the topology editor suite so vitest can parallelise it") into focused
> suites. In the split, the `ambiguous-legacy-wire` assertions now live in
> `ui/src/__tests__/nodeTopologyEditorWiresAndShortcuts.test.tsx` and
> `nodeTopologyEditorWarehouseAndCanvas.test.tsx` (both reference the code), with
> the contract-level coverage still in `ui/src/__tests__/topologyContract.test.ts`.
> The migration helper that consumes the code is unchanged:
> `ui/src/features/locations/nodeTopologyEditorMigration.ts:103` filters on
> `e.code === 'ambiguous-legacy-wire'`.

All other geometry-only wires with resolvable endpoints are rejected at Apply with `ambiguous-legacy-wire`. The frontend reports a repairable localized message instructing the user to delete and reconnect the wire using labeled ports. The Rust boundary enforces the same rule for direct IPC callers. Unknown endpoints continue to use the existing structural error instead of being misclassified as ambiguous.

## Verification

- Frontend contract test covers an ambiguous legacy workspace-to-workspace wire.
- Rust semantic save test rejects the same wire.
- Existing legacy Branch Location → workspace compatibility remains covered by the topology command suite.
- Rust formatting, i18n lint, and diff checks pass.

> last audited 11-10-26 by docs-auditor

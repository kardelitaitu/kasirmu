# Audit stamps relocated from `docs/decisions/2026-07-20-node-based-store-topology-builder.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 22
area: topology
title: ADR #22: Visual Node-Based Store & Workspace Topology Builder
status: Implemented (2026-07-22) — Amended (2026-07-23)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Fresh full audit; the 2026-09-29 stamp (the file's first) is retained as original evidence inside its merged block below. · MINOR (a dead path inside the Amendment): §B cites `apps/desktop-client/src/commands/topology.rs`; that directory does not exist (the desktop app is `apps/desktop-tauri/`). Added a dated path-status note above the Amendment naming the current locations rather than editing the Amendment text. · VERIFIED AND LEFT ALONE, re-measured: the components this ADR specifies still exist at `ui/src/features/locations/` — `NodeTopologyEditor.tsx` and `TopologyScreen.tsx` are both present, now coordinating ~20 extracted `nodeTopologyEditor*.ts` modules; `ui/src/api/workspaces.ts` exists (the `UpdateInstanceFields` DTO the Amendment cites); `apply_topology_diff` is real and registered (`apps/desktop-tauri/src/lib.rs`, command in `commands/topology.rs` + `topology/commands.rs`); `applyTopologyDiff` is exercised by `ui/src/__tests__/api-ipc-contract.test.ts`. The Amendment's `type_key`-immutability constraint and its archive+recreate path are unchanged and not contradicted by the tree. · NOT re-measured: the ASCII architecture diagram, the interaction behaviour, the tier-entitlement table (whose tier-names the body already marks superseded), and the runtime SVG/animation behaviour — design intent and rendering, neither of which a doc audit can settle. · Prior stamp retained verbatim below. -->

> last audited 20-07-26 by docs-auditor

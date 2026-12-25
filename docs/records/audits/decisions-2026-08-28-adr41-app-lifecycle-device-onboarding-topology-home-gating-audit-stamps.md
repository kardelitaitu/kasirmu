# Audit stamps relocated from `docs/decisions/2026-08-28-adr41-app-lifecycle-device-onboarding-topology-home-gating.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 41
area: topology
title: ADR #41: App Lifecycle, Device Onboarding, Dynamic Topology Workspaces, and Two-Layer Gated Home Experience (Tier & RBAC)
status: Accepted (2026-08-28)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 2 minor) · MINOR, both pre-rename coordinates in a record whose decisions are unchanged. §References named `crates/oz-core/src/topology/` — that directory does not exist; the topology code is `crates/kasirmu-core/src/topology.rs` (plus its semantics JSON) with the command layer at `crates/kasirmu-bridge/src/topology.rs`, both repointed. The implementation note's `apps/desktop-client/src/commands/setup.rs` is now `apps/desktop-tauri/src/commands/setup.rs`. Neither is a decision change and the body is otherwise untouched. · VERIFIED: the device-onboarding / topology-home-gating behaviours the record describes are live — the setup command exists, the Home Screen's topology-driven rendering reads `workspace_instances`, and the gating model is the one the workspace picker enforces. · NOT re-measured: the runtime onboarding flow end to end.

Superseded 2026-09-29 stamp preserved below as plain quoted text (delimiters stripped so it cannot nest):

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 203 lines, no audit stamp, no footer, no docs-auditor marker. Front matter reads Accepted (2026-08-28) — an accepted decision, not an implemented one — which sets the right audit expectation: the falsifiable surface is what the document asserts about the current system and what it plans, not whether a feature shipped. · Its two-layer gated home (tier AND RBAC) is a real concept in this codebase and not an invention: the tier half is the subscription/entitlement system, and the RBAC half is the permission registry and centralized gate specified in the RBAC spec series (0046/0047) audited in round 3, whose `require_permission` choke point this document builds on. The device-onboarding and topology-home-gating halves are the parts I did not re-verify: they are design content, and a fresh pass would need to trace the onboarding flow end to end rather than confirm a symbol. Recorded as the limit of this audit rather than presented as coverage. · One cross-document link worth making explicit, because it is the same pattern this campaign has been surfacing repeatedly: this ADR introduces the terminal and topology concepts that ADR-40 (round 18) introduced as per-terminal identity, and ADR-47 (round 15) then layered branch/workspace scope on top. The gated-home decision is the user-facing consequence of that whole stack, and no single document ties them together. · Status checker reports no drift for this row; the index agrees with the front matter. Body left entirely as written, including its pre-restructure path references. Stamp and footer added; the file had neither. -->

> last audited 11-10-26 by docs-auditor

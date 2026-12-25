# Audit stamps relocated from `docs/decisions/2026-07-10-workspace-type-instance-design.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 4
area: architecture
title: ADR #4: Store-First Tenancy & Workspace Type/Instance Architecture
status: Implemented (2026-07-10)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Full audit on branch 0.0.41. **Repaired:** one correction note under Related recording that (a) the UI components exist but at real paths — WorkspaceContext at ui/src/contexts/, WorkspaceHome at ui/src/features/workspaces/, and AppShell/TabletAppShell now under ui/src/app/ and ui/src/app/tablet/; (b) the backend/migration paths are dead under both spellings — crates/oz-core/src/db/workspaces.rs → crates/kasirmu-core/src/db/workspaces.rs, apps/desktop-client/src/commands/workspaces.rs → apps/desktop-tauri/src/commands/workspaces.rs, store_profiles.rs has no current counterpart, and the numbered migrations (016_terminals.sql, 025_store_profiles.sql) do not exist — the tables live in the consolidated crates/kasirmu-core/migrations/20260813_init.sql (terminals :926). Also added an inline pointer at the Phase 1 "47 deprecated commands" line, which repeats ADR #7's now-false claim. **Verified and left alone:** the foundational structures are live — SessionContext (crates/kasirmu-core/src/session.rs:44), InstanceStatus (subscription.rs:50), WorkspaceInstanceRow (db/workspaces.rs:74, the Row-suffixed refinement the 2026-09-29 stamp recorded), and the schema the ADR sketches (workspace_types :1028, workspace_type_screens :1020, workspace_instances :983, user_workspace_instances :956, and the terminals bound_store_id/bound_instance_id/binding_signature columns the ADR says migration 016 adds). `WorkspaceInstanceRow` confirmed; the ADR's DB sketches are design illustrations (the real tables add columns such as last_accessed_at, bound_location_id, purpose_key). **NOT re-measured:** the session resolution algorithm's runtime behaviour and the scaling math, which are design content. · Prior stamps merged below. -->

[[ STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence.
     Rendered as blockquote text (not nested HTML comments) so the outer comment cannot be closed by their delimiters. ]]

>
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the most load-bearing document in this batch still describes live structures. At 871 lines this is the foundational ADR the workspace-type/instance model rests on, so the audit question is whether the types it defines still exist in the shape it gave them. They do, with one rename. `SessionContext` is at `crates/kasirmu-core/src/session.rs:44` and `InstanceStatus` at `crates/kasirmu-core/src/subscription.rs:50`, both as recorded. `WorkspaceInstance` has become `WorkspaceInstanceRow` at `crates/kasirmu-core/src/db/workspaces.rs:74` — the `Row` suffix distinguishes the storage record from the domain type, which is a refinement rather than a contradiction; consistently with that split, the domain `WorkspaceType` the prior stamp verified is no longer found as a bare `enum WorkspaceType` in the core crate. `StoreDatabaseManager` is at `platform/core/src/database/manager.rs`, exactly the path the stamp names. · NO REPAIRS, and the reason is this ADR's role: it is a foundational decision that later ADRs cite by number, and rewriting its body to track renames would break the chain of reference that makes it useful. The prior stamp verified the referenced ADRs (#5/#6/#7/#8/#9) all exist; they do, and the ADR status checker reports no drift for this row against the hand-maintained index. · The one thing worth carrying forward is the `WorkspaceInstance` → `WorkspaceInstanceRow` rename, recorded here because five documents cite this ADR for that type and none of them will mention the suffix. · Body left entirely as written, including its `crates/oz-core` and `apps/desktop-client` references. Prior stamp retained as original evidence; stacked footer lines collapsed.

> last audited 11-10-26 by docs-auditor

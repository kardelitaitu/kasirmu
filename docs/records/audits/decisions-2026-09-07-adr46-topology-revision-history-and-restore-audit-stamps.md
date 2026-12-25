# Audit stamps relocated from `docs/decisions/2026-09-07-adr46-topology-revision-history-and-restore.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 46
area: topology
title: ADR #46: Topology Revision History, Change Notes, and Draft Restore
status: Accepted — phased; Phase 1 complete (racing-publishes gate met per 9b9a1d8a; change-note 8ce2c805, immutable revision 313157be, deflate 93e519cd), **Phase 2 COMPLETE 2026-09-08** (see "Phase 2 completion" below; graph differ `topologyRevisionDiff.ts`, browser `TopologyRevisionBrowser.tsx`, restore-to-draft via `NodeTopologyEditor.tsx`'s `restoreSeed`). Amended 2026-10-07: this line read "Phase 2 in progress (graph differ 51ad987f)" while the body already recorded the completion the next day.
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 10 minor) · Re-audit of ADR #46; the 2026-09-29 stamp is preserved at the bottom as plain quoted text (delimiters stripped so it cannot nest). · THE DECISION IS ACCURATE AND ITS SUBSTANCE IS SHIPPED — verified by reading the code, not by trusting the status line. `topology_revisions` exists with the nine-column shape and the `UNIQUE (branch_id, revision)` §1 specifies; `cleanup_old_topology_revisions` is real at `crates/kasirmu-bridge/src/topology/revisions.rs:440` and is called from the third daemon §4 resolved on — `"topology revision retention"`, 300s, on the global db handle, exactly the memo-sweep shape the ADR argued for — and `TOPOLOGY_REVISION_RESTORABLE_KEEP = 20` matches §4's number rather than approximating it. The change-note, pin/unpin, the graph↔graph differ, the browser and restore-to-draft all have files. · WHAT WAS WRONG WAS COORDINATES, and they were wrong in the direction that matters: the §Context, Rule-1 step table, Verification checklist and the one build-gate command this ADR tells an implementer to run all named DEAD names. `crates/oz-core`, `crates/oz-bridge` and `apps/desktop-client` do not exist, and `cargo test -p oz-pos-app` (three occurrences, including the Baseline that is defined as "no phase starts on a red baseline") fails with "package ID specification did not match any packages" — `cargo metadata` lists `kasirmu-app`, not `oz-pos-app`. The prior stamp recorded these as "stale paths left as written"; a command a reader copy-pastes is not the same class as a prose reference, so all ten are repointed here. · TWO PRESENT-TENSE LINE COUNTS replaced with dated readings rather than restated: `NodeTopologyEditor.tsx` "is 6,146 lines" (2,496 today) and `topologyBranchCompare.ts` (488 → 489). The editor figure appears twice, once as prose and once inside Rule 5, and both now carry the current value beside the historical one — a rule that sizes its own constraint is worth keeping honest. · LEFT AS WRITTEN, deliberately: the historical narrative (the waiver executed, the 6146→5963 extraction, the incident note, the phase-completion sections). Those are records of what happened and their numbers are correct for their moment. · NOT re-measured: the ADR's rule set and the runtime behaviour of restore/Apply; the 366-test and 25-test figures as live counts; the concurrency test's own verdict. · Prior stamp retained below. -->



> **Coordinate correction (2026-10-11, docs-auditor).** The design in this ADR is
> unchanged and its substance is fully shipped — verified by running, not reading: the
> `topology_revisions` table exists (`crates/kasirmu-core/migrations/20260915_topology_revisions.sql`),
> `cleanup_old_topology_revisions` is live at `crates/kasirmu-bridge/src/topology/revisions.rs:440`
> with `TOPOLOGY_REVISION_RESTORABLE_KEEP = 20` exactly as §4 specifies (`:299`), and the
> `"topology revision retention"` daemon this ADR resolved in favour of runs at 300s on the global
> handle (`apps/desktop-tauri/src/lib.rs:740-760`). What had drifted are the **coordinates a reader
> follows**, and they are corrected in place above: every `crates/oz-core` / `crates/oz-bridge` /
> `apps/desktop-client` reference now names the `kasirmu-*` path that exists, and every
> `cargo test -p oz-pos-app` now names `kasirmu-app` (both old package names are dead — `cargo
> metadata` lists neither). Two present-tense line counts were replaced with their dated readings
> plus the current value: `NodeTopologyEditor.tsx` was 6,146 lines when written and is 2,496 today
> (this ADR's own authorised `TopologyApplyConfirm.tsx` extraction is part of why), and
> `topologyBranchCompare.ts` reads 489. The `audit.rs` citation moved from `:125` to `:624`
> (`log_audit`), and `SENSITIVE_DETAIL_KEYS` from `:16` to `:31`.

> last audited 11-10-26 by docs-auditor

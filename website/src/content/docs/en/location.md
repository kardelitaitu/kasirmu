---
title: Locations & Topology
description: "Model locations, registers, and warehouses in one visual topology editor: nodes, connections, validation, deploy history, and plan limits."
category: guides
order: 4
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Re-audit at HEAD. The 2026-09-08 stamp below is preserved verbatim as original evidence; it was accurate on its date. · MINOR: that stamp read "The id/ counterpart was NOT translated - see its own stamp." The id/location.md Deploy-history section now EXISTS ("## Riwayat deploy"), so the counterpart's translation gap is closed — and the id page's own stamp had been left saying "DRIFT - UNREPAIRED ON PURPOSE", contradicting its body and its footer. Both stamps are corrected in this pass; the pointer from here to there now describes the current state. · VERIFIED AND LEFT ALONE, every anchor the prior stamp verified: TopologyRevisionBrowser is imported by exactly ONE production file — TopologyScreen.tsx:27 (mount :943) — with the other hits being its own definition and tests, so the stamp's correction of its earlier "from the editor" draft claim still holds; migration 20260915_topology_revisions.sql exists; the four button labels (Show on canvas, Restore to editor, Pin this deploy, Unpin this deploy) are real Fluent copy in shared-ui/locales/multi-location.ftl; the "preview is not restore" and "a restored deploy becomes a NEW revision" claims come from the component, not the ADR; the node kinds this page lists map to topologySemantics.json's nodeKinds (branch-location, workspace, warehouse, hardware) and its semanticPairings; the Premium-gated warehouse limit matches tier.rs max_warehouses (Some(0) below Premium, :126). · NOT re-measured: the runtime behaviour of preview, restore or pinning. · Prior evidence retained verbatim below: status: ACCURATE AFTER REPAIR (1 finding) · Customer-facing page, first audit evidence it ever carried. · Finding: the deploy-history capability from ADR #46 shipped end to end (migration 20260915_topology_revisions.sql, three registered commands, ui/src/api/topology.ts, TopologyRevisionBrowser.tsx mounted by TopologyScreen.tsx:17 with topology-history-open as its trigger) yet this page described only apply-time diffing and Compare branches. A customer reading it would not know rollback exists. New “Deploy history” section added; every button name in it is real Fluent copy from shared-ui/locales/multi-location.ftl (Show on canvas, Restore to editor, Pin this deploy, Unpin this deploy), and the preview-is-not-restore distinction plus the claim that a restored deploy becomes a NEW revision come from the component's own header comment and TopologyScreen.tsx:179, not from the ADR. · Two of my own draft claims were caught by verification before landing: “from the editor” was wrong (the host is TopologyScreen, not NodeTopologyEditor - the browser is imported in exactly two files, one of them a test), and two names I had flagged as undefined Fluent keys turned out to be CSS class names. · The id/ counterpart was NOT translated - see its own stamp. -->

## The topology editor

Locations, registers, warehouses, and hardware are arranged in a visual diagram —
the **Visual Location & Workspace Topology Builder**. Nodes are dragged from the
palette (or added with the number keys) and wired together on a canvas with
zoom, pan, minimap, auto-layout, snap-to-grid, and undo/redo. Ready-made
**Retail** and **Resto & KDS** presets scaffold a full location in one click, and
a **Test Order Simulation** sends test tickets through the layout so you can
watch the flow before going live.

## Nodes and connections

Each node is one of four kinds: **Branch Location** (the root of a branch),
**Workspace** — which is where you choose **Retail POS**, **Restaurant POS**,
**Kitchen Display (KDS)** or **Admin** — **Warehouse** (the palette adds one as
*+ Stock Room*), and **Hardware** (printers and peripherals). Cards expose typed
ports — **Location**, **Operation**, **Stock In/Out**, **Transfer In/Out**,
**Ticket**, and **Device** — and connecting two ports asks what the wire means:
stock routing, inventory transfer, ticket routing, device connection, or operation. Wire
direction cycles one-way → reverse → two-way, so the diagram shows exactly
which way stock, tickets, and operations flow.

## Validation

The editor validates the layout as you build. An issues panel flags problems
live: exactly one branch location per graph, every workspace connected to its
branch via **Location In**, every KDS fed by a Restaurant POS via **Operation
In**, no directed cycles, and no duplicate nodes or wires. Warehouse warnings
appear when storage is at capacity or nothing routes stock into it.

## Applying changes

Applying the topology is a manager- or owner-only action — everyone else sees
a view-only canvas. Apply shows a diff summary of what will change (created,
updated, archived, type-changed, with the revision number) before it is saved.
If the topology changed on another register meanwhile, the editor loads the
latest version and asks you to re-apply.

## Deploy history

Every applied change to a branch's layout is recorded, newest first, with who applied
it, when, and the note they left. Open **Deploy history** from the topology screen to
browse it; a branch that has never been applied says so and lists nothing.

Selecting an entry can **preview** it: the past layout is drawn over your current canvas
as a ghost overlay via **Show on canvas** — the same rendering **Compare branches**
uses — so additions, removals and changes are visible side by side without touching your
work. Each row tells you how many changes have landed since that deploy, or that it
matches what is live now.

**Preview is not restore.** **Restore to editor** loads that layout in as an *unsaved
draft*, intercepted first if you have unsaved edits to lose; nothing becomes live until you
apply it yourself, with the usual manager-or-owner permission and diff summary. Applying a
restored draft records it as a **new** deploy — history is never rewritten, so the rollback
itself is auditable.

**Pin this deploy** keeps an entry out of retention pruning. Pruned entries stay listed
with their who/when/why intact, flagged that the snapshot is gone, and only their preview
and restore are withdrawn — so "what did we deploy on Tuesday" stays answerable after the
layout itself has been discarded.

## Branches, templates, and sharing

Topologies live per branch. A **Compare Branches** view shows what differs
between two branches and can focus on the differences. Templates save a layout
for reuse, and a topology can be **exported** to the clipboard and **imported**
elsewhere — handy for rolling out the same layout to every branch.

## Plan limits

The number of locations, registers, and warehouses is set by your plan tier. The
editor flags anything that exceeds your limits before you apply it. A **warehouse
node needs Premium**: the tiers below it allow none at all, so even a single stock
room is refused until the account is on Premium or Enterprise. The capacity
checks — refusing to route stock into a warehouse that is already full — are
enforced from **Pro** upward.

## Keep devices in sync

Devices pull the topology when they reconnect, so a new register appears on
every screen without manual setup.

> 2026-09-30 · Customer rename sweep: **Store → Location**. Page renamed
> stores.md → location.md; node name, builder name, and plan-limit copy
> updated. Slugs of inbound cross-links updated the same day.

<!--
### Re-verified 2026-12-08 — three node/port/limit details a stamp had passed

The visual editor, its wire model and the whole deploy-history section re-derived and held. Wire
direction really does cycle `one-way` → `reverse` → `two-way` (`WIRE_DIRECTION_CYCLE` at
`ui/src/features/locations/NodeTopologyEditor.tsx:119`); pinning, pruning, preview and restore are all
real strings (`topology-rev-browser-pin`, `-unpin`, `-preview`, `-pruned`, `-restore` at
`shared-ui/locales/multi-location.ftl:76-95`), and the pruned case keeps the record while withdrawing
preview and restore, exactly as written. Every validation rule the page lists is a real message key
(`topology-validation-multiple-branches`, `-missing-location`, `-missing-operation`,
`-invalid-operation-source`, `-cycle`, `-duplicate-node`, `-duplicate-wire`,
`-warehouse-at-capacity`, `-warehouse-missing-stock-routing`).

**What was wrong.** (1) The node list mixed two vocabularies: `Stock Room` is not a kind of its own,
it is the palette button that creates a **Warehouse** (`topology-tool-warehouse = + Stock Room` at
`multi-location.ftl:114`, against `topology-node-type-warehouse = Warehouse` at `:282`), and the
`Admin` workspace purpose was missing entirely (`topology-typedesc-admin` at `:288`). The four kinds
really are `store`, `workspace`, `warehouse`, `hardware` (`ui/src/features/locations/topologyExport.ts:25`).
(2) The port list stopped at five families and left out **Transfer In/Out**, which is live
(`topology-port-transfer-in` at `multi-location.ftl:325-328`, wired through `topologyCard.ts:165,658`
and `topologyContract.ts:21`). (3) The plan-limit sentence said "multiple warehouses … require a
Premium tier", which reads as though one is free: `max_warehouses()` is `Some(0)` on Free, OneTime,
Plus and Pro and `None` only on Premium and Enterprise
(`crates/kasirmu-core/src/subscription/tier.rs:124-129`), and Apply enforces it by counting
`type == "warehouse"` nodes (`validate_warehouse_quota`, `crates/kasirmu-bridge/src/topology/persistence.rs:788-801`,
called at `crates/kasirmu-bridge/src/topology/commands.rs:751`). The capacity half was wrong the other
way: `validate_warehouse_capacity` runs for **Pro, Premium and Enterprise**
(`persistence.rs:807-819`), not Premium alone.

**Code drift flagged, not patched.** Those last two facts do not quite meet: on Pro the warehouse
quota is zero, so the capacity check's Pro arm cannot fire on an applied topology — Apply refuses the
warehouse first. Either Pro is meant to have one warehouse or the capacity check's Pro arm is
unreachable; that is a product decision, so this audit records the behaviour and leaves the code
alone.

<!- -
> last audited 08-12-26 by docs-auditor
-->

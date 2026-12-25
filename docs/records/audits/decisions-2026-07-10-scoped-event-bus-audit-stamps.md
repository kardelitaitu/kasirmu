# Audit stamps relocated from `docs/decisions/2026-07-10-scoped-event-bus.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 8
area: module-system
title: ADR #8: Scoped Real-Time Event Bus
status: Implemented (2026-07-10)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Full audit on branch 0.0.41. **Repaired:** one correction note under the Implementation Checklist recording that the tablet does NOT emit `store_id: None` any more — every live `SaleCompleted` sets `Some(session.store_id.clone())` (tablet: apps/mobile-tauri/src/commands/pos.rs:911 and commands/pos/checkout.rs:731; desktop via the bridge: crates/kasirmu-bridge/src/pos/checkout.rs:537); `None` survives only in tests. Also recorded the forwarder's move (`apps/desktop-client/src/lan_server.rs` → a 10-line re-export shim at `apps/desktop-tauri/src/lan_server.rs` over `crates/kasirmu-lan`) and the pre-rebrand core path. **Verified and left alone:** the design is intact — `store_id: Option<String>` on `SaleCompleted` (foundation/src/events.rs:18) and `CourseFired` (crates/kasirmu-core/src/events.rs:35); port **9180** (crates/kasirmu-lan/src/lib.rs); the KDS filter is still permissive about a null store (ui/src/features/kds/ExpoScreen.tsx:188, kdsOrderView.ts:102: `!order.store_id || order.store_id === activeStoreId`), which is exactly what `None` = unscoped requires; the §4 port-collision item is correctly still marked Future. **NOT re-measured:** the LAN handshake payload shape beyond the store field. · Prior stamps merged below. -->

[[ STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence.
     Rendered as blockquote text (not nested HTML comments) so the outer comment cannot be closed by their delimiters. ]]

>
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE — the design holds and the two events it is about are both still carrying the field it added. `store_id: Option<String>` is live at `crates/kasirmu-core/src/events.rs:35`, and `CourseFired` is still defined there. The one structural change is that `SaleCompleted` no longer lives in the core crate at all: it is defined in `foundation/src/events.rs` and re-exported from `crates/kasirmu-core/src/events.rs:16` alongside `ProductCreated`, `SaleCompletedLine` and `StockAdjusted`. The ADR's Related section points at `crates/oz-core/src/events.rs` for "Domain event definitions", which is now a re-export shim over `foundation/` — so a reader looking for the struct definition at the cited file will find a `pub use` line instead. Recorded rather than repaired, since the body is a decision record; the current definition site is `foundation/src/events.rs`. · THE LAN FORWARDER CLAIM VERIFIES EXACTLY, including the part that is easiest to get wrong. §3 says "No changes needed to the forwarder itself — the `store_id` is already in the serialized JSON payload", and the forwarder is real at `apps/desktop-tauri/src/lan_server.rs`. That the forwarder needed NO change is the design claim this ADR is actually about, and it is the kind of claim that silently stops being true when a serialization layer is touched elsewhere; it still holds. The port-9180 collision behaviour in §4 is explicitly marked "Future" and is correctly left as a future item rather than promised. · The ADR #4 / #7 cross-references resolve, and `check-adr-status.py` reports no drift for this row. · Left as written otherwise, with the `apps/desktop-client` / `apps/tablet-client` and `crates/oz-core` references intact as the decision record they are. The prior stamp is retained and the two stacked `> status: ACCURATE` lines are collapsed to a single machine-read footer.

> last audited 11-10-26 by docs-auditor

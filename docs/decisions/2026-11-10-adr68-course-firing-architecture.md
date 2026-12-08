---
num: 68
area: pos
title: "ADR-68: Course Firing Architecture — Cart Pre-Checkout Persistence vs KDS Event Pipeline"
status: ACCEPTED — Option 1 (Cart-Level State Persistence)
---

# ADR-68: Course Firing Architecture — Cart Pre-Checkout Persistence vs KDS Event Pipeline

**Status:** ACCEPTED — Option 1 (Cart-Level State Persistence)  
**Date:** 2026-11-10 (Adopted 2026-11-13)  
**Recorded against:** branch `0.0.41`  
**Related:** ADR-63 (event sink seam), `docs/plans/_active/todo-audit-and-analytics-deferred-index.md` (coursing gap finding), `crates/kasirmu-bridge/src/pos/cart.rs`, `ui/src/features/sales/usePosState.ts`.  
**Tags:** pos, kitchen, kds, coursing, events  

---

## 1. Context

In full-service restaurant operations, courses (e.g. Starter, Main, Dessert) are assigned to items on a cart and selectively "fired" to alert the kitchen to begin preparation.

Currently, the coursing lifecycle in `kasir.mu` exhibits an architectural asymmetry:

1. **Course Assignment (`assignCourse` / `set_line_course_scoped`):**
   - Stored in the cart model (`foundation/src/cart.rs:163`, `pub fn set_course`).
   - Materialized at checkout and printed on kitchen chits.

2. **Course Firing (`fireCourse` / `fireAllCourses`):**
   - In the frontend (`ui/src/features/sales/usePosState.ts:247,260`), `fireCourse` mutates local React state only (`setLines`).
   - At checkout, `publishFiredCourses` (`ui/src/features/sales/PaymentModal.tsx:827`) groups the fired
     lines and calls the `publishCourseFiredScoped` wrapper (`:840`), which invokes
     `publish_course_fired_scoped` at `crates/kasirmu-bridge/src/pos/cart.rs:520`. Its two Tauri
     wrappers are `publish_course_fired_scoped` at
     `apps/desktop-tauri/src/commands/pos.rs:137` and `apps/mobile-tauri/src/commands/pos.rs:388`.
     *(Corrected 2026-12-08: the original sentence pointed at the filter line three above the call,
     and named a `kasirmu-lan` file that does not implement the command at all — that crate only
     subscribes to the resulting `order.course_fired` event, which its own module doc records.)*
   - **The Pre-Checkout Gap:** Before the sale is finalized at checkout, firing a course produces no backend effect and is not persisted. If the POS reloads or the session restarts, coursing assignments remain, but the fired event state is lost. Furthermore, the KDS cannot receive an early fire signal before checkout unless a draft order / open tab has been created.

---

## 2. The Architectural Decision

The system requires an authoritative product ruling to decide what "firing a course" actually means in the software architecture:

### Option 1: Cart-Level State Persistence (POS-Centric) — ADOPTED
* **Design:** Add `coursing_status: Option<String>` (e.g. `"hold"`, `"fired"`) to `CartLine` serialization in `foundation/src/cart.rs` and the local cart store.
* **Semantics:** Firing a course is a pre-checkout state machine on the cart. Fired status survives app reloads and tablet disconnects.
* **Trade-offs:**
  - ✅ Smallest diff; isolated to POS cart persistence.
  - ✅ Does not alter kitchen timing guarantees or require KDS schema changes.
  - ⚠️ The kitchen does not receive tickets until the cashier commits the bill or opens a formal tab.

### Option 2: Real-Time KDS Event Release (Kitchen-Centric)
* **Design:** Introduce `fire_course_scoped(session_token, course_id, table_or_tab_id)` in `kasirmu-bridge`. Firing a course immediately provisions or advances the corresponding `kds_line_items` to `item_status = 'preparing'`.
* **Semantics:** Firing a course is a direct operational dispatch command to the kitchen. `kds_line_items.item_status` is the single source of truth.
* **Trade-offs:**
  - ✅ True restaurant operational workflow: appetizers and mains can be released to the line independently in real time.
  - ⚠️ Requires open tab / table anchoring before firing can be recorded against a durable order entity.
  - ⚠️ Makes POS throughput tightly coupled to KDS order state management.

---

## 3. Comparison Matrix

| Factor | Option 1 (Cart State) | Option 2 (KDS Dispatch) |
|---|---|---|
| **Scope of Change** | `foundation/src/cart.rs`, cart persistence | `kasirmu-bridge`, `kasirmu-core/src/kds.rs`, IPC |
| **Kitchen Throughput Impact** | None (delayed until checkout) | Immediate (orders release dynamically) |
| **Pre-Requisite** | None | Active Tab or Table Order ID |
| **Offline Robustness** | High (fully local to terminal) | Medium (relies on LAN KDS sync) |

---

## 4. Execution & Implementation

**Adopted: Option 1 (Cart-Level State Persistence)**:
- Added `coursing_status: Option<String>` to `CartLine` in `foundation/src/cart.rs` with `#[serde(default)]` and `set_coursing_status` helper.
- Extended `SetLineCourseArgs` and `run_set_line_course_unchecked` in `crates/kasirmu-bridge/src/pos/cart.rs` and `apps/mobile-tauri/src/commands/pos.rs` to persist coursing status changes.
- Updated `setLineCourseScoped` in `ui/src/api/sales.ts` and `syncLineCourse` in `ui/src/features/sales/hooks/usePosCartActions.ts:375`.
- Wrapped `fireCourse` and `fireAllCourses` in `PosScreen.tsx` with `fireCourseAndSync` / `fireAllCoursesAndSync` to mirror pre-checkout fired state onto the cart store.

## 5. Re-verified 2026-12-08 (docs-auditor)

**The decision is implemented, and §4's four bullets are all true.** Checked one symbol at a time
rather than by reading the prose:

| §4 claim | where it lives now |
|---|---|
| `coursing_status: Option<String>` on `CartLine` with `#[serde(default)]` | `foundation/src/cart.rs:82` (field), `:106` (default), `:177` (`set_coursing_status`) |
| `SetLineCourseArgs` + `run_set_line_course_unchecked` in bridge, forwarded from mobile | `crates/kasirmu-bridge/src/pos/cart.rs:397` and `:446`; `apps/mobile-tauri/src/commands/pos.rs:58` imports the args, `:353` documents the delegation |
| `setLineCourseScoped` / `syncLineCourse` in the UI | `ui/src/api/sales.ts:206`; `ui/src/features/sales/hooks/usePosCartActions.ts:375` |
| `fireCourseAndSync` / `fireAllCoursesAndSync` wrapping the two state-only fires | `ui/src/features/sales/PosScreen.tsx:2351` and `:2359`, consumed at `:2368` |

`usePosState.ts:247` (`fireCourse`) and `:260` (`fireAllCourses`) are still line-exact — the two
functions this ADR was written to wrap have not moved.

**Three coordinates in §1 were wrong, and one of them named the wrong file.** The `kasirmu-lan`
citation is the serious one: that crate does not implement `publish_course_fired_scoped` — it
*subscribes* to the resulting `order.course_fired` event, which its module documentation records.
The command itself is in the bridge, and a reader following the ADR's coordinate would have
concluded the LAN crate owns the publish. The other two are ordinary drift: `pub fn set_course` is
at `foundation/src/cart.rs:163` rather than `:157`, and the checkout citation pointed at the
`filter` line three above the call, whose symbol is the camelCase wrapper rather than the IPC
command name.

**One consequence of the adopted option is worth stating where a future reader will see it**, because
it is the reason §4 says "mirror": `PaymentModal.tsx`'s own comment records that "the backend cart is
materialized at checkout, so there is no pre-checkout fire to publish". That is Option 1's ⚠️
trade-off — the kitchen is not told until the bill is committed or a tab is opened — showing up in
the code as a comment rather than only in this document.

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR — 3 coordinates
     corrected, 0 defects in the decision, and §4's implementation claims all verified symbol by
     symbol. This ADR is short and unusually well-grounded: the two frontend functions it was written
     to wrap (`fireCourse`, `fireAllCourses` at `ui/src/features/sales/usePosState.ts:247` and
     `:260`) are still line-exact, and every symbol §4 says was added is in the tree.
     REPAIRED, worst first: (1) §1 cited a `kasirmu-lan` line for
     `publish_course_fired_scoped` — that crate does not implement the command, it SUBSCRIBES to the
     resulting `order.course_fired` event, which its module doc records; the command is
     `publish_course_fired_scoped` at `crates/kasirmu-bridge/src/pos/cart.rs:520`, with wrappers in
     the two Tauri shells.
     A reader following the old coordinate would have concluded the wrong crate owns the publish.
     (2) `foundation/src/cart.rs:157` for `pub fn set_course` — it is at `:163`. (3)
     `PaymentModal.tsx:831` — that is the `filter` line; the grouping function `publishFiredCourses`
     starts at `:827` and the `publishCourseFiredScoped` call is at `:840`, and the cited symbol was
     the IPC command name rather than the camelCase wrapper. Also: `syncLineCourse`'s bare filename
     is now given in full (`ui/src/features/sales/hooks/usePosCartActions.ts:375`) because
     `ui/src/features/sales/usePosCartActions.ts` does not exist.
     VERIFIED AND KEPT: `coursing_status` (`foundation/src/cart.rs:82`, default `:106`, setter
     `:177`); `SetLineCourseArgs` (`crates/kasirmu-bridge/src/pos/cart.rs:397`);
     `run_set_line_course_unchecked` (`:446`); `setLineCourseScoped` (`ui/src/api/sales.ts:206`);
     `fireCourseAndSync` / `fireAllCoursesAndSync` (`ui/src/features/sales/PosScreen.tsx:2351`,
     `:2359`).
     NOT MEASURED: the runtime behaviour of the course-fire mirror, and the `PaymentModal` test
     suite. The claim that Option 1's kitchen-delay trade-off is real was read from the code's own
     comment, not exercised. -->
> last audited 08-12-26 by docs-auditor

---
title: "Table Management and Open Bills Without the Shouting"
description: "Lay out your floor plan, assign orders to tables, and close open bills cleanly so no table is double-seated or left unpaid."
target: "table management open bill cafe pos"
commercialParent: "pricing"
pair: "cara-kelola-meja-open-bill-kafe"
updated: "2026-12-26"
order: 24
---

Every cafe has lived the same three failures: a party seated at a table that already has an open bill, a table marked free while its guests are still eating, and a bill closed against the wrong table at the end of a long lunch. None of these are staff failures. They are state failures — the floor's real state lived in three people's heads, and the heads disagreed. Table management exists to give the floor one state that everyone reads the same way.

## Step 1: Draw the Floor You Actually Have

Start with sections — indoor, patio, bar — then place tables where they physically stand, with names your staff already shout across the room and capacities that match the chairs. In kasir.mu each table carries a name, capacity, shape, and position on the floor plan, and the geometry is validated when saved: positions and sizes must sit inside the plan and stay large enough to tap, so a table can never collapse into an invisible dot or drift off the edge of the screen. That sounds like a detail until a new cashier is hunting for table 12 during a rush.

Resist drawing the floor you wish you had. If two tables are pushed together every Friday, that is a seating decision, not a floor-plan edit; the plan should change when the furniture changes permanently, not per shift. Creating, editing, and deleting tables are separate permissions from assigning and closing them, so the person who can redraw the room is not automatically every cashier working it.

## Step 2: One Table, One Open Bill, One State

The states are few on purpose: available, reserved, occupied, and cleaning. The discipline is in how a table becomes occupied. In kasir.mu a table cannot simply be marked occupied — occupied is reached by assigning an order to it, which links the table to its active sale in the same move. That invariant kills the classic drift where the floor plan says occupied, the till says nothing, and nobody knows whether guests are eating or the table was never cleared in the system.

Reserved and cleaning are the honest in-between states. A reserved table is spoken for before guests arrive; a cleaning table is empty of people but not ready for the next party. Staff who only have available and occupied will lie with one of them — seating guests at a dirty table in the system, or holding a clean table hostage. Give them the true states and the plan stays trustworthy.

## Step 3: Close and Release Like You Mean It

Closing a table's bill and releasing the table are the moments money and state meet. The bill settles against the sale that was assigned to that table, so add-ons ordered over two hours land on one bill instead of three fragments the cashier must stitch together from memory. Release returns the table to the pool for the next party — through cleaning first, if your floor discipline runs that way.

Deletion is guarded for the same reason. A table that is occupied, reserved, or linked to an active sale cannot be deleted; it must be deactivated instead. That refusal is the system protecting a live bill from a tidy-minded manager with edit rights. If a table truly leaves the floor, deactivate it between services, not during one.

## Step 4: Pair Tables With the Kitchen

Table state answers "where are the guests"; the kitchen display answers "where is their food". When an order is assigned to a table, the ticket that reaches the kitchen carries its destination, and the pass stops asking which table the rendang belongs to. Our [kitchen display guide](/en/guides/kitchen-display-system-cafe/) covers station routing; the table side is what makes the ticket's destination unambiguous. During rush, the [cafe order management guide](/en/guides/cafe-order-management-rush-hours/) ties the two together.

The floor plan runs in the app on your counter hardware: today that is an Apple Silicon Mac, with Windows PCs and Android tablets coming soon. Plan the counter screen where the host actually stands, because a floor plan nobody can see from the door is a diagram, not a tool. See [pricing](/en/pricing/) for current plan details.

## A Worked Example

Friday, 19:10, fourteen tables, one host. Without shared state, the host seats a party of four at table 9 from memory; table 9's previous guests are at the counter paying, their bill still open, and the new party's first order lands on the old bill. Unwinding that takes a manager, a void, and an apology. With the plan as the single state, table 9 reads occupied with its active sale linked, the host seats the party at table 11 which reads available, and table 9 flips to cleaning only when its bill closes and the table is released. Nothing about the staff changed. The state stopped living in heads.

Groups settling one open bill several ways are covered in our [split payments guide](/en/guides/split-payments-small-shop/).

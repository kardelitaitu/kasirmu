---
num: 17
area: kds
title: ADR #17: KDS Multi-Layout System — Switchable Kitchen Display Layouts with Per-User Preferences
status: Implemented (2026-07-26) — layout half retired 2026-07, successor kds-redesign-ux.md
---
<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Repaired this pass: the status line and the decisions-index row now read Implemented (2026-07-26) — layout half retired 2026-07, successor kds-redesign-ux.md. The retirement itself was already measured by the 2026-10-11 pass (KdsLayoutKanban/Focus/Metro and KdsLayoutSwitcher return 0 hits under ui/src; KdsLayoutMasonry ships, and docs/specs/_active/kds-redesign-ux.md:19 names the successor). The merge region below is closed into a single comment so its stray close no longer trails the 2026-09-29 body. -->

<!-- STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim:

>  Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major carried, 2 minor repaired) · The 2026-09-29 finding is carried forward and now repaired IN THE BODY rather than only in the stamp: the ADR's layout half no longer exists, and its Related list and File-Organisation tree presented five dead paths in the present tense ("(new)" against files that return zero hits). Both now carry a dated correction note and retain their as-decided text — an ADR is the record of what was decided, so the paths stay and the note says what became of them. · REPAIRED: (a) a Path-status note above the Related list naming exactly which four paths still resolve (KdsScreen.tsx, components/KdsTicketCard.tsx, hooks/useKdsPreferences.ts, ui/src/api/settings.ts), which four are gone (KdsLayoutKanban/Focus/Metro.tsx + KdsLayoutSwitcher.tsx → 0 hits under ui/src; the surviving layout is KdsLayoutMasonry.tsx, with KdsLayoutMasonry.test.tsx and KdsLayoutRoundRobin.test.ts), and the post-rebrand spelling of the two `crates/oz-core/...` paths (`crates/kasirmu-core/src/user_preferences.rs` and `user_preferences` in `crates/kasirmu-core/migrations/20260813_init.sql:938`); (b) an as-decided banner above the §6 file tree; (c) the two pre-rebrand spellings in the Related list annotated inline. · VERIFIED STILL TRUE: the preference half of the ADR is live and unchanged — `useKdsPreferences.ts` resolves, `getUserPreferences`/`setUserPreferences` are at `ui/src/api/settings.ts:282,286`, the `user_preferences` key-value table is real (`20260813_init.sql:938`, columns user_id/pref_key/pref_value/updated_at, matching the ADR's §2 storage table), and `crates/kasirmu-core/src/user_preferences.rs` exposes `get_all`/`set_batch` over exactly that table. The retirement is not a contradiction of the ADR: `docs/specs/_active/kds-redesign-ux.md` (audited 2026-09-29) proposes precisely this replacement ("Replace the current 3-layout KDS (Kanban / Focus / Metro) with a single production-focused view"), so the ADR did what it set out to do and the layouts were later deliberately withdrawn. · NOT re-measured: the ASCII layout diagrams and the animation/interaction behaviour, which are design intent rather than code claims. · Prior stamp retained below as original evidence, rendered as blockquote text (never nested inside this comment — nesting closes the outer comment early).
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ⚠️ THE SUBJECT OF THIS ADR NO LONGER EXISTS — superseded rather than contradicted, and the most consequential finding in this batch. The ADR exists to specify three switchable KDS layouts: `KdsLayoutKanban`, `KdsLayoutFocus` and `KdsLayoutMetro`. All three are GONE; a search of every tracked file under `ui/src/` for those names returns nothing. The only layout component that remains is `ui/src/features/kds/KdsLayoutMasonry.tsx`, with tests for a second arrangement at `ui/src/__tests__/KdsLayoutRoundRobin.test.ts`. The switcher the ADR specifies, `KdsLayoutSwitcher.tsx`, is gone too. · THE REPLACEMENT WAS SPECIFIED IN ADVANCE, IN A DOCUMENT THIS CAMPAIGN AUDITED ELEVEN ROUNDS AGO. `docs/specs/_active/kds-redesign-ux.md`, audited in round 3, opens by proposing to "Replace the current 3-layout KDS (Kanban / Focus / Metro) with a single production-focused view", and lists removing the layout switcher as its first goal. The proposal was adopted, and the layouts it named are the ones that disappeared. Worth recording as a closed loop: an `_active/` spec audited for accuracy turned out to be the live specification of a change that has since landed, which is the best available outcome for a document in that folder. · WHAT SURVIVES is the ADR's second half — the per-user preference mechanism. `KdsSettingsPanel` moved out of `ui/src/features/kds/` entirely (the prior stamp's O1 noted the ADR's own file list omitted it; it is now absent from that directory), while `KdsTicketCard` remains at its path and the `useKdsPreferences` / `getUserPreferences` / `setUserPreferences` chain the stamp verified is still the mechanism. So the preference half is live and the layout half is retired. · NOT REPAIRED, deliberately. An ADR marked "Implemented (2026-07-26)" whose components were later replaced by a different design is exactly the case where editing the body destroys information: rewriting it to describe the current layouts would erase the record that a three-layout switchable KDS was built, used, and then deliberately retired — and that the retirement was specified before it happened. The correct disposition is a stamp that says so. · The status checker reports no drift; the front matter still reads "Implemented (2026-07-26)", which remains true of what it describes. Prior stamp retained; stacked footer collapsed.
-->

# ADR #17: KDS Multi-Layout System — Switchable Kitchen Display Layouts with Per-User Preferences

<!-- Superseded audit marker (2026-07-26, body kept verbatim) · Hermes-Agent · status: ACCURATE (1 observation) · O1: File Organisation (S6) omits KdsSettingsPanel.tsx which exists in ui/src/features/kds/; migration 038_user_preferences.sql is cited as the historical table origin (the feature adds no new migrations, per S2) · verified accurate: KdsLayoutKanban/Focus/Metro.tsx + KdsLayoutSwitcher.tsx + components/KdsTicketCard.tsx + hooks/useKdsPreferences.ts present; getUserPreferences/setUserPreferences in ui/src/api/settings.ts; getKdsQueue in ui/src/api/kds.ts; crates/oz-core/src/user_preferences.rs + 038_user_preferences.sql exist; Status "Implemented" matches on-disk code -->

**Status:** Implemented (2026-07-26) — layout half retired 2026-07, successor kds-redesign-ux.md
**Date:** 2026-07-18
**Author:** Architecture Team & kasir.mu Contributors
**Tags:** kds, kitchen-display, layout, ux, preference, workspace

---

## Context

The Kitchen Display System (KDS) is used by kitchen staff across diverse operational styles — fast-casual QSRs, fine-dining restaurants, ghost kitchens, and high-volume catering. Each environment has different visual priorities:

- **QSR / fast food**: Staff need a single urgency-sorted list — glance at the top to see what's overdue.
- **Fine dining / multi-course**: Chefs think in courses (appetiser → main → dessert), so the kanban column model maps naturally to their workflow.
- **Ghost kitchens / high-volume**: Staff monitor many orders simultaneously; a dense tile grid maximises screen real estate.

Previously, KDS had a single fixed kanban layout (Pending / Preparing / Ready columns). Power users had no way to adapt the display to their workflow, and switching between operational modes required a code change.

This ADR proposes a **multi-layout KDS** where each user can choose their preferred layout via a toolbar button, with settings persisted per user in the existing `user_preferences` table.

### Requirements

- **Three layout options**: Kanban (current), Focus (urgency-sorted single list), Metro (tile grid).
- **Per-user persistence**: Layout choice stored in `user_preferences` key-value table, keyed by `kds_layout`.
- **In-screen switcher**: A toolbar button in the KDS header opens a popover with layout thumbnails and toggle switches — no detour to the Settings page.
- **Display toggles**: Users can independently toggle visibility of order ID (`#123`) and table number on each ticket card.
- **32×32px minimum icon size** for layout thumbnails in the switcher, using inline SVG icons.
- **Backward-compatible**: Default layout is `kanban` — existing users see no change.
- **All three layouts share the same data source**: Fetch orders once in the shell, pass down as props.

---

## Decision

### 1. Architecture Overview

```
KdsScreen (shell)
  ├─ fetches orders (getKdsQueue)
  ├─ fetches user prefs (kds_layout, kds_show_order_id, kds_show_table_number)
  ├─ toolbar with layout switcher + display toggles
  └─ renders one of:
       ├─ KdsLayoutKanban   — 3-column
       ├─ KdsLayoutFocus    — urgency-sorted list
       └─ KdsLayoutMetro    — tile grid
```

The shell owns the `advanceStatus` callback, the error state, and the auto-refresh interval. Each layout component receives `orders`, `onAdvance`, `showOrderId`, `showTableNumber` as props and is responsible only for rendering.

### 2. Storage — User Preferences (Existing Table)

No new tables or migrations. The existing `user_preferences` table stores three keys:

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `kds_layout` | string | `kanban` | One of `kanban`, `focus`, `metro` |
| `kds_show_order_id` | boolean | `true` | Show `#123` on ticket cards |
| `kds_show_table_number` | boolean | `true` | Show table number on ticket cards |

Read via `getUserPreferences(userId)` → `{ kds_layout: "kanban", ... }`.
Write via `setUserPreferences(userId, [{ pref_key: "kds_layout", pref_value: "metro" }])`.

### 3. Layout Components

#### 3a. `KdsLayoutKanban` (Current Design, Refactored)

```
┌──────────────┬──────────────────┬──────────────┐
│  🟡 Pending  │  🔵 Preparing    │  🟢 Ready     │
│       3      │        5         │       4       │
├──────────────┼──────────────────┼──────────────┤
│ [#102] [T3]  │ [#100] [T1]     │ [#97] [T2]   │
│ 12m 04s      │ 9m 32s          │ 4m 32s       │
│ 3 items      │ 5 items         │ 2 items      │
│ ───────────  │ ─────────────── │ ──────────── │
│ [#105] [T1]  │ [#101] [T4]     │ [#99] [T5]   │
│ 11m 01s      │ 7m 15s          │ 2m 10s       │
│ 2 items      │ 4 items         │ 1 item       │
└──────────────┴──────────────────┴──────────────┘
```

- Identical visual result to the current `KdsScreen.tsx`.
- `showOrderId` toggles the `#123` label; `showTableNumber` shows/hides `[T3]`.
- Column scrolls independently.

#### 3b. `KdsLayoutFocus` (Urgency-Sorted Single List)

```
┌───────────────────────────────────────────────┐
│  ALL │ Pending 3 │ Preparing 5 │ Ready 4      │
├───────────────────────────────────────────────┤
│ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓ │
│ ▓  #104  OVERDUE  [T3]     17m 32s          ▓ │
│ ▓  2× Burger Classic, Fries, Coke           ▓ │
│ ▓  ! No onions                              ▓ │
│ ▓           [▶ START PREP]                   ▓ │
│ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓ │
│ ┌───────────────────────────────────────────┐ │
│ │  #103  ⚠ [T1]          12m 04s           │ │
│ │  1× Caesar Salad, 3× wings               │ │
│ │           [▶ START PREP]                  │ │
│ └───────────────────────────────────────────┘ │
│ ┌───────────────────────────────────────────┐ │
│ │  #102  [T4]             8m 12s           │ │
│ │  4× Steak med-rare                       │ │
│ │         tap to advance ›                  │ │
│ └───────────────────────────────────────────┘ │
└───────────────────────────────────────────────┘
```

- Orders sorted by SLA urgency (red → yellow → green), then by received_at (oldest first).
- Status filter pills at the top to narrow the view.
- Explicit action buttons (`▶ START PREP`, `✓ READY`) for status advancement.

#### 3c. `KdsLayoutMetro` (Tile Grid)

```
┌──────────────┐ ┌──────────────┐ ┌──────────────┐
│ ██ #104 ██   │ │#102          │ │#100          │
│ ██ 17m ██    │ │12m 🟡       │ │9m 🔵        │
│ ██ OVERDUE ██│ │[T3]         │ │[T1]         │
│ 2× Burger    │ │Burger×2     │ │Salad×3      │
│ Fries, Shake │ │Fries, Coke  │ │Wings×6      │
│ [▶ PREP] [✕]│ │[▶ PREP]     │ │[▶ PREP]     │
└──────────────┘ └──────────────┘ └──────────────┘
│ ┌──────────────┐ ┌──────────────┐ ┌──────────────┐
│ │#101          │ │#99           │ │#97           │
│ │7m 🔵        │ │4m 🟢        │ │1m 🟢 ✅     │
│ │[T4]         │ │[T5]         │ │[T2]         │
│ │Steak×3      │ │Pasta×2      │ │Kids meal    │
│ │Mash, Asp.   │ │Garlic bread │ │Juice×2      │
│ │[▶ PREP]     │ │[✓ SERVE]    │ │[✓ SERVE]    │
└──────────────┘ └──────────────┘ └──────────────┘
```

- Responsive grid (3 cols on 1920px, 2 cols on 1280px, 1 col on <800px).
- Each tile auto-sizes via CSS `grid` with `minmax(320px, 1fr)`.
- Overdue tiles (red SLA) have a full red background with white text.
- Explicit action buttons per tile.
- Color is the only status indicator — no column grouping.

### 4. Layout Switcher UI

A button in the KDS toolbar (32×32px minimum):

```
┌─────────────────────────────────────────────────┐
│  ◉ Kitchen Display   12 orders    [Grid ▼] [⚙] │
└─────────────────────────────────────────────────┘
                                   │
                      ┌────────────┴────────────┐
                      │  Layout                  │
                      │  ┌───┐ ┌───┐ ┌───┐     │
                      │  │ K │ │ F │ │ M │     │← 32px SVG icons
                      │  └───┘ └───┘ └───┘     │
                      │  Kanban  Focus  Metro   │
                      │                          │
                      │  Display                  │
                      │  ☑ Order ID              │
                      │  ☑ Table Number          │
                      └──────────────────────────┘
```

- Clicks anywhere outside the popover close it.
- Selection saves immediately via `setUserPreferences` — no "Save" button needed.
- The popover uses the existing `SettingsPopup` or a custom portal-based dropdown.

#### Layout Icons

Each layout gets a distinctive 32×32px inline SVG:

| Layout | Icon Concept | SVG Description |
|--------|-------------|-----------------|
| Kanban | Three stacked rectangles | Three vertical panels side by side |
| Focus | One tall rectangle with horizontal line | Single column with divider lines |
| Metro | Three-square grid | 2×2 grid with three filled cells |

All icons use `viewBox="0 0 32 32"`, `strokeWidth="1.5"`, and inherit current color.

### 5. Data Flow

```
KdsScreen mount
  ├─ getKdsQueue(userId)        → orders[]
  ├─ getUserPreferences(userId) → { kds_layout, kds_show_order_id, kds_show_table_number }
  │
  ├─ render toolbar with current layout + toggle states
  ├─ render <KdsLayoutX orders={...} onAdvance={...} showOrderId showTableNumber />
  │
  └─ on layout/toggle change:
       └─ setUserPreferences(userId, [{ pref_key: kds_layout, pref_value: "metro" }])
           └─ local state updates immediately (optimistic UI)
```

### 6. File Organisation

The tree below is the layout the ADR specified. It is **not** the current tree:
the three layout components and the switcher were retired when `docs/specs/_active/kds-redesign-ux.md`
was adopted (`KdsLayoutMasonry.tsx` is what ships). Kept verbatim as the as-decided map.

```
ui/src/features/kds/
├── KdsScreen.tsx                  # Shell — fetch orders + prefs, render toolbar + layout
├── KdsScreen.css                  # Shell + toolbar styles
├── KdsLayoutKanban.tsx            # 3-column kanban
├── KdsLayoutKanban.css            # Kanban-specific styles
├── KdsLayoutFocus.tsx             # Urgency-sorted list
├── KdsLayoutFocus.css             # Focus-specific styles
├── KdsLayoutMetro.tsx             # Tile grid
├── KdsLayoutMetro.css             # Metro-specific styles
├── KdsLayoutSwitcher.tsx          # Popover with layout icons + display toggles
├── KdsLayoutSwitcher.css          # Switcher popover styles
├── components/
│   └── KdsTicketCard.tsx          # Shared ticket card (used by all layouts)
├── hooks/
│   ├── useTicketSla.ts            # Existing SLA hook
│   └── useKdsPreferences.ts      # Hook for reading/writing KDS user prefs
```

Each layout component imports the shared `KdsTicketCard` component, which accepts `showOrderId` and `showTableNumber` props.

---

## Options Considered

### Option A — Single Configurable Layout (Rejected)

Extend the current kanban with optional features (urgency sorting per column, density control) but keep one visual structure.

- **Pro**: Less code to maintain.
- **Con**: Cannot satisfy fundamentally different workflows (e.g., ghost kitchens need a grid, not columns).
- **Con**: Feature-creep in a single component — becomes a "god component" with too many conditional branches.

### Option B — Plugin System for Layouts (Rejected)

Allow third-party layout plugins registered at build time.

- **Pro**: Extensible for future layouts.
- **Con**: Over-engineered for the immediate need (3 layouts).
- **Con**: Plugin API surface area must be maintained and documented.
- **Con**: Harder to test — each plugin is its own build artifact.

### Option C — User Preferences Only, No Toolbar (Rejected)

Provide the layout switcher exclusively in the Settings page.

- **Pro**: Cleaner KDS header — no toolbar button.
- **Con**: Kitchen staff rarely navigate to Settings. They need in-context switching.
- **Con**: Layout experimentation is frictionless with a toolbar button; buried in Settings, nobody changes it.

### Option D — Multi-Layout Shell with Per-User Prefs + Toolbar (Chosen)

**This ADR.** A thin shell component that fetches orders and preferences, renders a toolbar, and delegates rendering to the selected layout component.

- **Pro**: Each layout is a focused, testable component with no cross-layout conditionals.
- **Pro**: Per-user persistence means every workstation shows the cook's preferred layout.
- **Pro**: In-screen toolbar means switching takes 1 tap — no settings detour.
- **Pro**: Existing `user_preferences` table requires zero backend changes.
- **Con**: Three layout components to maintain instead of one.
- **Con**: Any shared visual change must be replicated across layouts (mitigated by sharing `KdsTicketCard`).

---

## Consequences

### Positive

- **Three workflows, one screen**: QSR, fine-dining, and ghost-kitchen operators each get a purpose-built layout.
- **Per-user persistence**: Each cook's preferred layout follows them across shifts and devices.
- **Zero backend work**: Existing `user_preferences` table and API handle all storage.
- **In-context switching**: The toolbar popover lets staff experiment and settle on their preferred layout without leaving the screen.
- **Shared card component**: Visual consistency across layouts — SLA coloring, tap-to-advance, and sound alerts work identically.
- **Backward-compatible**: `kanban` is the default; existing installs see no change.

### Negative

- **Three layout components to maintain**: Any change to the shared interaction model (e.g., SLA thresholds, alert sounds) must work across all three. Mitigated by sharing `KdsTicketCard` and the `useTicketSla` hook.
- **CSS duplication**: Each layout has its own CSS file. Some base styles (ticket card, color tokens) are shared, but column/grid/list layout rules are layout-specific.
- **Testing surface grows**: Each layout needs its own test suite (render, interactions, edge cases).

### Mitigations

- **Thin layouts, fat shell**: The shell owns all data fetching, error handling, and the advance-to-next-state callback. Layouts are pure rendering — no data logic means less to test per layout.
- **Shared `KdsTicketCard`**: Ticket card rendering, SLA colors, pulse animation, and sound effects live in one file used by all three layouts.
- **CSS custom properties**: Shared tokens (`--kds-*` vars) remain in `KdsScreen.css`. Layout-specific files only add positioning rules.

---

## Related

> **Path status (correction note, 2026-10-11).** The list below is the ADR's
> as-decided file map and is kept verbatim; the layout half of it no longer resolves.
> Verified at HEAD: `KdsScreen.tsx`, `components/KdsTicketCard.tsx`,
> `hooks/useKdsPreferences.ts` and `ui/src/api/settings.ts` still exist **at the paths
> given**. `KdsLayoutKanban.tsx`, `KdsLayoutFocus.tsx`, `KdsLayoutMetro.tsx` and
> `KdsLayoutSwitcher.tsx` are **gone** (`grep -rn 'KdsLayout{Kanban,Focus,Metro}|KdsLayoutSwitcher' ui/src`
> → 0 hits); the surviving layout is `ui/src/features/kds/KdsLayoutMasonry.tsx` with tests at
> `ui/src/__tests__/KdsLayoutMasonry.test.tsx` and `KdsLayoutRoundRobin.test.ts`. The two
> `crates/oz-core/...` paths are pre-rebrand spellings: `user_preferences.rs` is now
> `crates/kasirmu-core/src/user_preferences.rs`, and the numbered migration series was
> retired — the `user_preferences` table is created in
> `crates/kasirmu-core/migrations/20260813_init.sql:938`.

- `ui/src/features/kds/KdsScreen.tsx` — Shell component (to be refactored)
- `ui/src/features/kds/KdsLayoutKanban.tsx` — Kanban layout (new) — **retired, see note above**
- `ui/src/features/kds/KdsLayoutFocus.tsx` — Focus layout (new) — **retired, see note above**
- `ui/src/features/kds/KdsLayoutMetro.tsx` — Metro layout (new) — **retired, see note above**
- `ui/src/features/kds/KdsLayoutSwitcher.tsx` — Layout options popover (new) — **retired, see note above**
- `ui/src/features/kds/components/KdsTicketCard.tsx` — Shared ticket card
- `ui/src/features/kds/hooks/useKdsPreferences.ts` — Preference hook (new)
- `ui/src/api/settings.ts` — API for `getUserPreferences` / `setUserPreferences`
- `crates/oz-core/src/user_preferences.rs` — Rust `UserPreferences` struct (pre-rebrand; now `crates/kasirmu-core/src/user_preferences.rs`)
- `crates/oz-core/migrations/038_user_preferences.sql` — User preferences table (numbered series retired; table in `20260813_init.sql:938`)
- `docs/decisions/2026-07-18-kds-multi-layout-system.md` — This ADR

> last audited 08-12-26 by docs-auditor


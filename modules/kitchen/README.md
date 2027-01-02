<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
# Kitchen Module

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit of the kitchen stub page; the 2026-08-31 stamp is merged at the bottom as plain text (delimiters stripped so it cannot nest). · NOTHING NEEDED REPAIR, and the reason is worth recording because it is the opposite of what most module READMEs in this campaign needed: this page's load-bearing claim — that the `kitchen-display` disable guard reaches into the KDS tables directly and should one day ask this module instead — is still exactly right. `KdsFeatureGuard` really lives in `crates/kasirmu-core/src/features.rs` (the FeatureGuard trait at :578, KdsFeatureGuard alongside it) and its `can_disable` COUNTs `kds_orders`, proven by the test that RENAMES the table to make the read fail and asserts the veto fails CLOSED (features_tests.rs:1133-1146) — a guard whose state read errors must not read as "no tickets". The page's description of a direct table read is therefore both true and the real motivation for the promotion item. · VERIFIED: manifest.json declares kitchen:view/bump/route/manage with dependencies ["sales","terminal"], matching the table and `dependencies()`; KitchenModule's three hooks log stub messages, with on_start naming the SLA timer that does not exist yet — accurate; Feature::KitchenDisplay and Feature::TableManagement both declare `&[Self::Restaurant]` as their dependency (features.rs:147-148) and map to "kitchen-display"/"table-management" (:497-498); the KDS is still frontend-only as claimed (ui/src/features/kds/KdsScreen.tsx present, no Rust module owning ticket state); platform/sync exists. · NOT re-measured: the KDS runtime behaviour and the disable-guard verdict against a live database with open tickets. · Superseded 2026-08-31 body follows as plain text:

Superseded audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: KitchenModule is a documented lifecycle-only stub; manifest.json declares kitchen:view/bump/route/manage; Feature::KitchenDisplay and Feature::TableManagement both depend on Restaurant; the kitchen-display disable-guard coupling is accurately described. -->

<!-- Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: KitchenModule is a documented lifecycle-only stub (registers, declares sales+terminal deps); manifest.json declares kitchen:view/bump/route/manage; Feature::KitchenDisplay and Feature::TableManagement both depend on Restaurant (features.rs:147-148); the kitchen-display disable-guard coupling is accurately described -->

**Status:** Promoted 2026-12-30 — KDS service layer (runtime-plan routing, chit printing, orders, devices, routing rules) below the bridge doors

## Overview

The Kitchen module owns the KDS service layer of the restaurant
back-of-house flow: runtime-plan target/hardware routing, chit printing,
ticket queue reads and status writes, device registration, and routing
rules. Session/permission doors and UI events stay in `kasirmu-bridge`;
ticket tables and the pure 3-phase router stay in `kasirmu-core`.

## Module Info

| Field        | Value |
|--------------|-------|
| ID           | `kitchen` |
| Crate        | `modules-kitchen` |
| Version      | `0.1.0` |
| Dependencies | `["sales", "terminal"]` — tickets come from fired sales orders; station routing is per-terminal |
| Permissions  | `kitchen:view`, `kitchen:bump`, `kitchen:route`, `kitchen:manage` |
| Feature flags | `kitchen-display`, `table-management` (both depend on `restaurant`) |

## Currently Owns

- `runtime_plan.rs` — topology runtime-plan target/hardware selection and
  chit-job planning
- `chit.rs` — kitchen chit printing through the HAL registry, reporting
  through a callback the bridge adapts into the `kds:chit-printed` event
- `orders.rs` — ticket list/queue/get/lines and status/item/line writes,
  including the Expo recall decision and sale fan-out gating
- `devices.rs` — KDS device registration, listing, status, deactivation, ack
- `routing.rs` — device resolution for an order and routing-rule sets; `resolve_targets` returns device ids sorted, so resolving the same order twice yields the identical list (pinned by `resolve_targets_order_is_deterministic_sorted`). `resolve_targets` routes only active work: a served/cancelled ticket — or one whose stored status is unknown — resolves to no devices instead of re-firing its station, and served/cancelled (or unknown-status) lines of an active ticket do not route either, nor trip the stored-identity gates for lines still cooking; a ticket whose lines are all terminal resolves to no devices, broadcast displays included, while a ticket with no lines keeps its broadcast-only resolution. Pinned by `terminal_ticket_resolves_to_no_devices` and `terminal_lines_do_not_refire_their_station`. `save_rules` refuses a padded or control-bearing scope (`restaurant_pos_id`), `matcher_value`, or `target_station` as `KitchenError::Validation` naming the field, before any store write — those spellings match verbatim downstream and would save yet never match; interior whitespace stays legitimate, and blank spellings keep the store's `KitchenError::Core` refusal. Pinned by `padded_rule_identities_refuse_instead_of_silently_never_matching`. `save_rules` also refuses two active rules that contradict at equal rank — same priority, matcher, and matcher value, different target stations — as `KitchenError::Validation` on `priority` before any store write, instead of routing by list order over identical batch timestamps; an inactive twin never routes and an exact duplicate agrees with itself, and giving one rule a different priority resolves it. Pinned by `contradictory_equal_rank_rules_refuse_instead_of_coin_flip_routing`. `resolve_targets` refuses the same contradiction in a stored set (saved before that gate or written by another path) as `KitchenError::Validation` on `priority` when the top-ranked active rules matching a line of the order — priority first, then matcher specificity (SKU over category; Tag never matches) — name different stations, instead of routing by list order; an inactive twin, a lower-ranked disagreement, agreeing duplicates, and a contradiction about an item not on the order stay legitimate. Pinned by `stored_contradictory_equal_rank_rules_refuse_at_resolve_instead_of_coin_flip`. `resolve_targets` likewise refuses stored inexact identities that bear on the order: an active SKU/category matcher whose `matcher_value` is padded or control-bearing whose bearing core (edge whitespace and edge controls stripped, interior characters part of the spelling) names a line's SKU/category refuses `Validation` on `matcher_value`, and a top-ranked winning rule whose `target_station` is blank, padded, or control-bearing refuses `Validation` on `target_station`, instead of silently misrouting or dropping the line; inactive, non-matching, Tag, and lower-ranked inexact rules stay legitimate. Pinned by `stored_inexact_rule_identities_refuse_at_resolve_instead_of_misrouting`. The device side is gated the same way: an active device whose stored `station_ids` spell a station a line resolves to (zone default or winning rule) inexactly — padded/control, whose bearing core names that station — without also claiming it exactly refuses `Validation` on `station_ids`, instead of broadcasting through the unclaimed-station catch-all or silently missing its ticket; an inactive device, an unrelated inexact entry, and an inexact entry shadowed by an exact claim on the same device stay legitimate, and another device claiming the station exactly does not cure it. Pinned by `stored_inexact_device_station_refuses_at_resolve_instead_of_broadcast`. The product `kitchen_zone` a line falls back to when no rule wins is gated the same way: a whitespace-only, padded, or control-bearing stored zone refuses `Validation` on `kitchen_zone` instead of broadcasting to every display; an empty zone is the legitimate unzoned spelling, and a winning rule makes the zone not bear. Pinned by `stored_inexact_product_kitchen_zone_refuses_at_resolve_instead_of_broadcast`. The fact side is gated too: a stored padded/control-bearing product `category_id` whose bearing core an active category rule names refuses `Validation` on `category_id` when that rule would win or tie-break the line if the category were exact, instead of silently falling back to the zone; an inactive, unrelated, or outranked rule stays legitimate. Pinned by `stored_inexact_product_category_refuses_at_resolve_instead_of_zone_fallback`. Edge-control spellings (e.g. an ESC suffix) bear the same way at all three comparisons; an interior control names a different spelling and an unrelated edge-control station entry stay legitimate. Pinned by `stored_edge_control_spellings_refuse_at_resolve_instead_of_misrouting`. The line-SKU fact side is gated the same way: a stored padded/control-bearing line `sku` whose bearing core an active SKU rule names refuses `Validation` on `sku` instead of silently falling back to the zone, with no rank exemption; an inactive or unrelated rule stays legitimate. Pinned by `stored_inexact_line_sku_refuses_at_resolve_instead_of_misrouting`. `resolve_targets` refuses a blank, padded, control-bearing, or invisible-only `restaurant_pos_id` as `Validation` on `restaurant_pos_id` before any lookup, instead of resolving to no devices; `save_rules` likewise refuses invisible-only scope/matcher/station spellings (blank save spellings keep the store's `Core` refusal). Pinned by `invisible_only_rule_identities_and_inexact_resolve_scope_refuse`. Invisible-*edged* spellings (U+00AD, U+200B–U+200D, U+2060, U+FEFF at either edge of a visible identity) refuse the same way at every one of those doors — resolve scope, stored matcher/SKU/category/zone/station/device-station identities bearing on the order, and `save_rules` scope/matcher/station — since they match nothing verbatim downstream; interior format characters stay part of a spelling. Pinned by `invisible_edged_routing_identities_refuse_at_save_and_resolve`.

Callers must gate: nothing here resolves a session or checks a permission.

A blank, padded, whitespace-, control-bearing, or invisible-only (zero-width/format characters only) `store_id` passed to `resolve_runtime_kds_plan` refuses `Validation` on `store_id`: it names no store, so the lookup would miss and report the legacy no-plan path, creating untargeted tickets instead of honouring the store's routing (or its deliberate routing-disabled plan). A well-formed store with no plan is still the legitimate legacy `None`. Pinned by `blank_or_padded_store_id_refuses_instead_of_legacy_downgrade`.

A blank, padded, whitespace-, control-bearing, or invisible-only KDS target names no display and never fires a ticket. In a runtime plan it is a non-route: `runtime_kds_target_instances` and `runtime_kds_hardware_targets` skip such target/hardware ids exactly like missing or non-string ones, so a blank-only plan routes nowhere and creates no unreachable ticket or unclaimable chit job (pinned by `blank_instance_ids_in_plan_are_not_routes`). A generic operation route is a KDS feed only when its `target_node_kind` is absent (legacy plan) or exactly `workspace`: a `warehouse` target is the stock-routing arm of the same pairing and never receives tickets, and any other or non-string kind likewise does not select. Pinned by `operation_route_to_non_workspace_target_is_not_a_kds_feed`. A ticket route is a chit endpoint only when its `target_node_kind` is absent (legacy plan) or exactly `hardware`: `runtime_kds_hardware_targets` does not select a `workspace`/`warehouse`/`branch-location`/blank/non-string-annotated target, so `build_kds_chit_jobs` builds no chit job for an instance that is not a printer. Pinned by `ticket_route_to_non_hardware_target_is_not_a_chit_endpoint`. Chit jobs dedupe per (order, hardware endpoint): two KDS instances routed to the same printer build one job for a ticket, not two identical chits (the first routed instance is kept); distinct printers each receive one. Pinned by `build_chit_jobs_prints_once_per_order_and_printer_across_instances`. At the direct door, `create_from_sale` refuses any such entry in `runtime_targets` as `KitchenError::Validation` on `target_instance_id` before creating anything, leaving the sale unconsumed for a corrected retry (pinned by `blank_target_instance_refuses_and_creates_no_unreachable_ticket`).

Auto-print fires only for active tickets (`pending`, `preparing`, `ready`): both auto-print doors skip served/cancelled tickets (and any unknown status, fail-closed), so a retried create-from-sale returning an already-served ticket cannot re-fire its chit and invite re-cooking; manual reprint doors stay ungated. The legacy auto-print door also dedupes within one batch: a ticket carried twice prints once, matching the routed path, and a terminal copy does not claim the ticket, so a stale served copy cannot suppress an active one. Pinned by `legacy_auto_print_dedupes_duplicated_order_in_batch`. Pinned by `auto_print_skips_terminal_tickets_but_manual_reprint_still_works`.

Chit printing tries the `kitchen` printer first and falls back to the `default` receipt printer when the kitchen printer is missing **or its print fails** — a registered-but-disconnected kitchen printer must not swallow the chit, since auto-print is best-effort and nobody would see the failure. The same device registered under both ids is attempted once, never retried as its own fallback; with no printer registered the chit is silently skipped. Pinned by `failing_kitchen_printer_falls_back_to_default`.

Core ticket creation/replacement (`create_kds_line_items`/`update_kds_order_items`, via `derive_kds_summary`, `crates/kasirmu-core/src/db/kds_lines.rs:513`) refuses any line `qty <= 0` and a quantity sum overflowing `i64` as `CoreError::Validation` on `qty` ("kds line quantity must be positive, got {qty}" / "kds line quantity sum overflow") before any line lands — never the schema CHECK as a raw Db error, and a negative line cannot launder the ticket count ([10, −5] is not 5). Pinned by `derive_kds_summary_refuses_negative_zero_and_overflowing_qty`, `create_kds_line_items_refuses_negative_and_zero_qty_by_name`, and `update_kds_order_items_refuses_negative_laundering_and_overflow_sum`.

## Remaining promotion work

The `kitchen-display` disable guard in `kasirmu_core::features` still
reaches into the core ticket tables directly to refuse turning the flag
off while tickets are open; it should ask this module instead.

## Promotion Checklist

- [x] KDS service bodies moved from `kasirmu-bridge` (2026-12-30)
- [ ] Subscribe to `order.fired` in `on_load` so tickets are created by event
      rather than by a direct call from the POS screen
- [ ] Move the overdue/SLA escalation timer into `on_start`, and cancel it in
      `on_stop` — a stopped module must leave no live timer behind
- [ ] Repoint the `kitchen-display` feature disable guard at this module
- [ ] Gate the UI on `kitchen-display` / `table-management`

See `modules/README.md` for the full promotion path.

## Re-verified 2026-12-09

> Superseded in part 2026-12-30: the KDS service layer (runtime-plan routing, chit
> printing, orders, devices, routing rules) now lives in this module, moved from
> `kasirmu-bridge`; "frontend-only / no Rust module owns ticket state" below no
> longer holds. The disable-guard and feature-flag observations still stand.

Nothing on this page had drifted. Re-derived:

- `modules/kitchen/manifest.json` still declares `["sales", "terminal"]` and the four
  permissions listed, and `KitchenModule` is registered in `platform/startup/src/lib.rs`.
- Both feature flags still depend on the restaurant vertical, and the disable guard still
  reaches into the ticket tables directly, exactly as the page says it must not forever:
  `KdsFeatureGuard` at `crates/kasirmu-core/src/features.rs:606`.
- That guard fails closed rather than reading an unreadable table as "no tickets open" — the
  test renames `kds_orders` out from under it
  (`crates/kasirmu-core/src/features_tests.rs:1148`).
- The frontend really is where the KDS lives today: `KdsScreen` exists under
  `ui/src/features/kds/`.

NOT re-measured: station routing or SLA escalation behaviour, since no Rust module owns
ticket state yet.

> last audited 09-12-26 by docs-auditor

Create-from-sale refuses a blank, whitespace-bearing (padded or interior), control-bearing, or invisible-only `store_id` (`Validation` on `store_id`, before the routing-disabled early return, sale left unconsumed for a corrected retry): the stamp is written verbatim onto the ticket, where the daily counter, ticket-prefix lookup, and tablet store filter match it exactly, so an inexact spelling would misfile a paid ticket under a store no consumer names. Pinned by `inexact_store_id_refuses_and_creates_no_misstamped_ticket`.

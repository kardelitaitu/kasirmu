---
title: Offline-First Mode
description: "How kasir.mu keeps selling with zero connectivity: the offline queue, checking queued sales, resolving conflicts, and cloud sync by plan."
category: guides
order: 7
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · Full audit at HEAD; the 2026-10-11 stamp below is kept verbatim as prior evidence. · FINDING 1 (major), "How it works": "once connected, the queue drains IN ORDER and the cloud confirms each item" — the drain order is by SyncPriority, not arrival: `crates/kasirmu-core/src/offline.rs` declares Critical=sales/voids, Normal=stock/inventory, Low=settings, and `order_for_push()` (:212) sorts on `(priority, created_at, id)`, so a later sale sends before an earlier settings change. `crates/kasirmu-bridge/src/offline.rs` reaches it through the shared rule (comment at :358). Corrected to name the tiers. · FINDING 2 (major), "The offline queue": the same "drains in order" sentence, same falsehood, plus the same page section — repaired to "by priority (SyncPriority …), oldest first within each tier". Two sites because the sentence appears twice; one edit each. · VERIFIED AND LEFT ALONE: the status screen really shows pending/synced/failed/conflicts plus last-synced and oldest-pending (shared-ui/locales/offline.ftl:12-25, rendered by ui/src/features/offline/OfflineQueueScreen.tsx:421-430); "Sync All" is a real button (offline-queue-sync-all, offline.ftl:8); the drain is genuinely AUTOMATIC and needs no user action — a 30-second sync daemon runs from `platform_startup::spawn_daemon("sync daemon", …)` (apps/desktop-tauri/src/lib.rs:468) on DEFAULT_SYNC_INTERVAL = 30s (platform/sync/src/daemon.rs:35); the manager gate on the queue screen (ui/src/features/offline/register.tsx `requiredRole: 'manager'`); the paid-plan framing (SubscriptionTier::supports_cloud_sync false for Free at crates/kasirmu-core/src/subscription/tier.rs:209-214, and offline-queue-plan-required "Cloud sync requires a paid plan" offline.ftl:20). · AMBIGUOUS, not changed: "the latest change wins for each record" stays as the page's user-level summary; platform/sync/src/conflict.rs is per-entity (version LWW, sale-status DAG rank, created-at LWW fallback), which this sentence does not contradict. · NOT re-measured: a live offline→online drain, and the conflict count surfacing on a running register. -->


## How it works

<svg class="docs-flow" role="img" aria-label="Offline flow: a sale is written to the local database first; online it syncs to the cloud, offline it waits in the queue and drains to the cloud when the connection returns; every register then updates." viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <marker id="flow-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--color-accent)"/>
    </marker>
  </defs>
  <rect x="8" y="32" width="130" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="73" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Sale or change</text>
  <line x1="138" y1="60" x2="160" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <rect x="160" y="32" width="145" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="232.5" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Local database first</text>
  <line x1="305" y1="60" x2="338" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <polygon points="338,60 390,28 442,60 390,92" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="390" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Online?</text>
  <line x1="442" y1="60" x2="492" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <text x="467" y="50" text-anchor="middle" font-size="12" fill="var(--color-muted)">yes</text>
  <rect x="492" y="32" width="115" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="549.5" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Cloud sync</text>
  <line x1="607" y1="60" x2="632" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <rect x="632" y="32" width="125" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="694.5" y="54" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="694.5" dy="0">All registers</tspan><tspan x="694.5" dy="15">update</tspan></text>
  <line x1="390" y1="92" x2="390" y2="158" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <text x="398" y="128" font-size="12" fill="var(--color-muted)">no</text>
  <rect x="325" y="158" width="130" height="44" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="390" y="185" text-anchor="middle" font-size="13" fill="var(--color-ink)">Offline queue</text>
  <line x1="455" y1="180" x2="530" y2="92" stroke="var(--color-accent)" stroke-width="1.5" stroke-dasharray="5 4" marker-end="url(#flow-arrow)"/>
  <text x="472" y="142" font-size="12" fill="var(--color-muted)">reconnect</text>
</svg>

Every change is written to the device's local database first. While offline
it waits in the queue; once connected, the queue drains — sales and voids
first, then stock changes, then settings — and the cloud confirms each item.

## Nothing stops at the counter

Sales, shifts, stock movements, and settings changes all write to the local
database first. A lost connection never blocks a transaction.

## The offline queue

Every change — a sale, a shift event, a stock movement, a settings update —
is appended to the outbound queue. When connectivity returns, the queue
drains by priority (`SyncPriority` — sales and voids, then stock changes,
then settings), oldest first within each tier, and the server acknowledges
each item. Every item is tracked as pending, synced, or failed, so nothing
disappears silently.

## Checking the queue

The Offline Queue screen (manager) shows how many items are pending, synced,
and failed, plus any conflicts, the last successful sync, and how old the
oldest pending item is. Use **Sync All** to drain immediately, pull to
refresh, or delete a stuck item. Items from the server that repeatedly fail
to apply are quarantined and can be requeued once the cause is fixed.

Stuck queue? See [Troubleshooting](../troubleshooting/) for the step-by-step fix.

## Conflicts

Because each register works on its own local data and merges are
order-based, conflicts are rare and resolve deterministically, **per record type** rather
than by one global rule: catalog, staff and tax records take the newer `version`; a sale's
status follows a fixed precedence (a completed sale is not undone by a later edit); and
stock movements *merge* instead of overwriting, so two registers that each sold the last
unit end with minus one, not with one of the two counts winning. Resolved conflicts surface as a count on the
queue screen, so you know it happened.

## Cloud sync and plans

Cloud sync moves the queue between registers and is part of paid plans. On a
plan without sync, the offline queue keeps working exactly the same — sales
are safe locally and drain the moment you upgrade. See
[Cloud Sync](../cloud-sync/) for what syncs and how to check its status.


<!--
### Re-verified 2026-12-08 — priorities still right, one summary sentence was too simple

Re-derived at HEAD. The priority tiers the page names are exactly the enum:
`SyncPriority` in `crates/kasirmu-core/src/offline.rs:15` is `Critical` (sales, voids — "must
propagate before anything else"), `Normal` (product creation, stock adjustments, inventory) and
`Low` (settings, branding, low-urgency metadata), and `order_for_push` at `:219` sorts through
`compare_for_push` at `:239`, whose key is `(priority, created_at, id)` — so the page's "sales and
voids, then stock changes, then settings, oldest first within each tier" is exact, and the
`offline_tests.rs:151` case pins it (`order_for_push_puts_critical_ahead_of_an_earlier_low_item`).

Also still exact: `DEFAULT_SYNC_INTERVAL` is 30 seconds (`platform/sync/src/daemon.rs:35`) and the
daemon really is spawned as `platform_startup::spawn_daemon("sync daemon", …)`
(`apps/desktop-tauri/src/lib.rs:468`); the queue screen is manager-gated
(`ui/src/features/offline/register.tsx:8`); `offline-queue-sync-all` is a real button
(`shared-ui/locales/offline.ftl:7`); the four counters — pending, synced, failed, conflicts — plus
last-synced and oldest-pending are declared at `offline.ftl:11-25`; deletes go through
`deleteOfflineItemScoped` and quarantined pulls through `requeueRemoteFailureScoped`
(`ui/src/features/offline/OfflineQueueScreen.tsx:9,13`, strings `offline-queue-delete`,
`offline-queue-quarantine-requeue`); and `supports_cloud_sync()` is false on Free and OneTime
(`crates/kasirmu-core/src/subscription/tier.rs:209-214`).

**The one correction.** The *Conflicts* section summarised the whole merge as "the latest change wins
for each record". The 2026-10-19 pass called that ambiguous and left it; measured against
`platform/sync/src/conflict.rs` it is not ambiguous but **partly wrong**, in the direction that
matters to a merchant: the module's own dispatch table (`:10-17`) sends `stock.*` to a **CRDT merge**,
not to any last-writer rule, and `sale.*` to a status-precedence resolver (`resolve_sale_lww` at
`:123`) rather than to a timestamp. Only catalog/staff/tax (`resolve_version_lww` at `:85`) and the
unmatched fallback (`resolve_lww` at `:59`, created-at) are last-writer-wins. A reader who trusted the
old sentence would expect one of two conflicting stock counts to survive; in fact they combine. The
paragraph now names the three behaviours without naming code.

> last audited 08-12-26 by docs-auditor
-->

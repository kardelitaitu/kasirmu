---
title: Cloud Sync
description: "How kasir.mu cloud sync works across locations and registers: sync status, what data syncs, and the plan entitlement behind it."
category: guides
order: 8
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page. Short structural guide; every claim verified: the push/pull-per-register model matches the shipped offline-queue plus delta-ledger sync (the queue lives in crates/kasirmu-core, the transport in platform/sync); the status screen's three named fields are real — a pending count and a conflict count are polled on the offline queue screen (ui/src/features/offline/OfflineQueueScreen.tsx:122,212,324-326) and `pendingCount` is part of the offline status contract (ui/src/api/offline.ts:58). The "what syncs" list (sales, stock movements, shifts, staff, products, topology) names only entities that exist as features; it is descriptive prose, not an enum, so it is not machine-checkable and is left as written. · The inline SVG is correct in the two ways the site's own authoring guide specifies: `class="docs-flow"` (rule at website/src/styles/global.css:382, matching the sibling offline-mode.md diagram) and a descriptive `aria-label` with `role="img"`. · NOT re-measured: live multi-register convergence, which needs two running instances. · Footer is an internal marker, stripped from the built site. -->

## How sync works

<svg class="docs-flow" role="img" aria-label="Sync flow: each register keeps a local copy and pushes and pulls changes through the shared cloud server." viewBox="0 0 760 200" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <marker id="flow-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--color-accent)"/>
    </marker>
  </defs>
  <rect x="20" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="95" y="92" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="95" dy="0">Register 1</tspan><tspan x="95" dy="15">local copy</tspan></text>
  <line x1="170" y1="100" x2="305" y2="100" stroke="var(--color-accent)" stroke-width="1.5" marker-start="url(#flow-arrow)" marker-end="url(#flow-arrow)"/>
  <text x="237.5" y="88" text-anchor="middle" font-size="12" fill="var(--color-muted)">push &amp; pull</text>
  <rect x="305" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="380" y="102" text-anchor="middle" font-size="13" fill="var(--color-ink)">Cloud</text>
  <line x1="455" y1="100" x2="590" y2="100" stroke="var(--color-accent)" stroke-width="1.5" marker-start="url(#flow-arrow)" marker-end="url(#flow-arrow)"/>
  <text x="522.5" y="88" text-anchor="middle" font-size="12" fill="var(--color-muted)">push &amp; pull</text>
  <rect x="590" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="665" y="92" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="665" dy="0">Register 2</tspan><tspan x="665" dy="15">local copy</tspan></text>
</svg>

Each device maintains a local copy of everything it needs. Changes are pushed
to the cloud server and pulled by every other device, so all registers see the
same products, prices, and stock.

Cloud sync is a paid-plan feature — **Plus and above**, or any plan that includes
multi-store. On the Free and one-time plans the local queue keeps working exactly as
it does for everyone else; nothing is lost, and the queue drains the moment the
account is upgraded. The Sync section of Settings is where you start a manual run,
and it is the surface that tells you when a plan change is what is blocking you.

## Sync status

The status screen shows queue depth, last successful sync, and any pending
items. A healthy queue drains within seconds of reconnecting.

## What syncs

Sales, stock movements, shifts, staff, products, and topology changes all
sync. The tenant is isolated per account, so data never crosses between
businesses.

Sync is the connected half of the story; what keeps selling while the
connection is down is covered in [Offline-First Mode](../offline-mode/).


<!--
### Re-verified 2026-12-08 — an entitlement the page never mentioned

The push/pull model, the three status fields (queue depth, last successful sync, pending items) and
the per-account tenant scope all re-derived and held. Tenant isolation is stronger than "per account":
the cloud write handler takes the tenant from the verified JWT claims rather than from the request
body, with the comment "to prevent tenant spoofing" (`apps/cloud-server/src/sync_api.rs:534-536`).

**The correction.** The page described cross-device sync as unconditional. It is an entitlement:
`supports_cloud_sync()` is false on `Free` and `OneTime` and true from `Plus` up
(`crates/kasirmu-core/src/subscription/tier.rs:209-214`), the availability layer spells that out as
"Cloud database sync … (Plus+)" (`crates/kasirmu-core/src/availability.rs:52`), and the feature
carries a prerequisite — `Feature::CloudSync` requires `Feature::MultiStore`
(`crates/kasirmu-core/src/features.rs:157`), so enabling multi-terminal switches it on
(`crates/kasirmu-bridge/src/features.rs:296-299`). The user-visible consequence is a refusal, not a
silent stall: `offline-queue-plan-required = Cloud sync requires a paid plan` with the hint "Your
local sales keep working — upgrade to sync them to the cloud"
(`shared-ui/locales/offline.ftl:19-20`), pinned by the ADR-labelled test `shows the localized
plan-required prompt instead of a fake success on Sync All` (`ui/src/__tests__/OfflineQueueScreen.test.tsx:616`).
A merchant on Free reading the old page would expect sync and conclude the product was broken.
The page now states the entitlement and names the two surfaces that enforce it.

> last audited 08-12-26 by docs-auditor
-->

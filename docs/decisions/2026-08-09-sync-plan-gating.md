<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-sync-plan-gating-audit-stamps.md -->

# ADR: Gate cloud sync behind a paid plan

**Date:** 2026-08-09 · **Status:** Complete (E1–E4) · **Owner:** buffy

## Problem

Cloud sync is a paid feature: a tenant on the `free` plan may run the POS
fully locally (sales, offline queue writes, KDS, topology) but must not be
able to push/pull to the cloud server. There was no plan concept anywhere
in the stack, and nothing stopped a free tenant from syncing.

## Decision

Enforce the gate **server-side**, keyed off the **`tenant_id` in the JWT
claims** — never trust the client to self-report its plan, and never take
the tenant from the request body (tenant spoofing).

- **Plan state** lives in a new `tenant_plans` table keyed by `tenant_id`
  (migration `126`). Plans are per-store, not per-terminal: every terminal
  of a store inherits the store's plan (`sync_terminals.tenant_id` joins to
  it). Values: `free` | `pro`, validated by a `CHECK` constraint.
- **Enforcement** is a `plan_middleware` on the sync router, layered
  between `auth_middleware` (provides claims) and the handlers — the same
  position as `rate_limit_middleware`. Free tenants get a structured
  `403 {"error":"plan_required"}`; pro tenants pass through.
- **Opt-in via `OZ_ENFORCE_PLANS=1`.** When unset (dev/local Docker)
  nothing changes — no plan row = allowed, matching the `OZ_ADMIN_KEY`
  "open when unset" pattern. When set (production), fail closed: a missing
  row is treated as `free`.
- **Admin endpoint** `PUT /api/v1/tenants/{tenant_id}/plan` sets a plan,
  gated by the same `OZ_ADMIN_KEY` as token minting. Stripe webhook
  scaffolding already exists in `webhooks.rs` for a future billing hookup.
- Only `/api/sync/*` is gated. Local POS remains fully functional on free.

### Client behaviour (E3)

A `plan_required` response must be **terminal**: no token refresh, no
retry spin, and critically **no quarantine** — queued items stay `pending`
(they are valid, just unsendable on a free plan). The daemon backs off and
surfaces the reason; the UI shows "Sync requires a paid plan" rather than
"disconnected" (E4).

Implemented: `SyncError::PlanRequired` (platform-sync) and
`SyncHttpError::PlanRequired` (`kasirmu-core`) are classified from a structured
`403 {"error":"plan_required"}` in push/pull/snapshot, and the daemon
treats the variant as terminal — no refresh (the refresh path matches only
`AuthExpired`), no in-tick retry, and queued items stay `pending`. A
daemon regression test asserts the error surfaces, the item is untouched,
and each endpoint is hit exactly once per tick.

### UI surfacing (E4)

`SyncAttemptResult` carries a `plan_required` flag. The desktop `sync_run`
command sets it on a plan gate and — unlike other errors — does NOT mark
queued items failed: they stay `pending` and sync automatically after an
upgrade. The Sync settings section renders a dedicated "Cloud sync
requires a paid plan" block (localized en/id) with a hint that local sales
keep working, instead of a generic sync error.

## Alternatives considered

- **402 Payment Required** instead of 403: 403 keeps consistency with the
  existing client error classification; 402 adds no benefit for a
  self-hosted server. Chose 403.
- **Client-side gating**: rejected — trivially bypassable, and the client
  is not the source of truth.
- **Plan embedded in the JWT**: rejected — stale up to token expiry (24h);
  a per-request DB check is cheap (sync is ~1 req/60s per terminal) and
  takes effect immediately.

## Files

- `crates/kasirmu-core/migrations/20260813_init.sql:890` — `tenant_plans` table
- `crates/kasirmu-core/src/db/plans.rs` — `TenantPlan` + `Store` get/set/list
- `crates/kasirmu-api/src/routes/plans.rs` — admin plan endpoint
- `apps/cloud-server/src/sync_api.rs` — `plan_middleware` + tests

## Follow-ups

- E3: client `PlanRequired` classification, daemon no-retry/no-quarantine.
- E4: UI status state + upgrade CTA.
- Stripe webhook → `set_tenant_plan` wiring (scaffolding exists).

## Completed follow-up: Stripe subscription webhook wiring

The Stripe webhook (`apps/cloud-server/src/webhooks.rs`) now turns
subscription lifecycle events into plan changes:

- **Event routing.** `customer.subscription.created` / `.updated` /
  `.deleted`, `checkout.session.completed`, and `invoice.paid` are routed
  to a plan-update path; all other events keep the existing
  finalise-sale flow.
- **Tenant resolution.** The `tenant_id` metadata set on the Checkout
  Session (forwarded onto the subscription) is used when present; for
  events that carry only a customer id (`invoice.paid`, deleted), the
  `stripe_customers` table (`crates/kasirmu-core/migrations/20260813_init.sql:809`) resolves the
  tenant. Unresolvable events are acknowledged with 200 `ignored` so
  Stripe stops retrying.
- **Amendment 2026-12-28 (`42690752b`) — a stale event must not remap
  the customer.** Tenant resolution is read-only: the
  `(customer, tenant)` mapping a metadata-carrying event names is
  recorded only after the ordering guard accepts the event, so a
  stale event for a previous tenant cannot remap a reassigned
  customer back and misdirect every later customer-only event. A
  mapping write failure answers 500 so Stripe retries, rather than
  silently stranding later events as unresolvable.
- **Plan mapping.** `active`/`trialing`/`past_due` → `Pro`,
  `canceled`/`unpaid`/`incomplete_expired` and `customer.subscription
  .deleted` → `Free`, `invoice.paid` → `Pro`.
  Unknown statuses leave the plan unchanged.
- **Amendment 2026-12-26 (`4b3db6681`) — grants bind to a paid,
  allowlisted price.** `checkout.session.completed` alone **never
  grants** (unpaid/async/one-off checkouts included); the subscription
  event that follows does. A Pro grant requires an allowlisted price id
  from `STRIPE_PRO_PRICE_IDS` (comma-separated `price_...` ids; empty or
  unset is fail-closed and grants nothing), and `trialing`/`past_due`
  grant only with an allowlisted price. `invoice.paid` additionally
  requires status paid, `amount_paid > 0`, and a subscription link.
  Downgrades still apply regardless of price. The plan-mapping bullet
  above previously read `checkout.session.completed`/`invoice.paid` →
  `Pro` unconditionally; that is superseded by this amendment.
- **Wiring.** The webhook calls `Store::set_tenant_plan` directly — the
  same function the admin endpoint uses — so a paid subscription
  upgrades the tenant's sync plan with no operator action.

To adopt: set `tenant_id` metadata on Stripe Checkout Sessions
(`subscription_data.metadata` / `metadata`) so the first event can learn
and persist the customer → tenant mapping.

> last audited 11-10-26 by docs-auditor

<!-- Spec: tenant lifecycle management (admin API + UI) · 2026-08-31 · status: SHIPPED (server + UI, 2026-08-31) · owner: Coding Agent 4 · grounded in apps/license-server/admin_dashboard.go @ 0.0.34, paddle_webhook.go upsert, web_dashboard.go device revoke -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 7 minor) · Re-audit of the tenant-lifecycle spec; the 2026-09-29 stamp is preserved at the bottom as plain quoted text (delimiters stripped so it cannot nest). · SHIPPED STANDS, and it is substantiated at source rather than inherited: all eight Go files exist, the admin SPA is 8 files under website/public/admin, and all five operations this spec set out to add have real handlers — handleAdminUpdateTenant (admin_tenant_lifecycle.go:148), handleAdminRevokeDevice (:384), handleAdminGrantSubscription (:465), handleAdminDeleteTenant (:623) — plus deleteSessionsForTenant, the by-tenant session sweep §5 required. · WHAT WAS STALE WAS COORDINATES, SIX OF THEM, and the prior pass had explicitly deferred one of the two classes. The line numbers in the Ground-truth table had all drifted in files that grew: adminAuth :62→:64, the B29 renew anchor :268-277→:293-297, adminDashboardVersion :38→:40, handleWebRevokeDevice :178-217→:191, the otpStore session map :123-151→:94-151 (webOtpStore at :100), and the paddle signing template :942-996 → the signSubscription call sites at :1108/:1301/:1351/:1406. A table whose whole purpose is "where to look" is the one place a stale line number costs a reader directly. · THE VERSION LINE IS NOW HANDLED RATHER THAN MERELY NOTED. The prior stamp declined to touch the 0.0.34 vocabulary and was right to — the gate literal is a deliberate floor — but it left the header's "Remaining: user-run Northflank redeploy" reading as live. A dated correction now sits under it naming the current 0.0.41 and restating why the literal must NOT be bumped. The published number in the Ground-truth table is updated to 0.0.41 with the 0.0.33 kept as the historical reading. · LEFT AS WRITTEN: the 22/22 fresh-volume boot figures and the deployment checklist (a recorded verification run and an operator procedure), and the five out-of-scope items. · NOT re-measured: a live admin-API round-trip, the production smoke, and the version-gate behaviour against a real redeploy. · Superseded 2026-09-29 body:

Audit stamp: 2026-09-29 · docs-auditor · status: ACCURATE AND SHIPPED — 1 stale status line, deliberately NOT "fixed" · Audited on branch 0.0.40. This spec claims SHIPPED (server + UI, 2026-08-31) and that claim is fully substantiated: all eight Go files it names exist in `apps/license-server` (`admin_dashboard.go`, `web_dashboard.go`, `web_otp.go`, `paddle_webhook.go`, `handler_test.go`, `status.go`, `admin_lifecycle_test.go`, `admin_dashboard_test.go`), the admin SPA exists at `website/public/admin`, and every endpoint in §1–§5 is present in the tree — the renew path and `/api/v1/admin/health` in `admin_dashboard.go`, and `grant-subscription` plus the device routes in `admin_lifecycle_test.go`, which is the right place to look because they are the contract tests for exactly these handlers. The five operations this spec set out to add (edit contact, revoke device, delete tenant, grant subscription, exact expiry) are all real. · THE ONE STALE LINE, and why I did not touch it: the header still says "Remaining: user-run Northflank redeploy, then production smoke". That redeploy is long superseded — `adminDashboardVersion` in `apps/license-server/admin_dashboard.go:40` now reads `0.0.40`, five minor versions past the 0.0.34 this spec was waiting on. I have deliberately left the whole 0.0.34 vocabulary in place, and that restraint is the substantive point of this stamp. The number in §6 ("`adminDashboardVersion` 0.0.33 → 0.0.34") and in the header gate is a FLOOR, not a target: `website/public/admin/admin.js:398` tests `>= '0.0.34'`, which is exactly the right shape for a deploy-order guarantee, because a server at 0.0.40 legitimately satisfies a floor written when the capability first appeared. Bumping that literal to 0.0.40 would be a real regression — it would hide every control from any server between 0.0.34 and 0.0.39, which are all servers that do have the feature. The right change is to the one status sentence, and even that is the author's call since the redeploy outcome is an operational fact this audit cannot observe. · Worth noting as a positive: `apps/license-server/admin_dashboard_test.go:150-153` carries a comment explaining that the version assertion once compared a literal against itself and so "could never fire", and that this is why the constant sat unnoticed from 0.0.34 through 0.0.36. That is the self-correcting kind of test comment. · NOT re-measured: the 22/22 fresh-volume boot figures and the deployment steps, which are a recorded verification run and an operator checklist respectively. · No stamp or footer existed on this file before this pass. -->

# Tenant Lifecycle Management — Admin API + UI

> **Status: SHIPPED.** Server endpoints + admin UI live; end-to-end verified
> 22/22 (boot gates, migrations on fresh volume, PATCH/409/no-op, grant with
> real signing + grace, device revoke idempotency, cascade delete row-level).
> Website deployed (2026-08-31) behind a server-version capability gate
> (`/admin/health` ≥ 0.0.34), re-probed on every detail-dialog open.
> Remaining: user-run Northflank redeploy, then production smoke.
>
> **Correction (2026-10-11, docs-auditor):** that redeploy has long since happened —
> `adminDashboardVersion` reads **0.0.41** (`admin_dashboard.go:40`), seven minor versions past
> the 0.0.34 this spec was gated on, so the "Remaining" line above is historical. The
> **0.0.34 literal stays**: `website/public/admin/admin.js:398` tests `>= '0.0.34'`, which is
> the correct shape for a deploy-order guarantee — bumping it would hide every control from a
> server between 0.0.34 and 0.0.40, all of which do have the feature.

## Problem

The admin dashboard can only flip tenant status (`activate`/`revoke`), extend days
(`renew`), and change tier (`tier-override`, silent no-op without a subscription).
Five operations an operator needs are impossible without direct DB access:

1. Fix a wrong **email/phone** (typos made at registration)
2. **Revoke one device** (stolen/retired POS instance) — tenants can do this
   themselves via `/api/v1/web/devices/{id}/revoke` but the admin cannot
3. **Delete a tenant** (test accounts, GDPR-style removal) — no path at all
4. **Grant a subscription manually** — transfer/e-wallet customers who paid
   outside Paddle/Midtrans currently have no subscription record, so renew and
   tier-override both dead-end
5. **Set an exact expiry date** — renew is days-only, so "align all tenants to
   the 1st" requires arithmetic and is wrong for already-expired subs

## Ground truth (verified in code)

| Fact | Where |
|---|---|
| Admin middleware `adminAuth` (Bearer `OZ_ADMIN_KEY` or admin web session) | `admin_dashboard.go:64` |
| `tenants` fields: email (EmailField), phone, api_key, status(active/suspended/revoked), email_verified, created | `handler_test.go:54` mirrors production schema |
| `subscriptions` requires `signed_payload` + `signature`; status values include active/expired/grace_period/revoked/paused; relation `tenant_id` set as `[]string` | `handler_test.go:100` |
| Subscription creation + signing template: build `SubscriptionPayload`, `signSubscription`, set quotas via `tierQuotas(tier, bundle)`, grace via `calculateGraceUntil(expiresAt)` | `paddle_webhook.go` (`signSubscription` call sites at :1108, :1301, :1351, :1406) |
| Device revoke (idempotent, sets `revoked_at`, ownership check; unknown/cross-tenant both 404, DB lookup failure 500) | `web_dashboard.go:193` (`handleWebRevokeDevice`) |
| `license_keys.activated_by` relation → tenants (MaxSelect 1, not required) | `handler_test.go:82` |
| `otpStore.sessions[tokenHash] → webSession{tenantID}`; `deleteSession(hash)` exists, no by-tenant sweep | `web_otp.go:94-151` (`webOtpStore` at :100) |
| B29 renew anchor: `max(now, expires_at)` + days | `admin_dashboard.go:293-297` |
| `adminDashboardVersion = "0.0.41"` (was 0.0.33 when this spec waited on the 0.0.34 lock) | `admin_dashboard.go:40` |

## New endpoints (all behind `adminAuth`; all additive)

### 1. `PATCH /api/v1/admin/tenants/{id}` — edit contact
Body: `{"email": "...", "phone": "..."}` (either may be omitted).
- Email: `normalizeEmail`, must parse as email (PocketBase EmailField enforces on save too), uniqueness check first → `409 {"error": "email already in use"}` on collision.
- Phone: trim, store verbatim (validation stays client-side lenient).
- Refuse changing the admin tenant's email (would break `adminAuth` mapping) → `400`.
- Response: same shape as `GET /tenants/{id}` detail.

### 2. `POST /api/v1/admin/tenants/{id}/devices/{deviceId}/revoke`
Mirror of `handleWebRevokeDevice` with `adminAuth` instead of session auth.
- 404 when device missing **or** `tenant_id` mismatch (no existence leak).
- Idempotent: already-revoked → `200 {"status":"revoked","revoked_at":existing}`.
- Sets `revoked_at` = now UTC. `/status` already honors it (status.go:106).

### 3. `POST /api/v1/admin/tenants/{id}/renew` — extended (backward compatible)
Body gains optional `"expires_at": "YYYY-MM-DD"`. Rules:
- Both `days` and `expires_at` → `400`; neither → `days` defaults 365 (unchanged), where "neither" means an empty body or `{}` only — an unknown/misspelled field, explicit `null`, `days:0`, or empty `expires_at` → `400`, subscription untouched (never the silent default year).
- Date is **inclusive**: stored as `23:59:59Z` of that date (operator intent: "paid through Aug 1").
- Must be in the future → `400 {"error": "expires_at must be in the future"}`.
- **Re-signs** the subscription with the new expiry (payload must match the row or offline POS trust breaks) — same `signSubscription` path as B29.
- No subscription → 404 (unchanged).

### 4. `POST /api/v1/admin/tenants/{id}/grant-subscription`
Body: `{"tier_key": "pro", "months": 12 | "expires_at": "YYYY-MM-DD", "reason": "transfer payment #123"}`.
- Exactly one of `months`/`expires_at`; neither → months=12. `reason` required (audit).
- Tier validated against `TierPriceUSD` → `400` on unknown.
- If the latest subscription is `active` → `409 {"error": "active subscription exists; use renew or tier-override"}` (expired/grace/revoked/paused/none → create).
- Creates via the webhook template: quotas from `tierQuotas(tier, "")`, `status=active`, `starts_at=now`, `expires_at` = now+months or the date, `grace_until=calculateGraceUntil`, `payment_provider="manual"`, `paddle_sub_id=""`, signed payload + signature.
- Also flips the tenant status to `active` (a paid tenant should not stay `revoked`).
- Response: `{"status":"active","expires_at":...,"tier_key":...}`.

### 5. `DELETE /api/v1/admin/tenants/{id}` — guarded cascade
Body: `{"confirm_email": "..."}` — must equal the tenant email (case-insensitive), else `400`.
- The delete serializes on the per-tenant lock (`tenantLocks`) every other admin/tenant/webhook tenant writer holds, re-fetches the tenant row under it (vanished under lock → `404`), and holds the lock through the cascade: `confirm_email`, the admin-tenant guard, and the cascade all read the fresh row, so a contact edit or grant/activate/webhook landing mid-delete can neither slip a stale confirm past the guard nor leave live rows attached to the erased tenant.
- Refuse deleting the admin tenant (`OZ_ADMIN_EMAIL` match) → `403`.
- Cascade order: `tenant_machines` (delete rows) → `subscriptions` (delete rows) → `license_keys.activated_by == tenant` (clear the relation, **keep the key records** — financial audit trail) → drop all web sessions for the tenant (new `deleteSessionsForTenant` helper on `otpStore`) → delete the tenant record.
- Response: `{"deleted": true, "machines": N, "subscriptions": N, "keys_unlinked": N}` + server log with reason context.
- PocketBase relation deletes would otherwise orphan: this is the reason for explicit ordering.

### 6. Version honesty
`adminDashboardVersion` `0.0.33` → `0.0.34` (repo lock), test pin updated.

## Admin UI (website/public/admin)

> Shipped in `2026-08-31` (+ per-open version re-probe). The gate also keeps the
> deploy-order guarantee: nothing new is offered until the server reports
> 0.0.34, so an early website deploy is safe.

- **Detail modal — Devices section** (shipped): machine_id (mono), last seen via `relTime`, "Revoked" badge for revoked devices; per-device Revoke is single-click (busyWrap single-flight) — device revoke is idempotent server-side, so no email gate — then re-opens the detail dialog fresh.
- **Detail modal — Edit contact** (shipped): email + phone fields with Save → `PATCH`; on 409 an inline "email already in use" hint; no-op save just closes.
- **Renew dialog** (shipped): quick "+365d" button **or** an exact-date input + "Set exact date" (server validates future + inclusive 23:59:59Z; no client-side min). No-subscription guard unchanged (disabled button + tip pointing at Grant).
- **Grant subscription** (shipped): when no subscription exists, the disabled Renew is joined by "Grant subscription" → dialog (tier select, months number default 12, or exact date, required reason input; reason-missing blocks client-side).
- **Delete tenant** (shipped): full-width `btn-bad` at the modal foot → confirm modal reusing the revokeConfirmModal email-gate pattern with `opts` (custom title/hint/confirm label + cascade warning line: devices + subscriptions removed, license keys unlinked but preserved).
- **Version gate** (shipped): every Phase-4 control renders only when `/admin/health` reports ≥ 0.0.34; boot probe + re-probe on each detail-dialog open, so a panel left open across the server redeploy heals without a page reload.
- All strings via `STRINGS`; flash on success; list refresh after mutations (now cheap thanks to tab caching).

## Tests (Go, `admin_lifecycle_test.go` + `admin_dashboard_test.go`)

Shipped and green: edit (both/409/admin-email/400/401/403), device revoke
(set/idempotent/404), renew (exact-date re-sign `2027-03-15T23:59:59Z`, days
anchor, 400s, 404), grant (manual provider, quotas, status flip, plus-no-kds,
default 12mo, rejections), delete (cascade + guards), parser tests, version
pin 0.0.34. **Beyond the suite:** fresh-volume boot E2E of the HEAD binary —
22/22 including signature storage, grace recalc, and row-level cascade proof.

## Deployment order

Superseded by the version gate: the website shipped first (`2026-08-31`) and is
safe against the old API — all new controls stay hidden until the server
reports 0.0.34. Remaining steps:

1. **You:** push (explicit order required) → **Northflank Redeploy** (dashboard).
2. **Then verify:** `/api/v1/admin/health` reports `0.0.34` (the admin UI
   health card shows it), the detail dialog self-heals the new controls on its
   next open, and a production smoke of one grant + one device revoke.

## Out of scope (later)

- Bulk operations, tenant create (registration flow already exists), audit-log UI, subscription pause/resume from admin (endpoints exist tenant-side).

> last audited 11-10-26 by docs-auditor

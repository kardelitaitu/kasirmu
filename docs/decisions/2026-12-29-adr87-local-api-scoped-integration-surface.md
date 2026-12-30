---
num: 87
area: api
title: "ADR-87: The local API becomes a scoped integration surface — keys and write scopes before network"
status: ACCEPTED (2026-12-29) — owner approved the Phase 1 + Phase 2 plan and defaults; slices 1-7 landed 2026-12-29: D7 keys, D6 WRITE_KEY_MAP, D8 mint allowlist + integration presets + image batch alias, D1 sales/refunds lists, D2 stock snapshot, D3 daily summary / SCOPE_LOCAL, D4/D5 API keys incl. IPC doors, handler gate replacement, unified mint with dashboard default (see implementation note); remaining: Phase 3 (LAN, webhooks); final verification landed 2026-12-29 (bf707be82)
---

# ADR-87: The local API becomes a scoped integration surface

**Status:** ACCEPTED (2026-12-29) — the owner approved the Phase 1 + Phase 2 plan and its
defaults on 2026-12-29. This record is that decision. Implementation note
(2026-12-29): landed the same day — D7 three keys (`098ce5937`, registry 101
keys / 17 sensitive, in no staff preset; `products:upload_images` also in the
API terminal preset), D6 `WRITE_KEY_MAP` census 21 = 9 grantable + 1
read-class + 1 terminal channel + 10 admin-only (`4bdaeabe9`), D8 mint
allowlist (`2f5b65908`), D1 sales/refunds lists with both-engine indexes
(`b68abaf4a`, `c566d8078`, OpenAPI `4adc04705`), and D2 stock snapshot
(`146a3f675`, OpenAPI `48d972d95`; `inventory:view`, carried by the
`dashboard` preset and mintable), and D3 daily summary (`f03c8095b`,
OpenAPI `6aaa948ec`; `SCOPE_LOCAL`, local mount only, cloud 404). D4/D5
backend landed 2026-12-29: schema + store (`7abeb808d`, SQLite and
regenerated Postgres twin — DDL presence only, cloud key auth still absent
and `kasir_…` bearers invalid on the cloud mount), key-auth door with
scoped claims (`a3297513c`), global-DB verification with fail-closed store
binding wired into the desktop local API (`9a78eddb6`), and D5 lifecycle —
rotation revokes all live keys in the same transaction as the secret
write, backup/restore/pre-migration copies are stripped of key rows,
write-audit rows carry `key_id` (`b27c32e49`), and the D4
mint/list/revoke IPC doors (`53a9fae53`; IPC-only mint, so no HTTP door
creates a key). Slice 5 landed 2026-12-29: the handler gate replacement
(`5172941fa` — on the grantable master-data routes scope replaces the
install-secret admin factor, so a scoped token or API key writes with
no `X-Admin-Key`, while a legacy token keeps that factor and terminal
identity stays refused on master-data writes), the four integration presets
`accounting` / `inventory-sync` / `catalog-sync` / `ecommerce-sync` on
every mint door (`e1ffa0fad`), the unified mint (`c51faa761` — one of
`preset`, `permissions`, or `full_access: true`, scopeless defaulting to
the `dashboard` preset per D9 Stage A, deprecated `read_preset` /
`read_permissions` aliases must agree), and the image batch alias
(`eb2234105` — `POST /api/v1/images:batch` registered to the batch
handler the push client already posts to, census now 22 = 10 grantable
+ 1 read-class + 1 terminal channel + 10 admin-only, client path pinned
to the router by contract test; paired-terminal image push works). The
unpaired sync fallback mints with explicit `full_access: true`
(`9ae39343a`), so the dashboard default does not silently narrow the
operator sync credential. Slice 6 UI landed 2026-12-29
(`7b6b1ce8f`, `b830e164d`, `068132041` — API keys panel with
create/list/revoke/revoke-all and shown-once plaintext, preset picker
with explicit choice for keys and `dashboard` default for tokens,
full-access acknowledgement gate, 90/365/never key expiry choice,
rotation copy naming the revoked-key count, stale 30-day token hint
corrected to the 24-hour cap, en/id parity). Slice 7 docs/OpenAPI
landed 2026-12-29 (`e4978d49f` — every operation in the base/cloud and
local documents carries generated `x-auth-class`,
`x-required-permissions`, `x-admin-key`, and `x-legacy-full-access`
extensions checked both directions against `READ_KEY_MAP` /
`WRITE_KEY_MAP` and the admin census, mutation-proven, with
`apiKeyAuth` advertised only on the local document; `8d638d261` +
`e1bafb3b8` — EXTENDING scoped-integration truth and worked curl/Python
recipes for the four integration presets; wiki Local-API pages updated
locally, unpublished). Cloud-only operations merged by the cloud server
(sync, webhooks, docs, payment) did not yet carry the auth extensions at
that point; `annotate_auth` was exported for that census. That residual
closed 2026-12-30 (`858c4191c`): the cloud server now runs `annotate_auth`
with `MountSurface::Cloud` over its cloud-only paths before merging them
(`apps/cloud-server/src/openapi.rs`), and the census in
`crates/kasirmu-api/src/spec/auth.rs` classifies all 19 cloud-only
operations — 8 `tenant-bearer`, 3 `provider-signature`, 4 `admin-key`,
4 `public` — with an unclassified operation panicking by name instead of
shipping unannotated. Final verification landed 2026-12-29 (bf707be82): a committed end-to-end test drives a real loopback mount with real global/store SQLite files through key creation, sales/refunds/stock/daily reads, scoped writes without the admin key, refusal taxonomy, revocation, rotation, wrong-store and cloud-mount refusals; the EXTENDING accounting recipe ran verbatim against the same mount shape. Phase 1+2 verdict: good with residuals — cloud-only operations still lacked auth extensions at the verdict (closed 2026-12-30, `858c4191c`, above), D9 Stage B/C and the OZ_TERMINAL_READ_TIER escape hatch remain release-train work, tier gating is undecided, and the wiki pages are unpublished until this branch merges. Not yet landed: Phase 3 (LAN exposure, webhooks).
**Date:** 2026-12-29
**Owner:** the owner (ruling); API/local-api lanes own enforcement
**Related:** ADR-75 (legacy token full access is loopback-only; this record decides its §5
mint-scope endgame), ADR-55 (server origin model), ADR-85 (LAN trust model), ADR-86 (TLS and
transport policy), `crates/kasirmu-api/src/read_tiers.rs`,
`crates/kasirmu-api/src/routes/tokens.rs`, `crates/kasirmu-local-api/src/lib.rs`,
`platform/sync/src/image_push.rs`
**Tags:** api, local-api, tokens, api-keys, permissions, integrations, scopes

---

## 1. Context

The local API embeds the shared `kasirmu-api` router on loopback (`127.0.0.1:3099`, default
off, one store at a time, same SQLite file the register UI reads). It is a merchant script API,
not yet an external-integration API. Investigation on 2026-12-29 found four facts that shape
this decision:

- **Write auth has four tiers, not two.** Public mint; admin-router routes behind
  `require_admin_middleware`; protected routes with an in-handler operator gate
  (`require_admin_write`, `crates/kasirmu-api/src/routes/tokens.rs:203`) requiring the
  `X-Admin-Key` header; and protected JWT-only routes (sales create/status, images, topology)
  with no permission check. On the local mount the admin key **is** the per-install signing
  secret (`crates/kasirmu-local-api/src/lib.rs:664`), so a script that wants to adjust stock
  today must hold the install secret itself. A write scope that merely stacks on top of that
  factor would be decorative; it must replace it on grantable routes.
- **The read presets match almost no routes.** `dashboard` and `audit` carry
  `reports:view` / `analytics:view` / `audit:view`
  (`DASHBOARD_PRESET` / `AUDIT_PRESET`, `crates/kasirmu-api/src/read_tiers.rs:418-426`), none of which gates a GET route today.
  There is no sales list, no refunds list, no stock snapshot, and no daily summary, so an
  accounting integration cannot sync incrementally at all.
- **Refunds are invisible to sales sync.** Refunds live in a separate table and do not bump
  the sale's `updated_at` or change its status, so a sales-only feed understates refunds.
- **There is no local-only scope.** The OpenAPI split knows `SCOPE_BOTH` and `SCOPE_CLOUD`
  (`SCOPE_BOTH` / `SCOPE_CLOUD`, `crates/kasirmu-api/src/spec/mod.rs:42-44`) and nothing else; the same router mounts in
  cloud (Postgres) and local (SQLite). Any endpoint whose query is SQLite-only and
  tenant-unscoped — the existing daily-revenue and payment-breakdown report queries are both —
  cannot be served on the cloud mount without leaking across tenants.

Two further hazards were verified. Mint validation accepts **any registered permission key**
into a token claim; keys such as `sales:void` or `staff:create` are inert today only because
the gate refuses every scoped non-GET, so the moment write scopes land, mint must become an
allowlist or every never-grantable route below becomes grantable by naming its key. And the
desktop image-push client cannot succeed against the current router: it is the only in-tree
push client (`platform/sync/src/image_push.rs`, started by the desktop shell only; the tablet
shell only downloads), it presents the stored sync token as a bearer
(`platform/sync/src/image_push.rs:296-306,374`), that token is a terminal-preset scoped token
when the terminal is paired (`platform/sync/src/daemon.rs:594`,
`crates/kasirmu-api/src/routes/tokens.rs`) which the read gate refuses for non-GETs,
and it posts to `POST /api/v1/images:batch` (`platform/sync/src/image_push.rs:369`) while the
router registers the batch handler at `POST /api/v1/images`
(`crates/kasirmu-api/src/lib.rs:480-481`). No in-tree client of `PUT /api/v1/images` exists.

## 2. Decision — Phase 1: read integration and named API keys

**D1 — Sales and refunds lists.** `GET /api/v1/sales` and `GET /api/v1/refunds`, both-scope
(SQLite and Postgres twins), gated by `sales:view` and marked PII. Query: `since`/`until` as
`[since, until)` — sales on `updated_at`, refunds on `created_at` (append-only,
no status; a `status` parameter is refused) — status filter on sales, limit
clamped `1..=500`, and an opaque keyset cursor over `(timestamp, id)` — never OFFSET, never a bare sale id, because a row's
`updated_at` can move between pages. Lines for a page come from one batched query. Indexes land on both engines: `sales(tenant_id, updated_at, id)` and
`refunds(tenant_id, created_at, id)`. The contract is documented as
at-least-once with overlap re-read: `updated_at` is app-maintained with no trigger and some
writers do not bump it, so integrators restart each poll slightly before their watermark and
upsert by `id`. No free-tier history cap applies to the API list; reading one's own data is
not the monetised surface. Sale status is returned as the raw stored string at the API
boundary, so a stored value the domain enum does not model is surfaced, not silently
remapped.

**D2 — Stock snapshot.** `GET /api/v1/inventory/stock`, both-scope, gated by
`inventory:view`: per-location breakdown with the exact existing aggregate semantics
(multi-location sum, legacy single-row fallback, `null` for untracked), keyset-paged. The
aggregate already leaks via `products:read`; this gates the per-location detail.

**D3 — Daily summary is local-only.** `GET /api/v1/reports/daily`, gated by `reports:view`,
reusing the existing daily-revenue and payment-method-breakdown queries over a capped
store-local date range. It ships behind a new `SCOPE_LOCAL` mechanism — conditional route
registration on the single-tenant mount, the path present only in `local_spec()`, census and
OpenAPI tests updated to police all three scopes. It is never served as both-scope with a
503 Postgres arm; a cloud reporting surface, if ever wanted, is a separate decision with its
own tenant-scoped queries.

**D4 — Named, long-lived API keys.** Format `kasir_` plus 64 hex characters from 32 CSPRNG
bytes, presented as `Authorization: Bearer kasir_…` and branched on prefix before JWT
validation. Only the SHA-256 hash is stored, with a unique index for lookup — the
licence-server precedent; at 256-bit entropy a slow KDF buys nothing and per-request
Argon2/bcrypt would be a self-inflicted denial of service on a loopback server. The global
database is the authority and each key row carries a `store_id` binding checked fail-closed
against the currently served store, so switching the served store never silently re-points a
key at another branch. Keys synthesize claims through the same gates as tokens — permissions
always `Some(list)`, never legacy `None`, never a `terminal_id` — so one scope vocabulary
serves both credential types. Mint, list, and revoke are IPC-only doors behind the existing
settings permissions; there is no HTTP mint door, because a script holding the admin key must
not be able to create a persistent credential. The plaintext is shown exactly once; lists
return prefix and metadata only. Default expiry is 365 days, with explicit never-expire
allowed under warning copy. `last_used_at` updates are throttled and off the request path.
There is no positive auth cache initially, so revocation is effective on the next request.

**D5 — Key lifecycle is compromise-aware.** Rotating the install secret revokes all API keys
by default, with confirm copy naming the key count; survival is never an accident of the
hash-lookup design. Keys never travel in exports or restores: export arms exclude the table
and restore wipes it, because a restored hash is a credential transplant into another install.
Key creation and revocation are audited, and write-audit events carry the key id, not only
the display name.

## 3. Decision — Phase 2: write scopes

**D6 — One write census.** A `WRITE_KEY_MAP` mirrors `READ_KEY_MAP`: every mutating operation
is classified exactly once as grantable (with its required keys), terminal-channel,
admin-only/never-grantable, or read-class, and a source-parsing census test fails the build
on any unclassified mutating route. Unmapped non-GETs stay refused. A scoped credential
calling a grantable route needs **all** listed keys, and the scope **replaces** the
install-secret admin-key factor on those routes; terminal-identity tokens stay denied
master-data writes. The 403 body names the missing keys while keeping the
`insufficient_scope` error value stable. OpenAPI operations gain machine-readable
`x-required-permissions`, checked against the map so spec and gate cannot drift.

**D7 — Route classification.** Of 21 mutating operations, 9 are grantable, using existing
registry verbs where they exist and exactly three new keys — `reference:write`,
`sales:status_update`, `products:upload_images` — granted to no staff preset, so no
existing-install migration is owed for them.

| Route | Classification |
|---|---|
| `POST /api/v1/products` | grantable: `products:create`; `initial_stock > 0` additionally requires `inventory:adjust` |
| `PATCH /api/v1/products/{sku}/stock` | grantable: `inventory:adjust` |
| `POST /api/v1/tax-rates` | grantable: `reference:write` (new; in no preset) |
| `POST /api/v1/exchange-rates`, `DELETE /api/v1/exchange-rates/{id}` | grantable: `reference:write` (new; in no preset) |
| `POST /api/v1/sales` | grantable: `sales:process` **and** `sales:override_price` (price is client-supplied) |
| `PATCH /api/v1/sales/{id}/status` | grantable: `sales:status_update` (new) |
| `PUT /api/v1/images`, `POST /api/v1/images` (batch) | grantable: `products:upload_images` (new) |
| `POST /api/v1/topology/plan` | read-class despite POST: `topology:read` |
| `POST /api/v1/memos/{id}/ack` | terminal channel; handler terminal-identity check stands |
| `POST /api/v1/tokens`, `POST /api/v1/terminals`, `POST /api/v1/terminals/{id}/revoke`, `POST /api/v1/tokens/revoke`, `POST /api/v1/tokens/revoke-all`, `PUT /api/v1/tenants/{tenant_id}/plan`, `PUT /api/v1/settings`, `POST /api/v1/users`, `POST /api/v1/topology/publish`, `POST /api/v1/memos/sync` | never grantable to an integration credential, regardless of claim contents |

Users-create is never grantable because its body carries a caller-chosen role, including
owner; settings and tenant-plan writes are operator and billing authority; topology publish
signs immutable revisions; memo sync is desktop-to-cloud replication with delete-by-omission
semantics. Existing registry keys for some of these (`staff:create`, `settings:edit`,
`topology:write`, `terminals:register`) exist for in-app roles and are explicitly **not**
reused as API scopes.

**D8 — Mint is an allowlist, presets name the integrations.** Mint accepts only
read-map keys except `topology:write`, grantable or read-class write-map keys,
and the pending-read exceptions `reports:view` / `analytics:view` /
`audit:view` until their routes land (17 distinct keys once D2 landed);
wildcards stay rejected and pinned, and refusal names the rejected keys. Presets:
`accounting` (sales/refunds/stock/daily reads, PII-bearing and labelled so),
`inventory-sync`, `catalog-sync`, and `ecommerce-sync` — the last deliberately without
`sales:view`, so an order-push key cannot bulk-read customer data unless the operator adds
it explicitly. `terminal`, `dashboard`, and `audit` keep their names and gain the routes
Phase 1 gives them. The image-push finding in §1 is resolved inside this phase, not left as
folklore: `products:upload_images` joins the `terminal` preset so a paired terminal can push,
and the batch path is reconciled — register the `:batch` alias the client already posts to,
classified identically in the census, or move the client to the registered path; either way a
contract test pins client path and router together.

**D9 — Legacy sunset, in stages.** This decides ADR-75 §5. Stage A: scoped-by-default
minting at both doors (token mint defaults to a read preset; key creation requires an
explicit preset choice), legacy full access only on explicit warned request, loopback
behaviour otherwise unchanged. Stage B, one release later: minting without scopes requires
explicit full-access opt-in at the type level, and the HTTP door refuses a scopeless mint
naming the remedy. Stage C: a `permissions: None` token is read-only on loopback too, closing
ADR-75's option B endgame. The `OZ_TERMINAL_READ_TIER=full` escape hatch is removed on the
same train. The sunset is cheap because live tokens last at most 24 hours; the breaking
surface is re-minting scripts, and each stage says so in its release note.

## 4. Alternatives rejected

- **LAN exposure before scopes.** Opening the network while write auth is binary — or worse,
  while stock adjustment requires the install secret — widens exactly the door Wave 5
  closed. LAN mode and webhooks are Phase 3, after scopes, under ADR-85/86 constraints.
- **Postgres port of the daily summary now.** Dialect, tenant predicates, COGS, refund and
  split-tender equivalence are the expensive part, for a surface whose value is local.
  `SCOPE_LOCAL` is reusable; the port can be funded later on its own merits.
- **Slow-KDF key hashing.** See D4: no security gain at 256-bit entropy, real CPU cost per
  request, and a bogus-key amplification path the licence server already documented.
- **HTTP key minting and per-store key storage.** The first is a persistence-escalation path
  for anyone holding the admin key; the second makes keys vanish and reappear on store
  switch, repeating the existing revocation-record wart instead of fixing the pattern.
- **GraphQL, a public internet API, generated SDKs, browser CORS dashboards, exposing IPC
  commands 1:1.** OpenAPI plus worked curl/Python examples is the contract until a real
  integrator asks for more. CORS stays fail-closed.

## 5. Consequences

- An integration credential can finally be least-privilege in both directions: an accounting
  key that reads sales, refunds, stock, and daily totals but writes nothing; an e-commerce
  key that adjusts stock and books sales at prices it chooses — consent copy says exactly
  that — but cannot read customer PII or change settings.
- The install secret stops being a script credential. It remains the operator admin key for
  the admin router and mint doors only.
- Two credential types share one gate and one census; a route added without classification
  fails the build instead of shipping fail-open, which is how two GET routes once shipped
  unmapped.
- The key table lands by the shared migration registry in every database file (global, each
  store, cloud SQLite) and is authoritative only in the global one; the Postgres twin
  regenerates with the table present but empty — DDL presence, not a cloud auth
  surface — while cloud key auth is absent, and `kasir_…` bearers are simply invalid
  on the cloud mount.
- Scripts that re-mint legacy tokens break at Stage B/C by design, with the remedy named in
  the refusal. Paired-terminal image push, broken today, starts working under D8 — a
  behaviour change to call out in the release note, not smuggle in.

## 6. Slice sequence

Interleaved, because keys store permissions through the mint allowlist and the UI is built
once. Each slice is test-first and ends verified and committed; estimates from the
2026-12-29 investigations.

1. This ADR and the image-push verification (§1). 2–3 h.
2. Scope gate, `WRITE_KEY_MAP`, census, three new registry keys, mint allowlist. 9–13 h.
3. Read endpoints: sales + refunds lists with Postgres twins, stock snapshot, daily summary
   behind `SCOPE_LOCAL`, spec and tier entries. 15–23 h.
4. API-key backend: schema, verifier, claims synthesis, IPC doors. 8–11 h.
5. Handler gate replacement on grantable routes, presets, image-push reconciliation. 3–4 h.
6. UI once: key list/create/revoke, scope picker, full-access warning, stale token-lifetime
   copy fixed in the same pass. 5–8 h.
7. OpenAPI `x-required-permissions`, docs and worked examples, compat pins for cloud mount,
   terminal memo channel, and Stage A legacy behaviour. 6–8 h.

Total roughly 53–73 h across the two phases. Tier gating of write scopes, LAN mode, and
webhooks are deliberately not decided here.

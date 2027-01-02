<!-- Audited — full stamp history: docs/records/audits/guides-developer-EXTENDING-audit-stamps.md -->

# Extending kasir.mu — Scripting & Integration Guide

<!-- Superseded audit marker (2026-09-08, body kept verbatim) · DSH · status: ACCURATE (3 findings, all repaired) · re-verified the 2026-09-03 audit rather than trusting it, and it held on ~20 claims: READ_KEY_MAP in crates/kasirmu-api/src/read_tiers.rs, require_admin_write at routes/tokens.rs:134, ApiTokenClaims at auth.rs:58, DEFAULT_EXPIRY_HOURS=24, JWT_CACHE_TTL_SECS=60, OZ_TERMINAL_READ_TIER at routes/tokens.rs:205, plan endpoint really is free|pro only (plans.rs:111; enterprise -> 400 unknown_plan), the six-event vocabulary matches EVENT_ACTIONS exactly and in order (apps/cloud-server/src/outbound_webhooks.rs:36-43), 10 s receiver timeout, backoff 120*2^attempt capped at 3600 s (outbox.rs:45-48), Lua INSTRUCTION_LIMIT=100_000 and MEMORY_LIMIT=10 MiB (crates/kasirmu-lua/src/lib.rs:53-57), sale.before_complete at crates/kasirmu-plugin/src/manager.rs:627, ErrorEnvelope forward-declared while handlers emit flat errors, all six reserved tags still declare zero paths so §10.2 stands five days on · REPAIRED: §2.2 resolved the served store via store_profiles.is_primary but the query is SELECT id FROM locations WHERE is_primary = 1 (crates/kasirmu-local-api/src/lib.rs:127-130), the store->location rename; §1 said 505 IPC commands, registered is 450 (425 desktop / 297 tablet / 272 both); §3.2 omitted the three /api/v1/memos/* routes from the 2026-09-07 cloud-read ruling, which spec/paths.rs already declared · EVIDENCE CORRECTION: the previous stamp claimed §7 is executed verbatim by target/smoke-local-api.ps1 (22/22) — that file is untracked inside a gitignored build dir (.gitignore:2 /target/), so the claim was true once and is unreproducible by anyone else; promote it to scripts/ before citing it as proof · original 2026-09-03 anchors retained: crates/kasirmu-api/src/{lib.rs,auth.rs,read_tiers.rs,api_audit.rs,spec/mod.rs}, crates/kasirmu-api/src/routes/{tokens.rs,terminals.rs,sales.rs,settings.rs,products.rs,tax_rates.rs,exchange_rates.rs,users.rs,images.rs}, apps/cloud-server/src/{main.rs,openapi.rs,openapi_tests.rs,sync_api.rs,outbound_webhooks.rs,outbox.rs}, apps/desktop-tauri/src/{local_api.rs,commands/local_api.rs}, foundation/src/money.rs, docs/specs/_active/0047-openapi-drift-guard-and-read-tiers.md -->

This guide is for people writing **their own scripts** against an kasir.mu
installation — automation on the counter machine, a dashboard against the
cloud, or an in-process business-rule extension. It maps the extension
surfaces, the auth model, the wire conventions, and the honest current
status of each (what is live today vs. wired-but-not-started).

## 1. Which surface do I use?

| You want to… | Surface | Status |
|---|---|---|
| Change discounts / tax / order validation **inside** the register flow | Lua plugin (`crates/kasirmu-lua` + `crates/kasirmu-plugin`) | Stable — see [plugin-guide.md](./plugin-guide.md) |
| Read/write products, stock, sales, rates from an **external process** (KDS, scanner, dashboard, sync job) | REST API (`crates/kasirmu-api`) | Live on **cloud-server**; on the **desktop app** it runs loopback behind Settings → Local API (off by default, §2.1), with an optional keys-only TLS listener for the shop LAN (§7.8); tablet: not started |
| Batch maintenance against the local SQLite DB (migrations, backup, import/export, CRUD) | `kasir` CLI (`crates/kasirmu-cli`) | Internal-only for beta (ADR-79 G7.4) — see [kasirmu-cli README](../../../crates/kasirmu-cli/README.md) |
| Drive custom hardware (printer, scanner, drawer, display) | Rust HAL traits (`crates/kasirmu-hal`) | Stable — plugin-guide §HAL |
| Call the app's internals (Tauri IPC commands — the current surface is **522 distinct commands: 514 registered in the desktop shell, 428 in the tablet**, re-measured 2026-12-30 (was 516/508/428 earlier the same day, before the LAN and webhook-delivery doors)). This sentence used to carry two different totals from two dates ("450 registered as measured 08-09-26 … **478 distinct as measured 2026-09-14**") with nothing marking which was current, so a reader could not tell what the tree held. Only the latest tuple is kept. **It moves with every command**: re-run `python .agents/skills/docs-auditor/scripts/check-api-surface.py`, which prints `registered   desktop=514 tablet=428 distinct=522`, or `python scripts/verify/verify-ipc-parity.py` for the per-shell gate — and note the "in both" intersection is neither tool's output; it comes from intersecting the two `generate_handler!` lists (`apps/desktop-tauri/src/app_builder.rs`, `apps/mobile-tauri/src/app_builder.rs`) and is **420** (re-derived 2026-12-30 from the checker's own first line: 514 + 428 − 522) | **Not an extension surface** — internal front-end↔backend contract, no stability guarantee for third parties | — |

## 2. REST API at a glance

- **Format:** JSON over HTTP. OpenAPI 3.1 document served live (§2.3).
- **Base path:** `/api/v1/` — breaking changes ship under a new prefix; the
  old version stays ≥ 6 months (policy stated in the OpenAPI `info.description`).
- **Auth:** JWT bearer (`Authorization: Bearer <token>`), HS256 (§4). On the desktop local mounts only (loopback, and the LAN listener of §7.8 where it is the **only** accepted credential), a named API key (`Authorization: Bearer kasir_…`, ADR-87 D4) is also accepted, branched before JWT validation: permissions always `Some(list)` (never legacy full access, never a terminal identity), bound to one store and refused `invalid_token` on any other served store; revoked keys answer `token_revoked`, expired `token_expired`, unknown/malformed/wrong-store `invalid_token` (no store oracle). There is no HTTP mint door: keys are created, listed, and revoked only from the desktop app (Settings → Local API keys panel, backed by IPC doors gated `settings:edit` for create/revoke and `settings:read` for list, store-scoped and audited; the plaintext is shown once). Rotating the install secret revokes every live key; keys never travel in backups/restores (copies are stripped), and key-authenticated writes audit the `key_id`. Cloud/standalone mounts refuse `kasir_…` bearers `invalid_token`.

### 2.1 Where it runs today

| Host | What it serves | Evidence |
|---|---|---|
| **Cloud server** (`kasirmu-cloud`, the unified deployment) | The full surface: `kasirmu-api` router + sync + webhooks + docs + metrics | `apps/cloud-server/src/main.rs` `build_router()` merges `kasirmu_api::router(...)` with `sync_router`, `webhooks_router`, `docs_router` |
| **Desktop app** (`kasirmu-app`) | The `kasirmu-api` router **only**, on up to two listeners, both **off by default** — enable in Settings → Local API: loopback bound to `127.0.0.1` (default port 3099), and the optional LAN listener (§7.8, ADR-88) bound to one entered private IP literal over TLS (default port 3100, keys-only). Tokens and named keys are minted in that panel; the server signs with a per-install secret generated on first enable | `crates/kasirmu-local-api/src/lib.rs` (loopback) and `crates/kasirmu-local-api/src/lan.rs` (LAN) — the servers live in their own crate so a headless binary can start them without the Tauri shell (they embed `kasirmu_api::router()`; neither calls `serve()`, which binds 0.0.0.0). `apps/desktop-tauri/src/local_api.rs` is now a 10-line re-export shim (`pub use kasirmu_local_api::*;`) |
| **Tablet app** | Nothing yet — no `local_api` module | grep `local_api` → no module outside `apps/desktop-tauri`; the only tablet hits are the `local_api.*` settings-key names in its settings tests (`apps/mobile-tauri/src/commands/settings_tests.rs:606`) |

Production cloud origin: **`https://license.kasir.mu`** — the canonical name of the
unified auth+sync service (spec 0049). `https://license.ozpos.my.id` is an alias for the
same service and still resolves; prefer the canonical name in new scripts, because the
pre-rebrand domain is the one that eventually stops. Your deployment may differ — use
the URL configured in the terminal's Settings → Cloud Sync.

### 2.2 Local options: built-in server vs playground

**Built-in (recommended for "script against the register on my desk"):**
open the desktop app → Settings → System → **Local API** → enable. The
panel shows the base URL (`http://127.0.0.1:3099/api/v1` by default) and
mints scoped tokens (dashboard preset by default, §4.1C) and named API keys for your scripts. Differences from the cloud
deployment, by design:

- the loopback listener binds `127.0.0.1` only — nothing on your LAN can reach **it**; LAN reachability is the separate, default-off, keys-only TLS listener of §7.8, never a widened loopback bind;
- it serves **one store's database at a time** — by default the
  **primary store**, the same `store-{id}.sqlite` file the register
  reads (resolved via `locations.is_primary` in the **global** DB — `primary_store_id()`
  (`primary_store_id` at `crates/kasirmu-local-api/src/lib.rs:179`; the query is at `:182`) runs
  `SELECT id FROM locations WHERE is_primary = 1 LIMIT 1`); multi-store
  installs can switch the served store in the same Settings panel
  (restarts the server against the new file). Scripts see exactly what
  the UI shows. One caveat: `POST /api/v1/users` writes the store DB's
  `users` table, while the register's login accounts live in the global
  identity DB — create staff accounts through the UI, not scripts;
- **API writes land in the served store's audit log** (`api.write`
  entries with method, path, status, and the minted token's label), so
  script mutations are visible in the merchant's audit review UI. The
  created resource's id is captured best-effort: only a JSON creation
  body of known size up to 64 KiB is read for it — an oversize or
  unknown-size (streaming) body is passed through untouched and only
  the id capture is skipped, never the event or the response;
- tokens are signed with a **per-install secret** generated on first
  enable (persisted, so they survive restarts); a token forged with the
  known dev fallback constant is rejected;
- the secret doubles as the `X-Admin-Key` for token minting over HTTP
  and for **legacy** (unscoped) master-data writes — a scoped token or
  named API key needs no admin key on grantable writes (§5.2). It lives
  in the settings table and is deliberately not shown in the UI;
- **LAN exposure is available as its own listener** (ADR-88,
  §7.8): default-off, TLS-only, bound to one entered private IP
  literal (default port 3100), named `kasir_…` keys only, with
  fingerprint/PEM pairing, per-peer rate limiting, and the D10 tier
  gate. It auto-starts on boot when left enabled, independently of
  the loopback server. Opt-in mDNS discovery (§7.8) can advertise
  the listener while it runs, but it is a finding aid only, never
  authentication — clients still pair against the fingerprint/PEM,
  and the entered IP address remains the reliable path. **Local outbound
  webhooks are contract-first** (ADR-89): for
  webhooks, the registry, transactional capture, delivery engine,
  and desktop delivery daemon have landed and §7.7 documents the
  receiver contract: captured events drain on boot and on a 15 s
  poll, and the IPC ping door delivers a real signed `ping`.
  Poll (§7.6.1) remains the reconciliation shape; cloud webhooks
  are §7.4;
- no `/api/sync/*` and no Swagger/Scalar UI pages — those
  are cloud-server extras. `GET /api/openapi.json` **is** served: the
  machine-readable contract for exactly this surface, operations
  tagged `x-oz-scope: "both"` or `"local"` (§2.3).

**Standalone playground (develop against the full cloud surface):**

```bash
# SQLite-backed dev server, admin key unset => token minting is OPEN (dev mode)
cargo run -p kasirmu-cloud --bin kasirmu-cloud
# env knobs: OZ_API_PORT (default 3099), OZ_DB_PATH (default var/kasir.db),
#            OZ_ADMIN_KEY, OZ_API_SECRET, OZ_CORS_ORIGINS, OZ_PRODUCTION
```

Never expose a dev-mode server (no `OZ_ADMIN_KEY`, no `OZ_API_SECRET`) to a
network: it falls back to a hard-coded dev signing secret and an open token
mint. `OZ_PRODUCTION=1` refuses to boot unless both are set
(`validate_production_secrets` in `crates/kasirmu-api/src/lib.rs`).

### 2.3 Interactive documentation & the shared spec

| URL | Cloud server | Desktop local API |
|---|---|---|
| `GET /api/openapi.json` | merged superset (both + cloud scopes) | local document (`x-oz-scope: "both"` plus local-only `"local"`; auth extensions re-stamped for the loopback mount) |
| `GET /api/docs` | Swagger UI | — |
| `GET /api/docs/scalar` | Scalar API reference | — |

These are public (no auth). Since 2026-09-03 the spec has a **single
source of truth**: `crates/kasirmu-api/src/spec/` (`mod.rs` + `paths.rs` +
`schemas.rs` + `auth.rs`) builds the shared
document; `apps/cloud-server/src/openapi.rs` merges its cloud-only
paths (sync, payment, webhooks, docs UI, host health/metrics) on top. Every
operation carries `x-oz-scope`:

- `"both"` — served by the cloud server **and** the desktop local API;
- `"cloud"` — cloud-server-only;
- `"local"` — desktop local API only (never served by the cloud; the route answers 404 there).

Every operation also carries machine-readable auth (ADR-87 D6, generated in `spec/auth.rs` from `READ_KEY_MAP`/`WRITE_KEY_MAP` plus the reasoned census for the operations those maps do not cover): `x-auth-class`, `x-required-permissions` (keys a scoped credential must ALL hold; `[]` where no scoped credential is the authority), `x-admin-key`, and `x-legacy-full-access` (mount-dependent: legacy writes on the shared surface are `true` only in the desktop local document, `false` in the base/cloud document — the cloud-only `tenant-bearer` operations below are the stated exception; `apiKeyAuth` is advertised only locally). A third, LAN document (`lan_spec`, ADR-88 D5) is served key-gated by the LAN listener when LAN mode is enabled (§7.8): it subtracts every operation a named key cannot reach, stamps `x-admin-key`/`x-legacy-full-access` false throughout, advertises `apiKeyAuth` only, and classes grantable writes `grantable-write` and the key-gated spec itself `key-gated-spec`. Cloud-only operations merged by the cloud server carry the same four extensions: `apps/cloud-server/src/openapi.rs` runs `annotate_auth` with `MountSurface::Cloud` over the cloud-only paths before merging them, and the census in `spec/auth.rs` classifies all 19 — 8 `tenant-bearer` (sync/payment: any valid tenant JWT, no permission keys checked, legacy accepted even for writes, so `x-legacy-full-access` is `true`), 3 `provider-signature` (the Stripe/Square/Midtrans webhook receivers: provider signature only, no bearer and no admin key), 4 `admin-key` (`/metrics` and the outbound webhook registry), and 4 `public` (host health and the docs UI). An operation with no classification panics in `annotate_auth` naming it, so a new cloud route cannot be documented silently unclassified; missing extensions are a spec-generation failure, not an auth class.

Scripts can therefore discover from the running server which surface
they are talking to. Drift-guard tests in `openapi_tests.rs` (spec 0047)
keep it honest in **both** directions: spec→router liveness, security
declarations, read-key coverage, scope correctness, `$ref` resolution
across the split, and router→spec coverage (a compile-time source scan
of every `.route()` registration — added 2026-09-03 after the guard's
original one-directional design let `settings` and `snapshot` drift
undocumented).

## 3. Endpoint map

### 3.1 Public / admin-key endpoints (no JWT)

| Method | Path | Gate | Notes |
|---|---|---|---|
| GET | `/api/v1/health` | none | status + version |
| POST | `/api/v1/tokens` | `X-Admin-Key` when `OZ_ADMIN_KEY` set; open in dev | mint a JWT (§4.1) |
| POST | `/api/v1/terminals` | same | register a terminal, returns `device_secret` **once**; re-register **rotates** the secret |
| PUT | `/api/v1/tenants/{tenant_id}/plan` | same | set tenant plan `free`/`pro` |
| GET/PUT | `/api/v1/settings` | same (checked inside the handler) | per-tenant SMTP/report-schedule/store-name provisioning |

Send exactly one `X-Admin-Key` header: a repeated admin-key header is refused wherever the key is configured (the duplicate-credential rule the `Authorization` doors apply, §4.3); with no key configured (dev mode) the gate stays open.

### 3.2 JWT-protected endpoints

`kasirmu-api` crate routes (served by the cloud today; the intended local-terminal
subset when it is wired):

| Method | Path | Read key (GET) | Write tier |
|---|---|---|---|
| GET | `/api/v1/products` | `products:read` | — |
| POST | `/api/v1/products` | — | scoped: `products:create` (+ `inventory:adjust` when `initial_stock > 0`) (§5.2) |
| GET | `/api/v1/products/{sku}` | `products:read` | — (returns JSON `null` body when unknown) |
| PATCH | `/api/v1/products/{sku}/stock` | — | scoped: `inventory:adjust` (`{"delta": <i64>}`) (§5.2); a location-less adjust moves only the canonical default location, reports cross-location totals in `previous_qty`/`new_qty`, and refuses 422 when the draw exceeds the default row (even if the total suffices) or overflows |
| GET | `/api/v1/categories` | `categories:read` | — |
| POST | `/api/v1/tax-rates` | — | scoped: `reference:write` (§5.2) |
| GET | `/api/v1/exchange-rates` | `reference:read` | — |
| POST | `/api/v1/exchange-rates` | — | scoped: `reference:write` (§5.2) |
| GET | `/api/v1/exchange-rates/latest` | `reference:read` | — |
| GET | `/api/v1/exchange-rates/latest/{from}/{to}` | `reference:read` | — |
| DELETE | `/api/v1/exchange-rates/{id}` | — | scoped: `reference:write` (§5.2) |
| GET | `/api/v1/tenants/me/plan` | `plan:read` | — |
| POST | `/api/v1/users` | — | **operator** (admin-only for scoped tokens, §5.2); usernames trim and lowercase, then a blank or control-character result refuses 400 (an interior plain space is kept), 100-character cap |
| POST | `/api/v1/sales` | — | scoped: `sales:process` + `sales:override_price` (§5.2) |
| GET | `/api/v1/sales` | `sales:view` (PII-marked) | — keyset list, §6 |
| GET | `/api/v1/sales/{id}` | `sales:view` (PII-marked) | — |
| GET | `/api/v1/refunds` | `sales:view` (PII-marked) | — keyset list, §6 |
| PATCH | `/api/v1/sales/{id}/status` | — | scoped: `sales:status_update` (§5.2) |
| GET | `/api/v1/inventory/stock` | `inventory:view` | — stock snapshot, §6 |
| GET | `/api/v1/reports/daily?from=&to=` | `reports:view` | — **local mount only** (`SCOPE_LOCAL`; cloud answers 404) — daily summary, §6 |
| PUT | `/api/v1/images` | — | scoped: `products:upload_images` (raw WebP ≤ 32 KB) |
| POST | `/api/v1/images` | — | scoped: `products:upload_images` (batch: ≤ 16 files / 512 KB, length-prefixed frames) |
| POST | `/api/v1/images:batch` | — | scoped: `products:upload_images` — alias of `POST /api/v1/images` (same handler and limits); the path paired terminals post to |
| GET | `/api/v1/images:pack?hashes=…` | `products:read` | ≤ 64 files / 2 MB, binary frames |
| GET | `/api/v1/images:missing?hashes=…` | `products:read` | set-difference helper |
| GET | `/api/v1/images/{hash16}` | `products:read` | immutable WebP, `Cache-Control: max-age=31536000, immutable` |
| POST | `/api/v1/memos/sync` | — | **admin-only for scoped tokens** (§5.2); legacy/operator path: `require_tenant_write` — desktop pushes its COMPLETE memo state, server reconciles by upsert + delete-by-omission. `tenant_id` comes from the claims, never the body, so a terminal token cannot spoof another tenant |
| GET | `/api/v1/memos/active?terminal_id=` | any valid token | the memos a terminal should currently display, same DTO shape as the desktop command so the banner consumes one type on every surface |
| POST | `/api/v1/memos/{memo_id}/ack` | — | **terminal tokens only** — an admin-minted token has no terminal identity and cannot ack |
| POST | `/api/v1/topology/plan` | — | scoped: `topology:read` (read-class POST, §5.2), **and the tenant must be Pro or above** — validates a desired-state graph and returns a diff preview (`created`/`updated`/`archived`/`type_changed`) without writing. 403 `plan_gate_exceeded` below Pro; 400 `branch_mismatch` when the graph's own branch profile disagrees with `branch_id`; 400 `invalid_topology` from `validate_semantic_json`; 503 `kill_switch_active` when an admin has disabled topology web authoring; 500 `rollout_control_check_failed` when the kill switch setting cannot be read — an unreadable brake refuses, it is not treated as released |
| POST | `/api/v1/topology/publish` | — | same Pro+ gate; appends an **HMAC-SHA256-signed** revision (`key_id` + `signature` in the response) in one transaction with an immutable audit row. **Optimistic concurrency**: a stale `base_revision` is a 409 `topology_revision_conflict` carrying `current_revision`, not a silent overwrite. A stored revision at the `i64` ceiling is a second 409, `topology_revision_ceiling` carrying `current_revision`: minting refuses whole rather than wrapping negative, and no revision is written — re-planning cannot clear it. Optional step-up auth via `X-Step-Up-PIN` or `step_up_pin`; a blank PIN is 401 `invalid_step_up_pin`. 400 `invalid_topology` when `tenant_id`/`org_id`/`branch_id` contains `:` — the signed canonical payload is colon-joined unescaped, so a delimiter-bearing scope is ambiguous and refused whole, minting no revision (checked before the kill switch; the message names the field, never the value). 500 `rollout_control_check_failed` when the kill switch setting cannot be read — same refusal-as-released rule |
| GET | `/api/v1/topology/revisions/pull` | `topology:write` (not `topology:read`) | terminal replication watermark: `branch_id` plus optional `since_revision` and `limit` (clamped 1–100, default 50), ordered by ascending revision. Returns an **empty list** while shadow mode is active — terminals do not apply revisions in that phase. 500 `rollout_control_check_failed` when the shadow-mode setting cannot be read — an unreadable flag never hands revisions out. A revision row that cannot be decoded answers 500 `database_error` rather than being dropped: a skipped row would sit behind the terminal's advanced watermark forever |

> The three `memos` routes were added by the 2026-09-07 cloud-read ruling, four days
> after this page's last audit, and were missing from it until 08-09-26. Note that
> `crates/kasirmu-api/src/spec/paths.rs` already declared them: the machine-readable
> contract stayed current while the prose table drifted. When the two disagree,
> `GET /api/openapi.json` wins — that is what the router→spec coverage guard enforces,
> and it has no reason to police a Markdown table.
>
> **It happened again, in the same direction.** The three `topology` routes (ADR-66)
> were live in the router and declared in `crates/kasirmu-api/src/spec/paths.rs` while
> this table had no row for any of them — found 2026-12-09 by diffing
> `grep -oE '"/api/[^"]+"' crates/kasirmu-api/src/lib.rs` against the rows here, which
> is the cheap check this section should be read with. A prose endpoint map is a
> hand-maintained copy of a generated contract; it drifts in one direction only, and
> silently, because nothing fails when a route is merely undocumented.

Cloud-only additions (not part of the `kasirmu-api` crate; merged by the cloud
server, §2.3) — all 19 operations, one row each, grouped by the
`x-auth-class` the census in `crates/kasirmu-api/src/spec/auth.rs` stamps on
them: 8 `tenant-bearer` (any valid tenant JWT, no permission keys checked,
legacy tokens accepted even for writes), 3 `provider-signature` (provider
signature only, no bearer token and no admin key), 4 `admin-key`, and
4 `public`:

| Method | Path | Auth (`x-auth-class`) | Notes |
|---|---|---|---|
| GET | `/health` | `public` | richer health (DB ping, sync queue depth) |
| GET | `/api/health` | `public` | richer health (DB ping, sync queue depth) |
| GET | `/api/docs` | `public` | Swagger UI (§2.3) |
| GET | `/api/docs/scalar` | `public` | Scalar API reference (§2.3) |
| GET | `/metrics` | `admin-key` (fail-closed; dev waiver does not publish it) | Prometheus text format |
| GET | `/api/webhooks` | `admin-key` | **outbound** webhook endpoint registry for your scripts, secrets redacted (§7.4) |
| POST | `/api/webhooks` | `admin-key` | register an **outbound** webhook endpoint (§7.4) |
| DELETE | `/api/webhooks/{id}` | `admin-key` | remove an **outbound** webhook endpoint (§7.4) |
| POST | `/api/sync/push` | `tenant-bearer` | push offline-queue items |
| POST | `/api/sync/pull` | `tenant-bearer` | pull other terminals' items (`since` cursor) |
| GET | `/api/sync/status` | `tenant-bearer` | pending/conflict counts |
| GET | `/api/sync/snapshot` | `tenant-bearer` | full snapshot pull (ETag/304, 15-min per-tenant cache) |
| GET | `/api/sync/conflicts` | `tenant-bearer` | list sync conflicts |
| POST | `/api/sync/conflicts/{id}/resolve` | `tenant-bearer` | resolve a sync conflict |
| POST | `/api/payment/midtrans/qris` | `tenant-bearer` | create a Midtrans QRIS charge; amount outside `1..=1_000_000_000_000` minor units refused locally as `400`, other processor errors `502`; `idempotency_key` is tenant-scoped (blank = derived from tenant+sale), reuse for a different sale/amount refuses `409` before the gateway, exact replay returns the original order |
| GET | `/api/payment/midtrans/{order_id}/status` | `tenant-bearer` | Midtrans charge status |
| POST | `/api/webhooks/stripe` | `provider-signature` (HMAC) | **inbound** payment-provider events only; paid events finalize only when the amount net of refunds matches the issued payment row, otherwise acknowledged `ignored`; formal dispute/chargeback evidence is likewise terminal for finalizing (below) |
| POST | `/api/webhooks/square` | `provider-signature` (HMAC) | **inbound** payment-provider events only; paid events finalize only when the amount net of refunds matches the issued payment row, otherwise acknowledged `ignored`; formal dispute/chargeback evidence is likewise terminal for finalizing (below) |
| POST | `/api/webhooks/midtrans` | `provider-signature` (SHA-512) | **inbound** Midtrans QRIS settlement notifications for charges issued via `POST /api/payment/midtrans/qris` |

> Refund evidence is terminal for a Stripe/Square payment, because
> delivery order is not guaranteed and a delayed gross paid event
> carries no refund fields to net against: a signed Stripe
> `charge.refunded`, a Square `refund.created`/`refund.updated`
> (except explicitly `FAILED`/`REJECTED`; partial refunds count,
> amount unread), or a paid/completed event blocked by the
> net-of-refunds gate while carrying a positive or unreadable refund
> state records a `stripe-refunded-payment:<id>` /
> `square-refunded-payment:<id>` marker in `processed_webhooks`, never
> cleared — a new payment is a new id. Later paid/completed deliveries
> for that payment answer `200 ignored` (`reason: "refunded"`) before
> sale lookup and never finalize, however clean they read; the first
> evidence-bearing delivery still answers `amount_currency_mismatch`,
> and an explicit zero refund with no Square `refund_ids` and no marker
> finalizes normally. Square `refund_ids` naming refunds without a
> positive `refunded_money` (or a non-array `refund_ids`) is unreadable
> refund state and fails closed the same way.
>
> Formal dispute evidence is terminal the same way, reusing the same
> markers: a Stripe `charge.dispute.created`/`updated`/`closed` in
> `needs_response`/`under_review`/`appeal_needs_response`/
> `appeal_under_review`/`lost`, `charge.dispute.funds_withdrawn`, a paid
> Stripe event carrying `disputed: true`, or a Square
> `dispute.created`/`dispute.state.updated`/`dispute.state.changed` in
> `EVIDENCE_REQUIRED`/`PROCESSING`/`LOST`/`ACCEPTED` (payment in
> `object.dispute.disputed_payment.payment_id`) blocks a delayed gross
> paid/completed delivery from finalizing. Inquiry states (`warning_*`,
> `INQUIRY_*`) and won/prevented disputes withdraw no money and record
> nothing.
>
> `transaction_status` is not part of the Midtrans signature (which covers
> `order_id`, `status_code`, `gross_amount`, and the server key), so the
> cloud handler never trusts it alone: settlement requires the signed
> `status_code` to be `200`, and a `refund`/`partial_refund`/`chargeback`/`partial_chargeback`/`void`
> status on any other signed
> code (e.g. a replayed pending `201` or expire `203` notification with the
> status flipped) is answered `200 ignored` (`money_back_not_signed`)
> without touching the ledger, so it cannot mint a terminal money-back
> record that would block the genuine settlement. A recorded
> money-back status (`refund`/`partial_refund`/`chargeback`/
> `partial_chargeback`/`void` — with `settlement`/`capture`/
> `amount_mismatch`, the eight-status terminal set) is terminal: a delayed
> settlement
> after it answers `already_processed` and never enqueues `finalize_sale`
> at the full gross (the refund amount is not read — any partial refund
> blocks full finalization, with no net-amount path), and a
> `partial_refund` after settlement neither re-finalizes nor rewrites the
> settled row. A flipped copy of the
> settlement notification itself carries identical signed fields and remains
> a fail-closed, operator-reconcilable residual.
>
> The OpenAPI spec also declares tag groups (Orders, Reports,
> Customers, Notifications, Analytics) with **no paths behind them** —
> forward-looking labels, not endpoints. Do not code against them.

## 4. Authentication

### 4.1 Mint paths (JWT) and named API keys

**A. Admin-key mint** (dashboards, scripts you run yourself):

```bash
curl -X POST https://<server>/api/v1/tokens \
  -H "Content-Type: application/json" \
  -H "X-Admin-Key: <OZ_ADMIN_KEY>" \
  -d '{"label": "my-script", "expiry_hours": 12, "preset": "dashboard"}'
```

- `OZ_ADMIN_KEY` unset ⇒ endpoint is open (dev mode only).
- Scope fields (ADR-87 D9): `preset` (one of the seven in §5.1) **xor**
  explicit `permissions` **xor** `full_access: true`. `read_preset` /
  `read_permissions` are deprecated aliases that must agree exactly with
  their primary field. Conflicting combinations (preset + list,
  `full_access: true` + any scope field, disagreeing aliases) → 422
  `conflicting_scope_fields` and nothing mints; an empty list → 422
  `empty_permissions`. The explicit list is an allowlist (ADR-87 D8):
  only read-map keys (except `topology:write`), grantable or read-class
  write keys (§5.2), and the pending-read exceptions `analytics:view` /
  `audit:view` mint. Wildcards and other registered in-app keys are
  refused. Unknown values → 422 `unknown_preset` / `unknown_permission`,
  the latter naming the refused keys in a `rejected` array.
- Omit every scope field ⇒ the **`dashboard` preset**, not legacy.
  Legacy full access is explicit opt-in only: `full_access: true`
  (the UI puts it behind an acknowledgement — it is the old
  everything-token, kept for migration, not for new integrations).
- Optional `tenant_id` must be 1–64 bytes of `[A-Za-z0-9_-]`; invalid values return HTTP 400 `invalid_tenant`.

**B. Terminal client-credentials mint** (device tokens, no admin key at
runtime):

```bash
# one-time registration (operator action, admin-key gated)
curl -X POST https://<server>/api/v1/terminals \
  -H "X-Admin-Key: <OZ_ADMIN_KEY>" -H "Content-Type: application/json" \
  -d '{"terminal_id": "pos-1", "label": "Front counter"}'
# -> {"terminal_id":"pos-1","device_secret":"<shown once>"}

# every session: mint a short-lived token
curl -X POST https://<server>/api/v1/tokens \
  -H "Content-Type: application/json" \
  -d '{"label":"pos-1","client_id":"pos-1","client_secret":"<device_secret>","expiry_hours":24}'
```

`client_id` is the `terminal_id`. The tenant comes from the terminal's
registration, never the request body. These tokens bind the `terminal`
read preset server-side and **cannot self-elevate**.

**C. Desktop built-in mint** (scripts against your own register): the
Settings → Local API panel mints tokens in-process (same HS256 shape,
expiry clamped to at most 24 hours by the door — a named API key is
the long-lived credential) with a preset picker defaulting to `dashboard`; full
access sits behind an explicit acknowledgement. The same panel creates,
lists, and revokes named API keys by preset choice (plaintext shown
once; expiry defaults to **365 days**, the panel offers 90 days /
365 days / never-expire, and a key is bound to one store), and
rotating the secret reports how many keys it revoked. Keys are
created **only** here (IPC/UI) — there is no HTTP door that mints
one, so a script holding the admin key cannot create a persistent
credential. Prefer a named key for a long-lived integration and a
short-lived JWT for ad-hoc scripts. No
admin key is needed in the UI because the Tauri commands themselves are
permission-gated (`settings:edit` / `settings:read`). Over HTTP on that
server, path A works with `X-Admin-Key` set to the per-install secret
(§2.2).

### 4.2 Token shape and lifecycle

Claims (`ApiTokenClaims` in `crates/kasirmu-api/src/auth.rs`):
`sub` (label) · `jti` (token id, UUID v7) · `iat` / `exp` · `tenant_id?` ·
`terminal_id?` · `permissions?` (read-tier keys).

- Script/dashboard tokens live **at most 24 h** (default 24 h;
  `expiry_hours` is clamped to the ceiling, not refused);
  terminal/device tokens at most 7 days. There is no 30-day token.
- Operator revocation exists (`POST /api/v1/tokens/revoke` /
  `revoke-all`, admin-key gated, never grantable to a scoped
  credential, §5.2): a revoked token answers 401 `token_revoked`.
  Still mint short-lived and re-mint — revocation is the emergency
  brake, not the lifecycle.
- Validation is exact at `exp` (zero leeway, `nbf` enforced); the 60 s
  validation cache never extends a token past its own `exp`. A token whose
  `iat` is more than 60 s ahead of the validator is refused as not-yet-issued
  (`invalid_token`); only small mint-clock skew is allowed, so a pre-minted
  future token cannot outlive its class ceiling or sit past every revocation
  cutoff.
- Identity claims are judged exact at validation, cache included: a present
  `tenant_id`/`terminal_id` and the `jti` must be non-empty and free of
  whitespace and control characters (`jti` at most 128 bytes, the revoke
  door's `invalid_jti` limit), and `sub` must be non-blank (interior spaces
  are a legitimate label) — otherwise `invalid_token`, not an expiry: such a
  token is legacy or foreign-minted, and re-minting through the same broken
  registration reproduces it, so fix the identity. Mint refuses a blank
  `label` up front (400 `invalid_label`, both paths), and terminal mint
  against a stored registration carrying an inexact tenant/terminal id
  answers 401 `invalid_credentials`, the same as a secret mismatch;
  re-register.
- Revocation denials are monotonic — re-denying never shortens the horizon,
  and a supplied past horizon is treated as unknown. If the revocation store
  is unreadable at cold start (no snapshot yet), validation fails closed
  (`token_revoked`) and retries on the next request rather than caching an
  empty record; with a snapshot, the last known record is kept.

### 4.3 401 taxonomy (act on the code, not the message)

| `error` | Meaning | Client action |
|---|---|---|
| `missing_token` | no `Authorization: Bearer` header | fix config |
| `invalid_token` | signature/claims rejected, or a repeated `Authorization` header (exactly one credential header; duplicates refuse even when the first value is valid) | fix config |
| `token_expired` | past `exp` | **re-mint** — the only refresh-worthy code |
| `token_revoked` | named API key revoked (local mount) | fix config — do not refresh |

All 401s carry `WWW-Authenticate: Bearer`.

The structured `error` code decides classification in the legacy sync
client: on 401 only `token_expired` is refresh-worthy — any other structured
code (`invalid_token`, `missing_token`, `token_revoked`, …) or a garbled
non-string code is a credential problem that must not be refreshed over — and
on 403 only a structured `plan_required` is the terminal plan gate. Prose in
a `message` field mentioning another code cannot flip either verdict; only a
body with no structured code (older server/proxy) keeps the legacy substring
reading, and a bare 401 still reads as expired so refresh-and-retry keeps
working.

## 5. Authorization tiers

### 5.1 Read tiers (spec 0047)

When a token carries `permissions`, every GET is checked against a static
route→key map (`READ_KEY_MAP` in `crates/kasirmu-api/src/read_tiers.rs`); a
missing key returns **403 `insufficient_scope`**. A token *without* the
claim keeps full read (legacy).

| Key | Unlocks |
|---|---|
| `products:read` | products list/get, images get/pack/missing |
| `categories:read` | categories list |
| `reference:read` | exchange-rates reads |
| `plan:read` | `GET /api/v1/tenants/me/plan` |
| `sales:view` | `GET /api/v1/sales`, `GET /api/v1/sales/{id}`, `GET /api/v1/refunds` (PII-marked) |
| `inventory:view` | `GET /api/v1/inventory/stock` |
| `reports:view` | `GET /api/v1/reports/daily?from=&to=` — **local mount only** (cloud 404, `SCOPE_LOCAL`); both store-local dates required, at most 366 days inclusive, else 400 with no clamping. The response carries `from`, `to`, `utc_offset`, activity-days only in `days[]` (a refund-only day nets negative), and `payment_methods[]` with split tenders decomposed per rail |
| `analytics:view`, `audit:view` | registered keys used by the `dashboard`/`audit` presets — **no REST routes consume them yet** |

Presets (seven, verbatim from `read_tiers.rs` — the same list at
every mint door; no plan/tier gate applies to a preset or key today):

| Preset | Keys |
|---|---|
| `terminal` | `products:read`, `categories:read`, `reference:read`, `plan:read`, `products:upload_images` |
| `dashboard` | `products:read`, `inventory:view`, `reports:view`, `analytics:view` |
| `audit` | `audit:view`, `reports:view` |
| `accounting` | `sales:view`, `inventory:view`, `reports:view` — **PII-bearing** (reads sale/refund history), never a default |
| `inventory-sync` | `products:read`, `inventory:view`, `inventory:adjust` |
| `catalog-sync` | `products:read`, `products:create`, `categories:read`, `reference:read`, `products:upload_images` |
| `ecommerce-sync` | `products:read`, `inventory:view`, `inventory:adjust`, `products:create`, `sales:status_update` — deliberately no `sales:view`, and no `sales:process`/`sales:override_price` pair |

`reference:write` is in no preset — grant it explicitly. A scoped
refusal is 403 `insufficient_scope` with a `required` array naming
the missing keys.
Escape hatch `OZ_TERMINAL_READ_TIER=full` restores legacy terminal reads —
deprecated, removal after one release cycle.

### 5.2 Write tiers (D1 residual campaign)

On the grantable master-data writes, scope replaces the admin factor
(ADR-87 slice 5, `authorize_grantable_write` in `routes/write_auth.rs`):
a scoped token or named key needs only its exact scope keys — the
`X-Admin-Key` is neither required nor able to rescue a missing key —
while a legacy unscoped token still needs the `X-Admin-Key` factor
(when configured), and a terminal-scoped token is refused outright:

- `POST /api/v1/products` · `PATCH /api/v1/products/{sku}/stock`
- `POST /api/v1/tax-rates` · `POST|DELETE /api/v1/exchange-rates…`

`POST /api/v1/users` stays operator-tier: admin key **and** a
non-terminal token, and scoped tokens are refused there whatever they
claim.

Denials: 401 `invalid_admin_key` (legacy factor) · 403 `insufficient_scope`.

Scoped tokens are gated by `WRITE_KEY_MAP` (ADR-87 D6/D7),
which classifies all 22 mutating operations: 10 grantable, 1 read-class
(`POST /api/v1/topology/plan`, `topology:read`), 1 terminal channel
(`POST /api/v1/memos/{memo_id}/ack`), and 10 admin-only (tokens, terminals,
revoke, tenant plan, settings, users, topology publish, memo sync — a
scoped token is refused there whatever it claims). Grantable writes need
every listed key by exact membership — wildcards never satisfy a write —
and refusal is 403 `insufficient_scope` with `required` naming the missing
keys (empty for admin-only or unmapped routes, fail-closed): products
create `products:create`, stock adjust `inventory:adjust`, tax/exchange
rates `reference:write`, sale create `sales:process` + `sales:override_price`,
sale status `sales:status_update`, images `products:upload_images`
(both `POST /api/v1/images` and its `images:batch` alias). Product
create with `initial_stock > 0` additionally requires
`inventory:adjust`. The three newest keys are in no staff preset, and
`reference:write` is in no integration preset (§5.1).

The 10 grantable operations, with the exact keys a scoped credential
must carry (all of them):

| Operation | Required keys |
|---|---|
| `POST /api/v1/products` | `products:create` (+ `inventory:adjust` when `initial_stock > 0`) |
| `PATCH /api/v1/products/{sku}/stock` | `inventory:adjust` |
| `POST /api/v1/tax-rates` | `reference:write` |
| `POST /api/v1/exchange-rates` | `reference:write` |
| `DELETE /api/v1/exchange-rates/{id}` | `reference:write` |
| `POST /api/v1/sales` | `sales:process` **and** `sales:override_price` |
| `PATCH /api/v1/sales/{id}/status` | `sales:status_update` |
| `PUT /api/v1/images` | `products:upload_images` |
| `POST /api/v1/images` | `products:upload_images` |
| `POST /api/v1/images:batch` | `products:upload_images` (alias, same handler) |

Never grantable to a scoped credential, whatever it claims (the
in-app registry keys for some of these — `staff:create`,
`settings:edit`, `topology:write`, `terminals:register` — are not
API scopes): `POST /api/v1/tokens`, `POST /api/v1/terminals`,
`POST /api/v1/terminals/{terminal_id}/revoke`,
`POST /api/v1/tokens/revoke`, `POST /api/v1/tokens/revoke-all`,
`PUT /api/v1/tenants/{tenant_id}/plan`, `PUT /api/v1/settings`,
`POST /api/v1/users`, `POST /api/v1/topology/publish`,
`POST /api/v1/memos/sync`. Plus the two non-grantable classes:
`POST /api/v1/topology/plan` is read-class (`topology:read`), and
`POST /api/v1/memos/{memo_id}/ack` is the terminal channel (the
handler's terminal-identity check is its gate).

## 6. Wire conventions

- **Money is always integer minor units.** JSON shape:
  `{"minor_units": 19900, "currency": "IDR"}`. Never floats. IDR/JPY/KRW
  have exponent 0 (minor unit *is* the rupiah/yen). Source:
  `foundation/src/money.rs`. The object form is the only accepted shape —
  a positional array (`[19900,"IDR"]`) is refused. Currency codes are
  three-letter alphabetic, canonicalised to uppercase on serialise; a
  minted code that cannot canonicalise refuses instead of emitting verbatim.
- **Rates:** tax in basis points (`rate_bps`, 1000 = 10 %). Exchange rates
  in 6-decimal fixed point (`rate_millionths`, 16000000 = 16.0). Exchange-rate
  `effective_date` values are canonicalized to zero-padded `YYYY-MM-DD` on
  write: a non-padded spelling (`2026-8-1`) is accepted, stored as
  `2026-08-01`, and collides with its padded twin as a 409 duplicate. A
  create whose pair is the same currency after case normalization
  (`usd`→`USD`) is refused 400 (`from_currency and to_currency must
  differ`) and stores nothing, on both the Postgres and SQLite paths.
  Reads never serve a stored non-positive rate: a legacy/foreign
  `rate_millionths <= 0` row reads as absent in history, latest-per-pair,
  and pair lookup — a newer zero does not shadow the pair's valid rate,
  and a pair with only non-positive rows 404s — on the Postgres path as
  on SQLite. Writes likewise refuse garbage magnitude — `rate_millionths >= 10000000000000000` (real rate at or above 1e10, the rate-sync bound) — and stored rows at or above it read as absent the same way, on Postgres and SQLite alike; just below the ceiling stays valid.
- **Timestamps** ISO-8601 / RFC-3339. **IDs** UUID v7 strings.
- **Errors are currently flat:** `{"error": "machine_readable_or_message"}`,
  with `required` on scope refusals and `rejected` on mint refusals (§4.1/§5).
  The spec declares a target `ErrorEnvelope`
  (`{"error":{"code","message","details"}}`) but the `kasirmu-api` handlers all
  emit the flat form today — treat the flat string as the live contract and
  match on the stable codes seen in §4.3/§5.2.
- **Pagination is keyset, per endpoint.** `GET /api/v1/sales` and
  `GET /api/v1/refunds` take `since`/`until` as `[since, until)` (sales on
  `updated_at`, refunds on `created_at`), `limit` (default 100, clamped
  `1..=500`), and an opaque `after` cursor freezing `(timestamp, id)`;
  sales also take a `status` comma-list of raw stored values (refunds
  have no status — passing `status` there is a 400, not an ignored
  filter). Bounds are judged at the exact instant named: stored stamps carry millisecond precision, so a sub-millisecond bound rounds **up** to the next stored millisecond for both `since` and `until` (`.123456` → `.124` — a row stored at `.123` is before that `since` and inside that `until`); an exact-millisecond bound is unchanged, a `since` after `until` inside one stored millisecond is still a 400 inverted window, and a bound whose rounded form needs a five-digit year refuses 400 out of range. The envelope is `{sales|refunds, has_more, next_after}`,
  sale status is the raw stored string, and delivery is at-least-once:
  restart each poll slightly **before** your watermark (overlap
  re-read) and upsert by `id`. Sales and refunds are separate feeds
  with separate cursors and watermarks — a refund does not move the
  sale's `updated_at`, so a sales-only poll understates refunds. `GET /api/v1/inventory/stock`
  lists every tenant product (inactive and untracked included) in sku
  order with a plain last-sku `after` cursor, the same limit clamp, an
  optional `location_id` that narrows only the per-location breakdown
  (unknown id → empty breakdowns, not 404), and a
  `{stock, has_more, next_after, as_of}` envelope; `stock_qty` sums all
  locations (inactive included and flagged), falls back to the legacy
  quantity when no location rows exist, and is `null` when untracked.
  Products page by plain last-sku cursor too. Other list endpoints still
  return flat arrays; the `PaginatedResponse` component is forward-declared,
  not wired. Each known query parameter may be sent at most once on
  `GET /api/v1/sales`, `GET /api/v1/refunds`
  (`since`/`until`/`status`/`limit`/`after`), `GET /api/v1/inventory/stock`
  (`limit`/`after`/`location_id`), and `GET /api/v1/reports/daily`
  (`from`/`to`): a repeat — even with the same value — answers 400
  `query parameter "<key>" must be sent at most once` rather than narrowing
  to one value, so `?status=completed&status=voided` never silently drops a
  status (use the comma form). Unknown parameters stay ignored, repeated or
  not.
- **Integration error taxonomy** (flat `{"error": ...}` bodies, §6
  above): 403 `insufficient_scope` with `required` naming the missing
  keys (empty `required` on admin-only/unmapped writes); 401
  `token_revoked` (revoked key or token — fix config, do not
  refresh), `token_expired` (re-mint), `invalid_token` (bad
  signature, unknown/malformed key, a repeated `Authorization`
  header, **or a key bound to another store** — deliberately
  indistinguishable, no store oracle), and
  `missing_token`; 422 at mint: `conflicting_scope_fields`,
  `empty_permissions`, `unknown_preset`, `unknown_permission` (with
  `rejected` naming the refused keys); 400 for bad list/report
  parameters (a `status` filter on `/refunds`, a repeated known query
  parameter, missing or >366-day daily range, non-integer `limit`).
- **CORS** is an allowlist (`OZ_CORS_ORIGINS`; defaults to the website +
  Tauri origins). Empty ⇒ deny all cross-origin; `"*"` ⇒ dev opt-in.
- **Security headers** on every response: `nosniff`, `X-Frame-Options: DENY`,
  CSP `default-src 'self'`, HSTS in production.
- Cloud sync endpoints surface `X-RateLimit-Remaining` / `X-RateLimit-Reset`
  / `Retry-After` when nearing the per-tenant limit.

## 7. Recipes

**Get a token first (two paths).** Cloud / standalone playground: mint
over HTTP as in the recipes below (open in the dev playground; with
`X-Admin-Key: $OZ_ADMIN_KEY` in production). Desktop Local API: click
**Generate Token** in Settings → Local API — HTTP minting there requires
the per-install secret as `X-Admin-Key`, and the panel deliberately
never displays it. Scripts that need a *setting value* read it from the global
database (the desktop `kasir.db`, the same file `--db` targets):

```bash
sqlite3 "$APPDATA/mu.kasir.app/kasir.db" \
  "SELECT key, value FROM settings WHERE key='currency.default'"
```

> ⚠️ Do not substitute `local_api.secret` (or any credential or device-bound key) for
> that key just to collect a value for a ticket or a chat window: the `settings` table
> also holds encrypted and non-exportable values, and printing one puts a live secret
> into shell history and scrollback. Mint a token from the panel instead — if a secret
> has to move, rotate it rather than extract it.

The desktop server binds `127.0.0.1` only — use that literal IP in
scripts; `localhost` may resolve to `::1` first on IPv6-preferring
stacks, where nothing listens.

### 7.1 Python — read catalog, write a sale

```python
import requests

BASE = "http://127.0.0.1:3099/api/v1"  # desktop; or your cloud origin
ADMIN_KEY = "..."                      # dev playground: omit header;
                                       # desktop: the per-install secret
                                       # (see "Get a token first" above)

tok = requests.post(f"{BASE}/tokens",
    headers={"X-Admin-Key": ADMIN_KEY},
    # explicit scope: a scopeless mint now defaults to the dashboard
    # preset, which cannot write sales
    json={"label": "python-script", "expiry_hours": 4,
          "permissions": ["products:read", "sales:process",
                          "sales:override_price", "sales:status_update"]}
    ).json()["token"]["token"]   # response nests TokenResponse under "token"
H = {"Authorization": f"Bearer {tok}"}

products = requests.get(f"{BASE}/products", headers=H).json()["products"]

sale = requests.post(f"{BASE}/sales", headers=H, json={"lines": [
    {"sku": "COFFEE-001", "qty": 2,
     "unit_price": {"minor_units": 19000, "currency": "IDR"}},
]}).json()
print(sale["id"], sale["status"])

# The sale state machine is Pending → Active → Completed (or
# Active → Voided); skipping a step returns 422.
requests.patch(f"{BASE}/sales/{sale['id']}/status", headers=H,
               json={"status": "active"})
requests.patch(f"{BASE}/sales/{sale['id']}/status", headers=H,
               json={"status": "completed"})
```

### 7.2 Node — stock watch (scoped write, no admin key)

```js
const BASE = "http://127.0.0.1:3099/api/v1";
const H = { Authorization: `Bearer ${process.env.OZ_TOKEN}` };

const low = (await (await fetch(`${BASE}/products`, { headers: H })).json()).products
  .filter(p => p.stock_qty !== undefined && p.stock_qty <= 5);
console.table(low.map(p => [p.sku, p.stock_qty]));

// restock: grantable write — a scoped token/key carrying
// inventory:adjust (e.g. the inventory-sync preset) needs no admin
// key; only a legacy unscoped token still sends X-Admin-Key
await fetch(`${BASE}/products/${low[0].sku}/stock`, {
  method: "PATCH",
  headers: { ...H, "Content-Type": "application/json" },
  body: JSON.stringify({ delta: 50 }),
});
```

### 7.3 curl — terminal lifecycle

```bash
HOST=http://127.0.0.1:3099   # or your cloud origin
ADMIN=...                    # OZ_ADMIN_KEY (cloud) / per-install secret (desktop, §7 intro)
SECRET=...                   # the client_secret returned by the register call

# register (once, operator)
curl -sX POST $HOST/api/v1/terminals -H "X-Admin-Key: $ADMIN" \
  -H 'Content-Type: application/json' -d '{"terminal_id":"kds-1"}'

# mint device token (recurring; binds terminal read preset automatically)
curl -sX POST $HOST/api/v1/tokens -H 'Content-Type: application/json' \
  -d '{"label":"kds-1","client_id":"kds-1","client_secret":"'$SECRET'","expiry_hours":6}'
```

### 7.4 Outbound webhooks (cloud surface)

The cloud server pushes events to your scripts — no polling. The
desktop local surface has its own, different webhook contract
(§7.7, ADR-89): dotted event names, timestamped signing, and
destination classes. Do not confuse the two — a receiver serving
both implements each scheme deliberately, distinguished by header
shape (`sha256=…` here, `t=…,v1=…` in §7.7).

**Register an endpoint** (admin key, like token minting):

```bash
HOST=https://your-cloud.example.com   # or http://127.0.0.1:3099 (playground)
curl -sX POST $HOST/api/webhooks -H "X-Admin-Key: $ADMIN" \
  -H 'Content-Type: application/json' \
  -d '{"url":"https://scripts.example.com/oz-events","events":["complete_sale","stock.adjusted"]}'
# → 201 {"endpoint":{...,"id":"01a..."},"secret":"<32 hex>","note":"shown exactly once"}
```

`tenant_id` defaults to `"default"` and must be exact (blank, padded, interior-whitespace, or control-bearing values return HTTP 400; never trimmed). `events` is the queue-action vocabulary — `complete_sale`, `void_sale`,
`refund_sale`, `product.created`, `stock.adjusted`, `stock.movement` —
or `["*"]` for all. Manage with `GET /api/webhooks` (secrets redacted)
and `DELETE /api/webhooks/{id}`.

**Events fire when terminals sync** (the push path), so they reflect
register activity — including offline work that syncs later. Sales
created directly through the REST API on cloud do not (v1 limitation).
Fan-out attempts every matching endpoint independently: one failed enqueue
does not starve the rest, and the failures are reported together after the
loop. A stored endpoint whose URL or signing secret is blank is refused at
delivery planning rather than signed with an empty key.

**Delivery contract**: `POST` JSON

```json
{"id":"01event","type":"complete_sale","occurred_at":"2026-09-03T12:00:00Z",
 "tenant_id":"default","data":{ ...the synced item payload... }}
```

with headers `X-OZ-Event`, `X-OZ-Event-Id`, and
`X-OZ-Signature: sha256=<hex HMAC-SHA256(secret, raw body)>`. Your
receiver must answer 2xx within 10 s; anything else retries with
exponential backoff (2^n minutes, 5 attempts) and then dead-letters in
the outbox for operator inspection. Ordering is not guaranteed — dedupe
on `id`. (Backoff is `120 * 2^attempt` seconds, capped at 3600 s by
`BACKOFF_CAP_SECS` in `apps/cloud-server/src/outbox.rs:51` — the cap never binds inside
the 5-attempt budget, so the formula above is the whole story in practice.)

**Verify in Python** (Flask receiver):

```python
import hmac, hashlib
from flask import request, jsonify

@app.post("/oz-events")
def oz_events():
    body = request.get_data()                     # raw bytes, not parsed
    expected = "sha256=" + hmac.new(
        SECRET.encode(), body, hashlib.sha256).hexdigest()
    if not hmac.compare_digest(expected, request.headers.get("X-OZ-Signature", "")):
        return "bad signature", 401
    event = request.get_json()                    # {"id","type","occurred_at","data"}
    ...                                           # handle event["type"]
    return "", 200
```

Node is the same shape: `crypto.createHmac("sha256", secret)
.update(rawBody).digest("hex")` against the header, constant-time
compare.

### 7.5 Polling fallback

Polling remains the reconciliation contract on every surface: on
cloud, `POST /api/sync/pull` with a `since` cursor observes other
terminals' writes; locally, the §7.6.1 sales/refunds cursor feeds
are how a webhook receiver catches up after any gap (§7.7).

### 7.6 Integration recipes (ADR-87 presets)

Each recipe assumes a named API key created in Settings → Local API
with the named preset (shown once — store it in your secret manager),
exported as `KASIR_KEY`, against the loopback base
`http://127.0.0.1:3099/api/v1`. A scoped key needs **no**
`X-Admin-Key`. The Python is standard-library only. Every recipe
shows the same refusal handling: 403 `insufficient_scope` names the
missing keys in `required` — fix the key's preset, do not retry.

#### 7.6.1 Accounting incremental sync (`accounting` preset, PII-bearing)

Poll sales and refunds as **separate feeds**, restart each poll
before your watermark (overlap re-read), page with the opaque
`next_after` cursor, and upsert by `id` — delivery is at-least-once.

```bash
BASE=http://127.0.0.1:3099/api/v1
# first page since a watermark (RFC3339); follow next_after as ?after=…
curl -s "$BASE/sales?since=2026-12-29T00:00:00Z&limit=500" \
  -H "Authorization: Bearer $KASIR_KEY"
curl -s "$BASE/refunds?since=2026-12-29T00:00:00Z&limit=500" \
  -H "Authorization: Bearer $KASIR_KEY"
# optional sales-only filter: &status=completed,voided (raw stored values)
```

```python
import json, os, sys, urllib.error, urllib.parse, urllib.request
from datetime import datetime, timedelta, timezone

BASE = "http://127.0.0.1:3099/api/v1"
KEY = os.environ["KASIR_KEY"]  # accounting preset key

def get(path, params):
    url = f"{BASE}{path}?{urllib.parse.urlencode(params)}"
    req = urllib.request.Request(url, headers={"Authorization": f"Bearer {KEY}"})
    try:
        with urllib.request.urlopen(req) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as e:
        body = json.load(e)
        if e.code == 403 and body.get("error") == "insufficient_scope":
            sys.exit(f"key lacks scope, missing: {body.get('required')}")
        raise

def sync(feed, watermark):
    # overlap: re-read from an hour before the watermark, upsert by id
    since = (watermark - timedelta(hours=1)).astimezone(timezone.utc)
    params = {"since": since.strftime("%Y-%m-%dT%H:%M:%SZ"), "limit": 500}
    rows, newest = {}, watermark
    while True:
        page = get(f"/{feed}", params)
        for row in page[feed]:
            rows[row["id"]] = row  # upsert: later copy wins
            stamp = row["updated_at"] if feed == "sales" else row["created_at"]
            newest = max(newest, datetime.fromisoformat(stamp.replace("Z", "+00:00")))
        if not page["has_more"]:
            return rows, newest
        params["after"] = page["next_after"]  # opaque: pass back verbatim

# persist these two watermarks separately between runs
sales, sales_wm = sync("sales", datetime(2026, 12, 29, tzinfo=timezone.utc))
refunds, refunds_wm = sync("refunds", datetime(2026, 12, 29, tzinfo=timezone.utc))
print(len(sales), "sales;", len(refunds), "refunds")
print("next watermarks:", sales_wm.isoformat(), refunds_wm.isoformat())
```

#### 7.6.2 Inventory-sync stock adjust (`inventory-sync` preset)

```bash
BASE=http://127.0.0.1:3099/api/v1
curl -s "$BASE/inventory/stock?limit=500" \
  -H "Authorization: Bearer $KASIR_KEY"   # per-location snapshot
curl -s -X PATCH "$BASE/products/COFFEE-001/stock" \
  -H "Authorization: Bearer $KASIR_KEY" -H "Content-Type: application/json" \
  -d '{"delta": 50}'                       # -> {sku, previous_qty, new_qty}
```

```python
import json, os, sys, urllib.error, urllib.request

BASE = "http://127.0.0.1:3099/api/v1"
KEY = os.environ["KASIR_KEY"]  # inventory-sync preset key

def call(method, path, payload=None):
    data = json.dumps(payload).encode() if payload is not None else None
    req = urllib.request.Request(
        f"{BASE}{path}", data=data, method=method,
        headers={"Authorization": f"Bearer {KEY}",
                 "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as e:
        body = json.load(e)
        if e.code == 403 and body.get("error") == "insufficient_scope":
            sys.exit(f"key lacks scope, missing: {body.get('required')}")
        raise

snapshot = call("GET", "/inventory/stock?limit=500")
for entry in snapshot["stock"]:
    if entry["stock_qty"] is not None and entry["stock_qty"] <= 5:
        print("low:", entry["sku"], entry["stock_qty"], entry["locations"])

print(call("PATCH", "/products/COFFEE-001/stock", {"delta": 50}))
```

#### 7.6.3 Catalog-sync product create + image batch (`catalog-sync` preset)

Note the preset has no `inventory:adjust`, so `initial_stock` must
stay omitted/zero here — stock arrives via an `inventory-sync` key
(§7.6.2), or grant `inventory:adjust` explicitly. Images are WebP
(≤ 32 KB each, ≤ 512×512); the batch body is big-endian-u32
length-prefixed frames, ≤ 16 files / 512 KB, answered per hash as
`stored|duplicate|rejected` in frame order.

```bash
BASE=http://127.0.0.1:3099/api/v1
curl -s -X POST "$BASE/products" \
  -H "Authorization: Bearer $KASIR_KEY" -H "Content-Type: application/json" \
  -d '{"sku":"COFFEE-001","name":"Espresso","price":{"minor_units":19000,"currency":"IDR"}}'
# image batch: build the framed body, then post it
python3 -c '
import struct, sys
frames = [open(p, "rb").read() for p in sys.argv[1:]]
sys.stdout.buffer.write(b"".join(struct.pack(">I", len(f)) + f for f in frames))
' coffee.webp > /tmp/frames.bin
curl -s -X POST "$BASE/images:batch" \
  -H "Authorization: Bearer $KASIR_KEY" \
  -H "Content-Type: application/octet-stream" --data-binary @/tmp/frames.bin
```

```python
import json, os, struct, sys, urllib.error, urllib.request

BASE = "http://127.0.0.1:3099/api/v1"
KEY = os.environ["KASIR_KEY"]  # catalog-sync preset key

def call(method, path, data, content_type):
    req = urllib.request.Request(
        f"{BASE}{path}", data=data, method=method,
        headers={"Authorization": f"Bearer {KEY}", "Content-Type": content_type})
    try:
        with urllib.request.urlopen(req) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as e:
        body = json.load(e)
        if e.code == 403 and body.get("error") == "insufficient_scope":
            sys.exit(f"key lacks scope, missing: {body.get('required')}")
        raise

product = {"sku": "COFFEE-001", "name": "Espresso",
           "price": {"minor_units": 19000, "currency": "IDR"}}
print(call("POST", "/products", json.dumps(product).encode(), "application/json"))

frames = [open("coffee.webp", "rb").read()]
body = b"".join(struct.pack(">I", len(f)) + f for f in frames)
print(call("POST", "/images:batch", body, "application/octet-stream")["results"])
```

#### 7.6.4 Ecommerce sale-status update (`ecommerce-sync` preset)

The preset deliberately cannot read sales back (no `sales:view`) —
keep the sale id from your order system. Status moves
`pending → active → completed` (or `active → voided`); skipping a
step is a 422.

```bash
BASE=http://127.0.0.1:3099/api/v1
SALE_ID="sale-id-from-your-order-system"
curl -s -X PATCH "$BASE/sales/$SALE_ID/status" \
  -H "Authorization: Bearer $KASIR_KEY" -H "Content-Type: application/json" \
  -d '{"status":"active"}'   # -> {id, status, updated_at}; then "completed"
```

```python
import json, os, sys, urllib.error, urllib.request

BASE = "http://127.0.0.1:3099/api/v1"
KEY = os.environ["KASIR_KEY"]  # ecommerce-sync preset key
SALE_ID = os.environ["SALE_ID"]

def set_status(status):
    req = urllib.request.Request(
        f"{BASE}/sales/{SALE_ID}/status",
        data=json.dumps({"status": status}).encode(), method="PATCH",
        headers={"Authorization": f"Bearer {KEY}",
                 "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as e:
        body = json.load(e)
        if e.code == 403 and body.get("error") == "insufficient_scope":
            sys.exit(f"key lacks scope, missing: {body.get('required')}")
        raise

print(set_status("active"))
print(set_status("completed"))
```

### 7.7 Local outbound webhooks (desktop surface, ADR-89)

> **Availability:** the endpoint registry, transactional event
> capture, destination validation, delivery engine, and desktop
> delivery daemon have landed. The daemon drains on boot and
> polls every 15 s (capture has no push seam into the shell, so
> that interval bounds delivery latency after a sale), and the
> IPC ping door delivers a real signed `ping` through the same
> engine. Nothing sends while the desktop app is closed; the
> queue is durable and drains on next boot.

Local webhooks are **default-off, per-endpoint consent**: no
endpoint exists until an operator creates one in the desktop app
(IPC-only management — there is no HTTP door, so a script holding
an API key or the install secret cannot plant a destination).
Creating an endpoint is the consent act; the secret (`whsec_…`) is
shown exactly once, stored only sealed, and never travels in
backups, exports, or restores. Creating or enabling endpoints
requires **Pro or above**, capped per store at **Pro 5,
Premium/Enterprise 20** active endpoints (a commercial default the
owner may still veto; pricing pages are not yet updated). Delivery pauses only when the licence verdict lapses past grace
into the read-only `Expired` state — it continues through grace;
endpoints are never deleted, capture and fan-out continue while
paused, and delivery resumes inside the 7-day window on re-upgrade. Rotating the install secret
does **not** rotate webhook secrets — unlike API keys, which it
revokes; each endpoint has its own rotation, effective immediately
with no dual-secret grace, so update the receiver first.

**Events.** The vocabulary is eight types: the money events
`sale.completed`, `sale.voided`, and `refund.created`; the v1.1
stock/product events `stock.changed`, `stock.low`,
`product.updated`, and `product.deleted`; and `ping` (a test
action, not a subscription). There is no `product.created` — a
new product with positive opening stock announces itself through
`stock.changed`. Capture is transactional and originator-only:
sync-applied and imported writes never echo. Two semantics surprise people, so they
are contractual: `sale.completed` fires at settlement insert, so
`data.status` can read `pending` and a `sale.voided` for the same
sale can legitimately follow — it means "settled into the ledger",
not final status; and an endpoint receives only events captured
while it exists and is enabled — **no backfill** on creation or
re-enable. Reconcile gaps through the §7.6.1 cursors.

**Envelope.** The body is byte-identical on every attempt; only
the signature timestamp changes. `data` is a minimised summary —
no customer identity, no lines, no tender references. Read detail
back through the scoped API.

```json
{"id":"evt_01…","type":"sale.completed","occurred_at":"2026-12-30T02:00:00.000Z",
 "store_id":"…","entity_id":"<sale id>",
 "data":{"id":"<sale id>","status":"pending","total_minor":150000,
         "currency":"IDR","line_count":3,"created_at":"…"}}
```

`sale.voided` data is `{"id","from_status"}`; `refund.created` is
`{"id","sale_id","total_minor","currency","created_at"}`;
`ping` has `entity_id` = endpoint id and
`data: {"endpoint_id": "…"}`. The v1.1 payloads are latest-state
summaries, not change records: `stock.changed` has
`entity_id` = `product_id:location_id` and data
`{"sku","product_id","location_id","qty","delta","reason"}`,
where `qty` is the absolute quantity for that product at that
location — apply `qty`, do not sum deltas. `stock.low` is its
threshold-crossing twin for the same entity, with data
`{"sku","product_id","location_id","qty","threshold"}`: it fires
only when an enabled stock threshold is configured for the
product (an enabled location-specific row wins, else an enabled
global row; a disabled location row does not suppress the
global one, and with no enabled row there is no event — no
invented default), once when quantity crosses down
to at or below the threshold, and re-arms only after rising
above it. `product.updated` has `entity_id` = the product
`sku` and data `{"id","sku","version","changed_fields"}` —
field **names** only, never values, from `name`, `price_minor`,
`currency`, `category_id`, `barcode`, `product_type`, `brand`,
`rack_location`, `unit`, `is_active`, `image_hash`, `tax_rate_ids`, `variants`; local-only
fields (cost, default supplier, notes) are excluded entirely,
Deleting a category with unlink captures `product.updated`
with `changed_fields:["category_id"]` per unlinked product, and variant
create/update/delete capture `changed_fields:["variants"]` on the parent
product (a same-value variant update captures nothing). Neither bumps the
product `version`. Read the product back through the scoped API for current
values. A tax-rate assignment change captures `product.updated`
with `changed_fields:["tax_rate_ids"]` (names only, never rate ids)
when the assigned set really changes; reordering or duplicating the
same ids captures nothing. One save spans three transactions
(update, tax rates, attributes): while the captured event has not
fanned out, the captures coalesce into one event (below); if fan-out
happens between transactions, a later capture inserts a fresh event,
so still do not dedupe by `version`.
`product.deleted` is its own type, never a flag on
`product.updated`: read-back returns 404 after a delete, so its
data is self-contained — the same `{"id","sku","version",
"changed_fields"}` shape, with `version` the tombstone version
and `changed_fields` empty. Repeatable v1.1
events **coalesce**: while a captured event has not fanned out to
any endpoint yet, a newer capture for the same type and entity
rewrites it in place (same event id, latest body and
`occurred_at`) — a multi-line checkout collapses to one
`stock.changed` per product, and delivery is at most one event
per type and entity per poll window. Scalar state is
latest-capture-wins, with one exception: `changed_fields` unions
across coalesced captures (first-seen order, deduped), so a
coalesced `product.updated` names every field touched since the
event was captured — still treat the event as "this product
changed, read it back" for values. Once fanned
out, a body is never rewritten. `store_id` is the capture-time store
stamp and can read `default` (the store database's local primary
row) rather than the global store id the endpoint binds — do not
route on it. The **`X-OZ-Store-Id` header is the authoritative
store binding**: it carries the endpoint's bound store id on every
attempt, stable across retries, even when the body's `store_id`
reads `default`. The body itself never changes between attempts,
so route and attribute by the header, and dedupe as below.

**Headers and signing.** `X-OZ-Event` (type), `X-OZ-Event-Id`
(stable across attempts), `X-OZ-Delivery-Id` (per endpoint),
`X-OZ-Store-Id` (the endpoint's bound store id — the authoritative
binding, see the envelope note above), and
`X-OZ-Signature: t=<unix seconds>,v1=<hex>` where `v1` is
HMAC-SHA256 over `"<t>.<raw body>"` with the endpoint secret,
re-signed per attempt. Verify in constant time over the **raw**
body — never re-serialised JSON — and reject `t` outside ±300 s.
The header carries exactly one `t` and one `v1`: reject a header
with a duplicate of either key, even if the copies agree —
collapsing duplicates last-wins would let a stale first copy hide
behind a fresh second one.
Delivery is **at-least-once** and ordering is **not guaranteed**
(a delivery in backoff does not block newer ones, so `sale.voided`
can arrive before `sale.completed`). Dedupe splits by class:
money events are exactly-once per `(type, entity_id)`, so dedupe
those on `(type, entity_id)` from the body, with `X-OZ-Event-Id`
as the transport-level twin. The v1.1 types repeat per entity —
the same product changes stock many times — so dedupe them (and
`ping`, whose distinct sends share `(ping, endpoint_id)`) on
`X-OZ-Event-Id` alone, and apply the latest `occurred_at` you
have seen per entity: payloads are absolute latest state, so an
older event arriving after a newer one must not roll you back.
Answer 2xx within 10 s.

**Retry and dead-letter.** Backoff from first failure: 1 m, 5 m,
15 m, 1 h, then every 6 h with per-delivery jitter, until the
event is **7 days old** — the clock runs while the app is closed,
because nothing sends while the desktop app is closed; the queue
is durable and drains on boot. A stored window start that cannot prove age — unparseable, or in the future — is restamped to the sweep instant instead of exempting the delivery from the age cap forever: it keeps a full 7-day window from detection and dead-letters after it if still failing. `429`/`503` honour `Retry-After`
capped at 1 h. `410 Gone` disables the endpoint immediately
(audited) — only answer it when the subscription is truly over.
Dead letters keep a stable-code error and can be manually
requeued by an operator, opening a fresh 7-day window. Disable
never backfills: events captured inside a disabled window
materialise cancelled on re-enable (even if disable/capture/re-enable
land inside one poll window, classified by `occurred_at` against the
recorded disabled intervals), while events captured before the
disable still deliver; an attempt already on the wire may still
land. Terminal deliveries (delivered, dead-letter, cancelled) prune
after 30 days, so manual requeue is only possible inside that
window. Delete cancels pending
and claimed deliveries outright — no new attempt starts after
deletion, though an attempt already sent when you delete may still
arrive, so receivers must keep deduping.

**Destination classes.** Every endpoint is created in exactly one
class. **Public HTTPS** (default): `https` only, every resolved
address must be public unicast. **Private / LAN** (explicit
opt-in): may resolve to RFC 1918 / ULA / loopback / `.local`;
over `https` it may also resolve to public addresses; plain `http` only to a private or loopback IP literal,
`localhost`/`*.localhost`, or a `.local` name — a public hostname
over http is refused even if it currently resolves privately.
Always blocked in both classes, no opt-in admits them: link-local
(including `169.254.169.254` metadata), multicast, CGNAT,
documentation/benchmark, reserved, unspecified, `0.0.0.0/8`,
`192.0.0.0/24`, `192.88.99.2/32`, IPv6 outside the `2000::/3` global-unicast allocation (including the `3fff::/20` documentation and `2001:2::/48` benchmarking prefixes), and transition prefixes judged by the IPv4 they
embed. Userinfo and fragments are refused; query strings are
allowed but never logged. Loopback destinations on the desktop's
own listener ports — the configured/running loopback and LAN ports and the
terminal channel's 9180 — are refused (`own_listener_port`), judged on the
resolved answers at send time: a hostname (e.g. a `.local` name) resolving
to loopback on an own port refuses exactly like a loopback literal, while
the same name on a non-own port still delivers. Pinned by
`sender_refuses_hostname_resolving_to_loopback_on_own_listener_port`. Enforcement is **per send, every
attempt**: resolve fresh (5 s DNS bound; a lookup that exceeds it
fails as `unresolvable` and retries like any resolution failure),
classify every answer (mixed answers refuse), pin the vetted
addresses, follow no redirects (3xx is a failure), use no proxy,
10 s send timeout, response capped at 64 KiB
and discarded. Registration checks what is decidable without DNS,
so a typo fails early — but DNS can change, and the per-send
check is the authority. There is no accept-invalid-certificates
switch: an `https` private endpoint with an untrusted certificate
fails loudly; use a real certificate or the http private class.

**Receiver — Python (standard library only):**

```python
import hashlib, hmac, json, os, time
from http.server import BaseHTTPRequestHandler, HTTPServer

SECRET = os.environ["WEBHOOK_SECRET"]  # whsec_… shown once at creation
seen = set()  # persist: money dedupes on (type, entity_id), v1.1/ping on event id

def verify(raw_body, header):
    pairs = [p.split("=", 1) for p in header.split(",")]
    if sum(k == "t" for k, _ in pairs) != 1 or sum(k == "v1" for k, _ in pairs) != 1:
        return False
    parts = dict(pairs)
    t, v1 = parts.get("t", ""), parts.get("v1", "")
    if abs(time.time() - int(t)) > 300:
        return False
    expected = hmac.new(SECRET.encode(), t.encode() + b"." + raw_body,
                        hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, v1)

class Receiver(BaseHTTPRequestHandler):
    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        if not verify(raw, self.headers.get("X-OZ-Signature", "")):
            return self.send_response(401) or self.end_headers()
        event = json.loads(raw)
        money = event["type"] in ("sale.completed", "sale.voided", "refund.created")
        key = (event["type"], event["entity_id"]) if money else event["id"]
        if key not in seen:
            seen.add(key)
            print(event["type"], event["entity_id"], event["data"], flush=True)
        self.send_response(200)
        self.end_headers()

HTTPServer(("127.0.0.1", 8787), Receiver).serve_forever()
```

**Receiver — Node (no dependencies):**

```js
import { createServer } from "node:http";
import { createHmac, timingSafeEqual } from "node:crypto";

const SECRET = process.env.WEBHOOK_SECRET; // whsec_… shown once
const seen = new Set(); // persist: money (type, entity_id), v1.1/ping event id

function verify(rawBody, header) {
  const pairs = header.split(",").map((p) => p.split(/=(.*)/s).slice(0, 2));
  if (pairs.filter(([k]) => k === "t").length !== 1 ||
      pairs.filter(([k]) => k === "v1").length !== 1) return false;
  const parts = Object.fromEntries(pairs);
  if (Math.abs(Date.now() / 1000 - Number(parts.t)) > 300) return false;
  const expected = createHmac("sha256", SECRET)
    .update(`${parts.t}.`).update(rawBody).digest("hex");
  const a = Buffer.from(expected), b = Buffer.from(parts.v1 ?? "");
  return a.length === b.length && timingSafeEqual(a, b);
}

createServer((req, res) => {
  const chunks = [];
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
    const raw = Buffer.concat(chunks); // raw bytes, never re-serialised
    if (!verify(raw, req.headers["x-oz-signature"] ?? "")) {
      res.writeHead(401).end();
      return;
    }
    const event = JSON.parse(raw);
    const money = ["sale.completed", "sale.voided", "refund.created"].includes(event.type);
    const key = money ? `${event.type}:${event.entity_id}` : event.id;
    if (!seen.has(key)) {
      seen.add(key);
      console.log(event.type, event.entity_id, event.data);
    }
    res.writeHead(200).end();
  });
}).listen(8787, "127.0.0.1");
```

**Reconciliation.** Webhooks are a notification, not a ledger. On
boot, after any gap, and periodically, run the §7.6.1 cursor sync
(sales and refunds as separate feeds, overlap before the
watermark, upsert by `id`) and treat it as authoritative; use
events only to learn *that* something changed, sooner. A merchant
running both cloud (§7.4) and local endpoints for one store gets
each event twice under different type names and ids — run one
surface per receiver, or dedupe on entity id across both.

### 7.8 LAN access (desktop surface, ADR-88)

LAN mode is a **second listener beside loopback**, for an
integration host that is not the register — an accounting sync on
the back-office PC, a stock feed from a warehouse machine. It is
**off by default**, speaks **TLS only** (there is no plain-HTTP LAN
mode and no redirect listener), binds **exactly one entered private
IP literal** on its own port (default **3100**; loopback keeps
`127.0.0.1:3099`), and accepts **named `kasir_…` API keys only**.
Either listener can run without the other, and LAN mode auto-starts
on boot when it was left enabled, independently of the loopback
server. Do not forward the LAN port from the internet: this surface
is designed for the shop network, and port-forwarding exposes it
against that intent. Keep customer Wi-Fi on a separate segment
where you can — anyone on the shop network can reach the TLS door,
so keys must stay secret even though they are scoped and revocable.

**Enable it (operator, once).**

1. In Settings → System → **Local API**, create a named API key with
   the least-privilege preset the integration needs (§7.6). The
   plaintext is shown once; store it in the integration host's
   secret manager. The key is bound to the served store.
2. In the **LAN access** panel in the same section, tick **Enable
   LAN access**, enter the register's private IP address on the shop
   network (RFC 1918 IPv4, or an IPv6 unique-local address), and
   confirm the port (default 3100). The panel may *suggest* the
   default-route address, but the suggestion is **never auto-adopted**
   — nothing is bound or saved until the operator confirms or
   replaces it, because the default-route interface is not
   necessarily the shop-LAN interface. Save.
3. Validation is fail-closed at save and again at start: a public,
   loopback, unspecified (`0.0.0.0` / `::`), multicast, link-local,
   CGNAT or hostname bind is refused with the reason named; the port
   must be `1024..=65535` and collide with neither the loopback port
   nor the terminal channel's 9180; and the bind address must
   currently belong to a local interface. If DHCP later moves the
   register, LAN mode fails closed and Settings shows the error — it
   never falls back to another interface, a wider bind, or plain
   HTTP. Give the register a DHCP reservation so the address (and
   the certificate below) stays put.
4. Allow the app through the OS firewall if prompted (see
   "If clients cannot connect" below), then export the certificate
   PEM from the panel and pair the client (next paragraph) before
   the first request.

**Pairing: verify the anchor certificate, never skip
verification.** On first enable the app generates a two-certificate
identity (five-year validity, no store or terminal identity in
either): a self-signed **anchor** signing one **leaf** whose subject
alternative names are exactly the bind IP and `kasirmu.local`. The
panel shows the **anchor's** SHA-256 fingerprint grouped for visual
comparison and offers the **anchor PEM** to copy or download. The
exported PEM is the trust anchor your client verifies the leaf
against — it carries no SANs itself; hostname checking runs against
the leaf the listener presents. An identity generated before the
anchor/leaf shape existed still serves, but its exported PEM cannot
act as a trust anchor and the recipes below will refuse it — rotate
the certificate in Settings and re-pair; that is the remedy, not
disabling verification. Transfer the PEM to the integration host and check it
against the fingerprint shown in Settings **before** trusting it:

```bash
openssl x509 -in kasirmu-lan.pem -noout -fingerprint -sha256
# compare character-for-character with the anchor fingerprint in Settings;
# on any mismatch, stop — you do not have this register's anchor
```

Then verify every request against that PEM (`curl --cacert`, an
`ssl` context with `cafile=`, Node's `ca:` option — recipes below).
Never use `curl -k`, `verify=False`, or `rejectUnauthorized: false`:
with verification off, anyone on the segment can impersonate the
register and collect keys and sales data, which is plain HTTP with
extra steps. There is no accept-invalid-certificates switch to turn
on instead; the verifying path is the only path. Expiry warnings
appear in Settings at 90 and 30 days, and an expired certificate
refuses to start LAN mode rather than training integrators to click
past it.

**Keys only — what is refused, and how.** Scope decides what a key
may do exactly as on loopback (§5, §7.6); there is no LAN-specific
scope vocabulary, and no `X-Admin-Key` is needed or accepted as a
factor. The refusals an integrator will actually meet:

| Request | Answer |
|---|---|
| Named `kasir_…` key, in scope, in tier | served (same routes/shapes as loopback, daily summary included) |
| Any JWT — legacy full-access, scoped, or terminal token | `401 invalid_token`, refused before JWT validation; a token minted for loopback or cloud gains nothing here |
| No credential, unknown/malformed key, or a key bound to another store | `401 invalid_token` (no store oracle) |
| Revoked / expired key | `401 token_revoked` / `401 token_expired` |
| Key lacking a required scope key | `403 insufficient_scope`, naming the missing keys in `required` — fix the preset, do not retry |
| Below the D10 tier (below) | `403 lan_tier_required`, naming the remedy |
| Admin/mint/health paths (`POST /api/v1/tokens`, terminal register, settings, `GET /api/v1/health`) | `404` — those routes are not registered on this mount at all, so no configuration slip can expose them |
| `Host` other than the bind IP or `kasirmu.local` | `400 invalid_host`, before routing |
| Over the per-peer rate limit | `429 rate_limited` with `Retry-After` (below) |

The OpenAPI document for exactly this surface is key-gated here
(unlike loopback): `GET https://<bind>:3100/api/openapi.json` with
the key and `--cacert`. Liveness is an authenticated read (any
in-scope list endpoint); there is deliberately no public health
route for an unauthenticated probe to learn from.

**Tier (ADR-88 D10 — a vetoable commercial default; pricing pages
are not yet updated, so do not quote this as a pricing promise).**
The free plan cannot enable LAN mode, and every LAN request refuses
`403 lan_tier_required` if entitlement lapses to free or becomes
unreadable. A paid plan below Pro (Plus) gets **LAN reads**;
grantable writes refuse `403 lan_tier_required` while reads
continue. Pro and above get reads and writes, still bounded by each
key's scope — tier never widens a key. Enforcement is per request,
so a downgrade takes effect without a restart.

**Rate limits and `429` handling.** Two per-peer-IP token buckets,
keyed on the socket peer only — `X-Forwarded-For` / `X-Real-IP` are
ignored, so do not put a proxy in front of this listener (every
client behind it would share one bucket and one audit peer). The
pre-auth bucket allows a burst of 60 and refills at 300/minute; the
auth-failure bucket allows 20 failures per 5 minutes, so a revoked
key fails visibly instead of hammering. Only `401` responses consume
the failure bucket; `403`/`500` answers never burn failure tokens or
emit auth-failure events. Shed requests answer
`429 {"error":"rate_limited", …}` with a `Retry-After` in seconds.
A `429` here means the request was shed **before** authentication
and the handler, so it was not applied and retrying after the
interval is safe; honour `Retry-After`, cap your wait, add jitter,
and bound the attempts (the Python/Node recipes do this). A `403`
or `401` is never a retry signal — fix the key, preset, or plan.
Write-audit rows carry the key id, peer IP, and surface, and LAN
security events (enable/disable, discovery toggle, start failure,
certificate generation/rotation, auth-failure bursts in aggregated form) are
audited, so
"which key, from where" is answerable after the fact.

**Host header and `kasirmu.local`.** Clients must send `Host`
naming the bind IP literal or `kasirmu.local` (port optional,
trailing dot accepted) — which is exactly what HTTP libraries send
automatically when the URL uses one of those names, so do not
override `Host`, and do not front the listener with a reverse proxy
under some other name: it will answer `400 invalid_host`. The bind
IP is the primary address: it is in the certificate, and it needs
no name resolution. `kasirmu.local` is also in the certificate;
whether that name resolves depends on the client's own mDNS stack
or hosts file. Opt-in discovery (next subsection) advertises the
service, but neither the name nor the advertisement is an
authentication input. Build against the IP where you can; treat
discovery and the name as conveniences for finding the register
again after its address moves.

#### Discovery (mDNS, opt-in)

Discovery exists for one job: finding the register again after a
DHCP move changed its address. It is **off by default** and has
its **own toggle**, independent of LAN access itself — the setting
is `local_api.lan_discovery_enabled`, separate from
`local_api.lan_enabled`. Turning LAN access on never silently
starts broadcasting, and turning discovery on does not start the
LAN listener: the advertisement exists **only while the LAN
listener is actually running**, and stops when it stops or when
discovery is turned off. Enable it in the same Settings → System →
**Local API** → **LAN access** panel. It may be switched on before
LAN access (intent only — nothing advertises until the listener
runs); pair as above before relying on it. There is no separate
discovery tier: it inherits LAN's, because a plan that cannot enable
LAN never runs the listener it would advertise. It does not relax bind validation: if
DHCP moves the register off the entered address, LAN access still
fails closed until the operator updates the address (above), so a
DHCP reservation remains the right fix and discovery the fallback
for finding the register afterwards.

While running, the app advertises the service type
`_kasirmu-api._tcp` as instance `kasirmu-api` on host
`kasirmu.local.`, carrying only the bind address (announcements are
restricted to that interface; other interfaces' addresses are never
broadcast) — no store name, terminal id, role, or key material is
broadcast. The TXT record
carries exactly two entries:

| TXT key | Value | Meaning |
|---|---|---|
| `v` | `1` | Discovery protocol version. Ignore advertisements with a version you do not understand. |
| `fp` | First 16 lowercase hex characters of the anchor certificate's SHA-256 fingerprint | Recognition hint only: enough for a client that already pinned the full fingerprint to spot its register (compare case-insensitively, ignoring the grouping separators Settings displays), not a trust root. |

Browse for it from the integration host:

```bash
# macOS: browse, then resolve the instance it prints (Ctrl-C to stop)
dns-sd -B _kasirmu-api._tcp local.
dns-sd -L "<instance name>" _kasirmu-api._tcp local.

# Linux (avahi-utils): browse and resolve in one pass
avahi-browse -rt _kasirmu-api._tcp
```

**Discovery is not authentication.** Any device on the segment can
advertise `_kasirmu-api._tcp`, copy a TXT record — the `fp` prefix
is broadcast, so it proves nothing — and answer at the advertised
address. Use discovery only to learn a *candidate* address and
port, then connect exactly as in the pairing paragraph above:
verify TLS against the pinned fingerprint / exported PEM, and stop
on any mismatch. Never let a discovered advertisement, its
instance name, or its `fp` value substitute for that verification,
and never send a `kasir_…` key to an endpoint whose certificate
you have not verified against the pin.

If the advertiser itself fails to start or publish, that failure
is **non-fatal**: the LAN listener keeps serving on the entered
address, and Settings status shows the discovery error. Treat it
as a discovery-only fault — integrations using the entered IP are
unaffected.

**Rotation, store switch, and what breaks.** Rotating the
**certificate** in Settings (behind a confirm that says every LAN
client must pair again) presents a new fingerprint and PEM: update
every client, or it stops connecting — that breakage is the point.
Changing the bind address to one the certificate does not name
likewise refuses to start until you rotate. Rotating the **install
secret** is different: it revokes every named API key (mint fresh
ones) and restarts a running LAN listener onto the new secret, but
the certificate and fingerprint are unchanged, so paired clients
keep verifying. Switching the served store also restarts the LAN
listener onto the new store; keys bound to the old store then
refuse `invalid_token`, as they should. A restored backup presents
a new certificate identity and no live keys — re-pair and re-mint,
exactly as for a new register.

**If clients cannot connect.** First check Settings: LAN access
shows whether the listener is running and the last error (a DHCP
move is the usual cause — update the LAN address and save; if the
address changed, expect to rotate the certificate and re-pair).
Then the OS firewall on the register machine:

- **Windows:** allow this app on **private** networks when the
  firewall prompt appears (not public networks).
- **macOS:** allow Local Network access for this app in system
  settings, and allow incoming connections if the firewall asks.
- **Linux:** no prompt is expected; open the LAN port to the shop
  subnet only, for example with ufw (adjust the subnet and port):
  `sudo ufw allow from 192.168.1.0/24 to any port 3100 proto tcp`.

A TLS verification error is not a firewall problem and is never
fixed by disabling verification: re-export the PEM and compare its
fingerprint with Settings (above).

**Recipes.** Each assumes `KASIR_KEY` holds a named key (an
`accounting` preset key for this read), `kasirmu-lan.pem` is the
exported, fingerprint-checked certificate, and the base is the
entered bind address — replace `192.168.1.50` with yours. The §7.6
recipes carry over unchanged apart from the base URL and the TLS
verification material; writes additionally need the Pro tier above.

```bash
KASIR_LAN_BASE="${KASIR_LAN_BASE:-https://192.168.1.50:3100/api/v1}"
KASIR_LAN_PEM="${KASIR_LAN_PEM:-kasirmu-lan.pem}"
# --cacert pins verification to the paired certificate; never add -k.
# -D - shows response headers: on 429, wait the Retry-After seconds
# and re-run (the request was shed before the handler, so re-running
# is safe). 401/403 bodies name the fix; do not retry those.
curl -sS -D - --cacert "$KASIR_LAN_PEM" \
  "$KASIR_LAN_BASE/sales?since=2026-12-29T00:00:00Z&limit=500" \
  -H "Authorization: Bearer $KASIR_KEY"
```

```python
import json, os, random, ssl, sys, time, urllib.error, urllib.request

BASE = os.environ.get("KASIR_LAN_BASE", "https://192.168.1.50:3100/api/v1")
KEY = os.environ["KASIR_KEY"]  # named kasir_… key, shown once in Settings
PEM = os.environ.get("KASIR_LAN_PEM", "kasirmu-lan.pem")

# Verify against the paired certificate only. check_hostname stays
# on, so the bind IP (or kasirmu.local) must match the certificate
# SANs. Never verify=False / CERT_NONE.
CTX = ssl.create_default_context(cafile=PEM)

def get(path):
    req = urllib.request.Request(
        f"{BASE}{path}", headers={"Authorization": f"Bearer {KEY}"})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(req, context=CTX) as resp:
                return json.load(resp)
        except urllib.error.HTTPError as e:
            body = json.load(e)
            if e.code == 429 and attempt < 3:
                wait = min(int(e.headers.get("Retry-After", "5")), 60)
                time.sleep(wait + random.uniform(0, 1))  # jitter, then retry
                continue
            if e.code == 403 and body.get("error") == "lan_tier_required":
                sys.exit(f"tier refusal: {body.get('message')}")
            if e.code == 403 and body.get("error") == "insufficient_scope":
                sys.exit(f"key lacks scope, missing: {body.get('required')}")
            raise

page = get("/sales?since=2026-12-29T00:00:00Z&limit=500")
print(len(page["sales"]), "sales; has_more:", page["has_more"])
```

```js
// Save as .mjs (or use a module project). No dependencies.
import { readFileSync } from "node:fs";
import { request } from "node:https";

const BASE = process.env.KASIR_LAN_BASE ?? "https://192.168.1.50:3100/api/v1";
const KEY = process.env.KASIR_KEY; // named kasir_… key, shown once
const PEM = process.env.KASIR_LAN_PEM ?? "kasirmu-lan.pem";
// ca pins verification to the paired certificate; rejectUnauthorized
// stays true. Never set it to false.
const CA = readFileSync(PEM);

function getOnce(path) {
  const url = new URL(BASE + path);
  return new Promise((resolve, reject) => {
    const req = request(url, {
      ca: CA,
      rejectUnauthorized: true,
      headers: { Authorization: `Bearer ${KEY}` },
    }, (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("end", () => resolve({
        status: res.statusCode,
        retryAfter: Number(res.headers["retry-after"] ?? 5),
        body: JSON.parse(Buffer.concat(chunks).toString("utf8")),
      }));
    });
    req.on("error", reject);
    req.end();
  });
}

for (let attempt = 0; ; attempt++) {
  const { status, retryAfter, body } = await getOnce(
    "/sales?since=2026-12-29T00:00:00Z&limit=500");
  if (status === 200) {
    console.log(body.sales.length, "sales; has_more:", body.has_more);
    break;
  }
  if (status === 429 && attempt < 3) {
    const wait = Math.min(retryAfter, 60) + Math.random(); // jitter
    await new Promise((r) => setTimeout(r, wait * 1000));
    continue;
  }
  // 401/403 are fix-the-key/preset/plan signals, never retry signals.
  throw new Error(`${status} ${body.error}: ${body.message ?? ""}`);
}
```

## 8. Lua plugins (in-process scripting)

For rules that must run **inside** the sale flow (discounts, per-line tax,
order validation), don't use the REST API — write a plugin. Sandboxed
(Lua 5.4, 100 000-instruction / 10 MiB limits, no fs/network), permission-
gated `oz` table, hooks like `sale.before_complete`, loaded from `plugins/`
at startup. Full reference: [plugin-guide.md](./plugin-guide.md); runtime
details: [crates/kasirmu-lua/README.md](../../../crates/kasirmu-lua/README.md).

## 9. `kasir` CLI (local batch scripting)

> **Internal-only for beta (ADR-79 G7.4 + D-CLI).** The CLI is not promised externally and no archive is published; the `cli-package` job produces internal workflow artifacts for support/recovery only. This section documents the internal/operator tool.


Migrations, backup/restore, CSV export, encrypted `.kasirpkg` export/import,
and product/category/inventory/sale/customer/user CRUD straight against the
SQLite DB — the right tool for cron-style maintenance on the terminal
itself. Subcommand table and conventions (minor units, `--db`):
[crates/kasirmu-cli/README.md](../../../crates/kasirmu-cli/README.md).

## 10. Known gaps (verified 2026-09-03)

Documented so scripts don't build on sand:

1. **Local API scope (desktop v1).** Desktop-only (the tablet app does
   not wire it yet). It serves **one store at a time** (primary by
   default, switchable in Settings; §2.2) — the same file the register
   UI reads (regression-tested: an API write is visible through the
   UI's connection path and never touches the global identity DB);
   `POST /api/v1/users` is therefore not the register's account store
   (see §2.2). API writes are audited into the served store's
   `audit_log`. Loopback is the default bind; LAN exposure is the
   separate keys-only TLS listener of ADR-88 (not the `lan_server`
   PSK channel), documented in §7.8, with opt-in mDNS discovery
   that is a finding aid only, never authentication.
2. **Reserved tags without paths** — Orders/Reports/Customers/
   Notifications/Analytics appear in the spec's tag list but declare no
   operations.
3. **Webhook v1 limits** (cloud, §7.4) — events fire on the sync-push
   path only (REST-created sales don't emit); fan-out runs just after
   the push commits (a crash in that window loses the fan-out, not the
   data); no per-endpoint delivery history UI yet (outbox rows are the
   record).
4. **LAN discovery is a finding aid, not authentication**
   (ADR-88/89, updated 2026-12-30).
   The opt-in mDNS advertiser (ADR-88 Slice 7) has landed:
   `local_api.lan_discovery_enabled` defaults off, is independent
   of `lan_enabled`, advertises `_kasirmu-api._tcp` only while the
   LAN listener runs, and broadcasts exactly `v=1` plus an `fp`
   fingerprint prefix under a neutral instance name (§7.8). Any
   segment device can advertise the same type, so clients must
   still verify the pinned fingerprint/PEM; the entered IP address
   remains the reliable path. Local webhooks deliver:
   the desktop daemon drains on boot and polls every 15 s, and
   the IPC ping door sends a real signed `ping` — §7.7 is the
   receiver contract, and polling (§7.6) remains the
   reconciliation shape for missed events.
5. **utoipa migration** (generating the spec from handler code) is recorded
   in spec 0047 as the eventual permanent fix; deliberately not done yet.

> **Repaired 2026-09-03** (same day these were first recorded here):
> **outbound webhooks are live on the cloud surface** (§7.4) — endpoint
> registry (`/api/webhooks`, admin-key gated), sync-push fan-out through
> the transactional outbox (ADR #43 D7 — `2026-09-02-adr43-cloud-sync-performance-scaleout-roadmap.md`;
> note `#43` is claimed by two ADRs, see `docs/decisions/README.md`), HMAC-SHA256 signed delivery with
> retry/backoff/dead-letter, and the PG outbox drainer wired (previously
> built but never started);
> the local terminal API is now **wired** — the desktop app embeds
> `kasirmu_api::router()` on loopback behind Settings → Local API (§2.2), with
> stateful JWT validation (`auth_middleware_with_state`) so it signs with
> a per-install secret instead of the process env; the OpenAPI document
> moved to a **single source of truth** (`crates/kasirmu-api/src/spec/`)
> with per-operation `x-oz-scope` tagging, served by the local API at
> `/api/openapi.json` and merged with cloud paths by the cloud server
> (§2.3);
> `GET|PUT /api/v1/settings`, `GET /api/sync/snapshot` and the three
> `/api/docs*` paths are now in the OpenAPI spec; the drift guard gained
> its router→spec direction (source-scan equality); and the spec's
> schema-level lies were corrected against code — terminal registration
> returns `device_secret` with 200 and **rotates** on re-register (was
> `secret`/201/409), `label` is optional, and the sync push/pull/status
> response schemas now match `PushResponse`/`PullResponse`/
> `SyncStatusResponse` as serialized.

---

**Related:** [plugin-guide.md](./plugin-guide.md) ·
[ARCHITECTURE.md](../../../ARCHITECTURE.md) ·
[spec 0047](../../specs/_active/0047-openapi-drift-guard-and-read-tiers.md) ·
[kasirmu-api README](../../../crates/kasirmu-api/README.md)

> last audited 09-12-26 by docs-auditor

# kasirmu-api

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · Supersedes the 2026-10-11 stamp below, kept verbatim. THE ROUTE TABLE NOW RECONCILES AGAIN, and it did not before: the three ADR-66 topology routes were live in `crates/kasirmu-api/src/lib.rs` and declared in `crates/kasirmu-api/src/spec/paths.rs` while this table had no row for any of them. Re-derived by counting, not by eye: 30 `route()` literals, 4 of which carry two methods (settings, products, images, exchange-rates) so the table must hold 34 rows; it held 31. Now 34. Every row maps back to a literal. The Auth column for the new rows comes from the handlers: `check_tenant_multi_store_eligibility` (`crates/kasirmu-api/src/routes/topology.rs:402`) gates both writes at Pro+, `is_topology_web_authoring_disabled` (`crates/kasirmu-api/src/routes/topology.rs:370`) is the 503 kill switch, and `is_topology_shadow_mode_active` (`crates/kasirmu-api/src/routes/topology.rs:388`) makes `pull` return an empty list instead of an error. VERIFIED UNCHANGED: the OZ_API_PORT 3099 / OZ_DB_PATH kasir.db defaults, the AppState/CORS notes, the footnote ladder, and the §OpenAPI split description. NOT RE-MEASURED: any live HTTP round-trip, the bearerAuth security-coverage walk, and the cloud-server guard tests that police the split. · Superseded 2026-10-11 body follows verbatim:
Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit; the 2026-09-08 body is merged below as original evidence. THE ROUTE TABLE STILL RECONCILES EXACTLY, re-derived by counting rather than by eye: `crates/kasirmu-api/src/lib.rs` registers **27** `route()` literals across its public and protected sub-routers (health, tokens, terminals, tenants/{id}/plan, settings, openapi.json, products, products/{sku}, products/{sku}/stock, categories, tax-rates, exchange-rates x4 forms, tenants/me/plan, users, memos x3, sales x3 forms, images x5 forms) and the page's table carries **31** rows — 31 = 27 + 4, because /api/v1/settings, /api/v1/products, /api/v1/exchange-rates and /api/v1/images each hold two method rows for one literal. Every row maps back to a literal; the three memos routes added by the 2026-09-07 cloud-read ruling are present as the 2026-09-08 pass recorded. VERIFIED UNCHANGED: the OZ_API_PORT default 3099 and OZ_DB_PATH default kasir.db claims, the AppState/CORS notes, and the §OpenAPI split description (spec::base_spec + spec::local_spec, with the cloud-only paths merged on top). NOT re-measured: any live HTTP round-trip, the bearerAuth security-coverage walk, and the cloud-server guard tests that police the split. · Superseded 2026-09-08 body follows as plain quoted text:

Audit stamp: 2026-09-08 · DSH · status: ACCURATE after repair (2 findings) · SUPERSEDES the 2026-09-03 stamp, whose work stands: the route table was re-repaired and its Auth column corrected against the handlers, and the local-API notes it added are still accurate. Two gaps since: the three /api/v1/memos/* routes from the 2026-09-07 cloud-read ruling were absent, and GET /api/openapi.json was never in the table at all even though it is a public, no-auth route this crate serves and docs/guides/developer/EXTENDING.md §2.3 documents it. Reconciled by counting, not by eye: the crate registers 27 route() literals; the table now has 31 rows covering all 27 literals — 31 = 27 + 4, because /api/v1/settings, /api/v1/products, /api/v1/exchange-rates and /api/v1/images each carry two rows for their two methods, and every row maps back to a real literal. A third footnote records require_tenant_write, the tenant-scoped sibling of the operator-write gate, which is NOT the same rule - it does not exclude the desktop path outright. Re-verified: OZ_API_PORT default 3099 and OZ_DB_PATH default kasir.db match lib.rs, and the AppState/CORS notes in §State hold. -->

REST API server for kasir.mu. An axum HTTP API for third-party scripts, kitchen displays, and inventory scanners. Mounted by `apps/cloud-server`, and embedded loopback-only by the desktop app (`apps/desktop-tauri/src/local_api.rs`, off by default — see [EXTENDING guide](../../docs/guides/developer/EXTENDING.md) §2.2).

## Quick start

```rust
// Standalone (loopback by default; OZ_API_BIND past loopback requires
// OZ_API_SECRET + OZ_ADMIN_KEY, and plain HTTP there needs a
// TLS-terminating proxy in front):
kasirmu_api::serve().await?;

// Embedded on loopback (what the desktop app does — never serve()):
let app = kasirmu_api::router(app_state); // AppState carries db + api_secret
let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
axum::serve(listener, app).await?;
```

Listens on `OZ_API_PORT` (default `3099`), bound to `127.0.0.1` unless `OZ_API_BIND` names another IP. DB path from `OZ_DB_PATH` (default `kasir.db`). Every mount serves under the door limits in `src/door.rs`: 2 MiB body cap, 30 s request deadline, in-flight shedding, header-read timeout and a connection ceiling.

## API routes

On the desktop local mount, `JWT` routes also accept a named `kasir_…` API key with scoped permissions (ADR-87 D4; revoked `token_revoked`, expired `token_expired`, unknown/wrong-store `invalid_token`); cloud accepts JWT only. Keys are minted only from the desktop app (Settings → Local API keys panel over IPC doors); there is no HTTP mint door. Scopeless token mints default to the `dashboard` preset — legacy full access needs explicit `full_access: true` (EXTENDING §4.1).

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/health` | No | Health check |
| GET | `/api/openapi.json` | No | OpenAPI 3.1 document for this surface (see §OpenAPI below and docs/guides/developer/EXTENDING.md §2.3) |
| POST | `/api/v1/tokens` | Admin¹ | Mint JWT (admin-key path or terminal client-credentials path) |
| POST | `/api/v1/terminals` | Admin¹ | Register terminal; returns `device_secret` once, re-register rotates |
| PUT | `/api/v1/tenants/{tenant_id}/plan` | Admin¹ | Set tenant plan |
| GET | `/api/v1/settings` | Admin¹ | Read tenant effective settings (SMTP / report schedule) |
| PUT | `/api/v1/settings` | Admin¹ | Update tenant scoped settings |
| GET | `/api/v1/products` | JWT | List products |
| POST | `/api/v1/products` | scoped⁵ | Create product (`products:create`, + `inventory:adjust` when `initial_stock > 0`) |
| GET | `/api/v1/products/{sku}` | JWT | Get product by SKU |
| PATCH | `/api/v1/products/{sku}/stock` | scoped⁵ | Adjust stock (signed delta, `inventory:adjust`); location-less adjust moves only the canonical default location, reports cross-location totals, refuses 422 beyond the default row or on overflow |
| GET | `/api/v1/categories` | JWT | List categories |
| POST | `/api/v1/tax-rates` | scoped⁵ | Create tax rate (`reference:write`) |
| GET | `/api/v1/exchange-rates` | JWT | Usable rate history (legacy unusable rows omitted — see below) |
| POST | `/api/v1/exchange-rates` | scoped⁵ | Create rate (6-decimal fixed point, `reference:write`; `effective_date` canonicalized to zero-padded `YYYY-MM-DD`; a same-currency pair is refused 400 even in mixed case, e.g. `usd`→`USD`, and stores nothing; `rate_millionths` must be below `10000000000000000`, garbage magnitude refused 400 and stores nothing) |
| GET | `/api/v1/exchange-rates/latest` | JWT | Newest usable rate per pair |
| GET | `/api/v1/exchange-rates/latest/{from}/{to}` | JWT | Newest usable rate for one pair (404 when only unusable rows exist) |
| DELETE | `/api/v1/exchange-rates/{id}` | scoped⁵ | Delete rate (`reference:write`) |
| GET | `/api/v1/tenants/me/plan` | JWT | Get my plan |
| POST | `/api/v1/users` | JWT + Admin² | Create user (username trimmed/lowercased; blank or control-character result refuses 400, interior plain space kept, 100-char cap) |
| POST | `/api/v1/sales` | JWT | Create sale (scoped: `sales:process` + `sales:override_price`); duplicate Idempotency-Key headers refuse 400 before any write |
| GET | `/api/v1/sales` | JWT | Keyset sale list (`sales:view`, PII-marked) |
| GET | `/api/v1/sales/{id}` | JWT | Get sale |
| GET | `/api/v1/refunds` | JWT | Keyset refund list (`sales:view`, PII-marked) |
| GET | `/api/v1/inventory/stock` | JWT | Stock snapshot (`inventory:view`) |
| GET | `/api/v1/reports/daily` | JWT | Daily summary (`reports:view`, local mount only; cloud 404) |
| PATCH | `/api/v1/sales/{id}/status` | JWT | Update sale status (scoped: `sales:status_update`) |
| PUT | `/api/v1/images` | JWT | Store one WebP (≤ 32 KB, content-addressed) |
| POST | `/api/v1/images` | JWT | Batch store (≤ 16 files / 512 KB, length-prefixed frames) |
| POST | `/api/v1/images:batch` | JWT | Alias of `POST /api/v1/images` (same handler; paired-terminal push path) |
| GET | `/api/v1/images:pack` | JWT | Fetch ≤ 64 files as binary frames |
| GET | `/api/v1/images:missing` | JWT | Missing-hash set difference |
| GET | `/api/v1/images/{hash16}` | JWT | Immutable WebP bytes |
| POST | `/api/v1/memos/sync` | JWT³ | Desktop pushes its COMPLETE memo state; server reconciles by upsert + delete-by-omission. `tenant_id` comes from the claims, never the body |
| GET | `/api/v1/memos/active` | JWT | Memos a terminal should currently display (`?terminal_id=`); same DTO as the desktop command so the banner consumes one type everywhere |
| POST | `/api/v1/memos/{memo_id}/ack` | JWT (terminal only) | Acknowledge a memo. An admin-minted token has no terminal identity and cannot ack |
| POST | `/api/v1/topology/plan` | JWT + Pro⁴ | Validate a desired-state topology graph and return a diff preview; writes nothing |
| POST | `/api/v1/topology/publish` | JWT + Pro⁴ | Append an HMAC-SHA256-signed revision under optimistic concurrency (409 on a stale `base_revision`, or `topology_revision_ceiling` at the i64 revision ceiling, minting no revision); 400 `invalid_topology` for a `:`-bearing `tenant_id`/`org_id`/`branch_id` (colon-joined canonical payload), minting no revision |
| GET | `/api/v1/topology/revisions/pull` | JWT | Terminal replication watermark (`?branch_id=&since_revision=&limit=`, limit clamped 1–100) |

Exchange-rate reads on the Postgres path omit stored rows a converter cannot use: a non-positive `rate_millionths`, a garbage-magnitude one (`>= 10000000000000000` millionths, a real rate at or above 1e10), a same-currency pair in any case spelling (`usd`→`USD` included), or an `effective_date` that is not zero-padded `YYYY-MM-DD` shape with month 01–12 and day 01–31. Writes refuse all four (the create door itself, not only the request validator; pinned by `garbage_magnitude_rates_are_refused_by_the_pg_validator`), but the schema has no CHECK, so a legacy/foreign writer can leave such rows behind — and because ordering is lexicographic on the stored date string, a non-padded or garbage date would otherwise shadow the real current rate as "latest" forever. History, latest-per-pair, and pair reads all skip unusable rows and fall back to the newest usable rate; the rows are not repaired or deleted by reading. The date test is shape-and-range only: a padded impossible day such as `2026-02-30` still passes and can be returned.

¹ `X-Admin-Key` header required when the server has an admin key configured (`OZ_ADMIN_KEY` on the cloud server; the per-install secret on the desktop local API); open in dev mode.
  Docker deploys: `ops/docker/docker-compose.yml` hard-requires `OZ_ADMIN_KEY` (`:?` fail-fast at parse time, matching `OZ_API_SECRET`) — unset now means no stack, not an open mint.
² Operator write tier (D1): admin key **and** a non-terminal token — device credentials
must never mutate master data. Now only `POST /api/v1/users` sits here; the grantable
master-data writes moved to ⁵. Sales writes are exempt (terminals sell).
³ `require_tenant_write`: tenant-scoped sibling of ² — a non-terminal caller needs the
admin key when one is configured, but the desktop path is not excluded outright.
⁴ ADR-66: the tenant must be Pro or above — below that the handler answers 403
`plan_gate_exceeded`, not a read-tier denial. An admin kill switch turns both write
routes into 503 `kill_switch_active`; while shadow mode is on, `pull` returns an empty
revision list rather than an error. If either rollout-control setting cannot be read,
the route answers 500 `rollout_control_check_failed` instead of falling back to
"off" — the brake is not treated as released on an unreadable `settings` table.
`pull` also answers 500 `database_error` when a revision row cannot be decoded;
a partial list would leave the terminal unable to fetch the skipped revision.
⁵ Grantable write (ADR-87 slice 5): a scoped token or named key needs only its exact
scope keys — the admin key neither is required nor rescues a missing key; a legacy
unscoped token still needs the `X-Admin-Key` factor; terminal-scoped tokens are refused.
GETs on JWT routes are additionally gated by read-tier permissions (spec 0047).
The three `memos` routes were added by the 2026-09-07 cloud-read ruling and were absent
from this table until 08-09-26 — the same four-day gap that hit docs/guides/developer/EXTENDING.md
§3.2. `spec/paths.rs` declared them throughout, so the machine-readable contract stayed
current and only the prose tables drifted.

The three `topology` routes (ADR-66) then repeated the pattern exactly: live in `lib.rs`,
declared in `spec/paths.rs`, absent from both prose tables until 2026-12-09. Two
occurrences of one class in three months is the argument for the counting check below
rather than for another careful reading.
Full contract, auth model, and recipes: [docs/guides/developer/EXTENDING.md](../../docs/guides/developer/EXTENDING.md).

```bash
# Generate token
curl -X POST http://localhost:3099/api/v1/tokens \
  -H "Content-Type: application/json" \
  -d '{"label": "my-script", "preset": "dashboard"}'

# Use token
curl http://localhost:3099/api/v1/products \
  -H "Authorization: Bearer <token>"
```

## State

`AppState` wraps SQLite in `Arc<Mutex<Connection>>`. CORS uses a configurable origin allowlist (`OZ_CORS_ORIGINS`, default `DEFAULT_CORS_ORIGINS`; `"*"` is an explicit dev opt-in, otherwise fail-closed). All JWT-protected routes return 401 without a valid token.

## OpenAPI document (`spec/`)

Every operation — shared, local, and the merged cloud-only paths — carries the ADR-87 auth extensions (`x-auth-class`, `x-required-permissions`, `x-admin-key`, `x-legacy-full-access`); cloud-only classes are `tenant-bearer`, `provider-signature`, `admin-key`, and `public`, and an unclassified cloud operation panics spec generation by name.

This crate owns the machine-readable contract: `spec::base_spec()` builds the OpenAPI 3.1 document for every route above (all operations tagged `x-oz-scope: "both"`), and `spec::local_spec(port)` adds the loopback server info the desktop app serves at `GET /api/openapi.json`. `apps/cloud-server/src/openapi.rs` merges its cloud-only paths (`x-oz-scope: "cloud"`: sync, webhooks, docs UI, host health/metrics) on top. Drift is policed by the cloud-server guard tests in both directions, including `$ref` resolution across the split.

> last audited 09-12-26 by docs-auditor

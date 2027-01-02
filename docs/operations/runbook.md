<!-- Audited — full stamp history: docs/records/audits/operations-runbook-audit-stamps.md -->

# Operations Runbook — kasir.mu (unified Northflank deployment)

<!-- Superseded audit marker (2026-09-08 · DSH, body kept verbatim) · DSH · status: ACCURATE after repair (4 findings) · SUPERSEDES the 2026-08-31 stamp, which was honest when written — "ACCURATE (0 findings)", verified against HEAD that apps/unified/healthcheck.sh and docs/records/audits/2026-08/2026-08-15-unify-auth-and-sync.md exist and that the sync-path claims held. It was overtaken by events, and that is the finding: 23c963303 retired ten workflows to .bak on 2026-09-02, two days later, and swept none of the operational docs that named them. · REPAIRED: (1) §8.5 headline claimed "Merges to main now auto-deploy" via deploy.yml — that file is .bak, and its successor northflank-deploy sits in dev-ci.yml, whose on: block has only pull_request + workflow_dispatch, so the job's own push-branch condition is unreachable dead logic (flagged, not fixed: adding push: branches: [main] reinstates automatic production deploys, and that job omits release-readiness from its needs). Deploys are manual-only via Run workflow. (2) The §8 summary table repeated the same false trigger. (3) §8.5 recommended deploy.yml as "the preferred, auditable path" over Northflank native git triggers — the recommended path is gone, leaving the discouraged one as the only automatic option. (4) §9 claimed the website deploys via website.yml → npx wrangler deploy — zero wrangler references exist in any live workflow, and dev-ci.yml#website stops at Build; the deploy is npm run deploy from website/, by hand. · CODE FINDINGS FLAGGED, NOT PATCHED: the dead push branch above, and website/package.json:17 ("deploy": "bash ../scripts/release/wrangler-deploy.sh") — the only npm script in the repo invoking bare bash, which AGENTS.md records as resolving to WSL on this platform where it hangs until killed or runs Linux node against Windows-built node_modules. AGENTS.md's own env-var section recommends that command while its own Windows section says bare bash hangs: two correct documents, one contradiction, neither wrong when written. · REV 2 (09-09-26, docs-auditor, CI-claim pass) — status: ACCURATE AFTER REPAIR (4 findings) + 3 more stale-CI instructions fixed in the same section, all of them leftovers of the same retirement. Repaired: §9.2 named the PR `check` job and the `deploy` job (both only in `website.yml.bak:71`/`:144`) and §9.5 told the reader to treat a red `deploy` job as an incident (`.github/workflows/website.yml.bak` is inert since `23c963303`, 2026-09-02) — §9.2 now states plainly that nothing deploys the website and that a rejected token no longer has any CI surface at all, and §9.5 pages on the live-site probe instead. Also dead: §9.3 probe #1 (`gh run list --workflow "Website Deploy"` lists no runs — the empty list is the missing workflow, not health), the §9.3 note claiming the fail-fast credential step runs as the deploy job's first step (`website.yml.bak:155`, retired with it), §9.4 step 4's "re-run the last failed run / push a trivial change" (no run exists, and `dev-ci.yml` has no push trigger; `dev-ci.yml:137-163` builds the site and stops), and §9.1/§9.4's "put it in the GitHub secret store" (`git grep -l CLOUDFLARE_API_TOKEN -- .github/workflows` → `website.yml.bak` only; the live consumer is `scripts/release/wrangler-deploy.sh:42` reading the environment). Verified from the files: live workflows are `dev-ci.yml` + `release.yml` only; `dev-ci.yml` `on:` is `pull_request: branches: [main]` + `workflow_dispatch` with no `push:` and no `schedule:`; `static-gates` has 28 named steps. Nothing weakened: every open recommendation in §9.5 stays open and is now explicitly unbuilt. · STILL TRUE, re-checked not assumed: backup-pb.sh and litestream.yml are server-side artifacts the operator creates under /opt/oz, not repo files, so their absence from the tree is correct and my sweep's flags against them are false positives. · WHY THIS SLIPPED THE NET: verify-ci-docs-drift.py polices ci-pipeline.md, releases/checklist.md and the pre-commit hook — not this runbook. A workflow retirement updates the checked page and leaves the unchecked one naming the dead file. -->

One Northflank service, one Docker image. Two functions behind one caddy
reverse proxy (single public port):

| Function | Process | Internal port | Data |
|----------|---------|---------------|------|
| Auth (license) | PocketBase + Go hooks | 8080 | PocketBase SQLite (`pb_data/data.db`) |
| Sync (cloud) | Rust axum | 3099 | Postgres (managed addon) |

This runbook covers the §11 reliability contract of `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md`:
Postgres PITR, PocketBase backup, restore drills, and alerting on retention
flatline, queue depth, webhook 5xx, and token-mint rate. It also documents the
metrics that make each incident observable.

---

## 1. Monitoring Surfaces

### `GET /health` (public, no auth)

JSON — the aggregate healthcheck target. `status` is `"ok"` when the DB ping
succeeds, `"degraded"` otherwise:

```json
{
  "status": "ok",
  "sync_queue_depth": 0,
  "db_latency_us": 1200,
  "last_sync_at": "...",
  "db": "postgres",
  "db_connected": true,
  "rls_posture": "enforced"
}
```

`sync_queue_depth` is a **JSON field, not a Prometheus gauge** — alert on it by
polling `/health` (see §5). The field that tells you which backend the server is on
(`sqlite` during the cutover window, `postgres` after) is **`db`** — *not* `db_kind`,
which this page named until 2026-10-11 and which no response carries. The struct
field is `db` (`apps/cloud-server/src/main.rs:699`, the `uptime_seconds` sibling); the two are easy to conflate
because the *local variable* that feeds it is called `db_kind` (`:858`), and the
variable name is not the wire name. `rls_posture` and `db_connected` ride in the
same response and are the fields to read for isolation and reachability.

`master_key_posture` is the boot-resolved state of `KASIRMU_MASTER_KEY` (legacy
alias `OZ_MASTER_KEY`): `"valid"`, `"absent"`, or `"malformed"`. A malformed key — and the all-zero
key (64 zeros, publicly known material, `MasterKeyError::KnownZero`) —
refuses the boot and clears `posture_ok` (ADR-83) — the distinction
`portable_derivation_uses_master_key` cannot make, since it is false for both.

### `GET /metrics` (Prometheus text, admin-key gated)

Since the M4 hardening (`eabf2e6e3`) an open scrape is no longer possible: the
request must send the server's admin key as `X-Admin-Key`, and an unauthenticated
request gets `401` with an empty body — missing and wrong credentials are
deliberately indistinguishable. With no admin key configured the endpoint fails
closed; the `OZ_ALLOW_OPEN_MINT` dev waiver does **not** publish it. The metrics
are host-wide and carry no tenant label.

The credential belongs in the **external Prometheus scrape configuration**, not
in this repository: `apps/unified/Caddyfile`'s `handle /metrics` only
reverse-proxies to `localhost:3099` and adds no auth of its own. Whatever
scrapes the deployment must attach the header there:

```yaml
# Prometheus 3.x — the scrape config is not tracked in this repo.
scrape_configs:
  - job_name: kasirmu-cloud
    metrics_path: /metrics
    static_configs: [{ targets: ["https://<deployment-host>"] }]
    http_headers:
      X-Admin-Key:
        values: ["<OZ_ADMIN_KEY>"]
```

All counters below are rendered here. `GET /api/sync/status` (JWT-authed) is
the per-tenant view: health, version, the tenant's pending queue depth, and
the tiered heartbeat interval.

### `apps/unified/healthcheck.sh` (container healthcheck)

Checks **both** processes, DB connectivity, and pending queue depth — not just
"port is open". A failing healthcheck is what the orchestrator uses to restart
or drain the container.

---

## 2. Metrics Reference

| Metric | Type | Meaning |
|--------|------|---------|
| `health_checks_total` / `health_check_failures_total` | counter | Health endpoint hits / DB-ping failures. A rising failure count = DB unreachable. |
| `health_db_latency_micros` | histogram | DB ping latency. |
| `sync_pushes_total{outcome}` | counter | Pushed items, by `accepted` / `conflict` / `rejected`. |
| `sync_anchor_expired_total` | counter | 410 `anchor_expired` responses (client `since` older than the pruned window, or a garbage, pre-2000, or more-than-300-seconds-future pull anchor/cursor — a recoverable re-anchor, not an empty page that silently skips the stream). |
| `sync_pull_row_decode_failures_total` | counter | Rows that failed to decode during pull — **schema drift between server and store**. Any increase is a bug, not noise (SYNC-10). |
| `sync_push_duration_ms` / `sync_pull_duration_ms` / `sync_batch_size_bytes` | histogram | Sync latency + payload size. |
| `db_connection_contention_seconds{handler}` | histogram | DB lock acquisition time per handler. High p99 = pool starvation. |
| `prune_queue_deleted_total` | counter | `offline_queue` rows deleted by the hourly prune (90-day horizon). |
| `prune_sent_reports_deleted_total` | counter | `sent_reports` dedup claims deleted by the same prune. |
| `rate_limit_429_total{limiter="sync"}` | counter | 429s from the per-tenant sync limiters (push 100/min, pull 300/min, snapshot 50/min, status 300/min). |
| `rate_limit_429_total{limiter="token"}` | counter | 429s from the token-mint limiter (30/min per client IP). Sustained growth = brute force or a broken client. |
| `webhook_5xx_total` | counter | 5xx from the Stripe/Square webhook handlers. Any increase means real payment events are failing server-side and payment/plan state may be stale. |

The license server (Go) exposes no Prometheus metrics; its rate limiter is the
persisted 5/IP/hr bucket for activate/renew/status, observable only through
HTTP 429s in its access logs.

---

## 3. Incident Response

### 3.1 DB connection failure

- **Symptom:** `/health` → `"status": "degraded"`; `health_check_failures_total` increments; cloud-server logs DB errors.
- **Action:** Check the Postgres addon status on Northflank (the managed DB, not the container). Verify `DATABASE_URL` and that the app connects as the post-cutover role (§6.3). Check pool exhaustion (`db_connection_contention_seconds` p99 high, `OZ_DB_POOL_SIZE` too low).
- **Escalation:** > 2 min → on-call. Postgres itself unreachable → follow the addon's failover procedure; the sync function degrades (POS keeps working offline — the offline queue absorbs the outage by design).

### 3.2 Sync queue backlog

- **Symptom:** `sync_queue_depth` (from `/health`) stays elevated; pull latency (`sync_pull_duration_ms`) climbs.
- **Action:** Identify the tenant(s) via the sync API logs / `rate_limit_429_total{limiter="sync"}`. A small queue is normal (offline POS devices flush on reconnect); a *growing* queue with no 429s means pushes are failing server-side — check webhook `finalize_sale` path and DB writes.
- **Escalation:** `sync_queue_depth > 500` for 10 min → page on-call.

### 3.3 Webhook 5xx (payments)

- **Symptom:** `webhook_5xx_total` increases.
- **Action:** Webhooks are the payment-authenticity boundary — a 5xx means Stripe/Square events failed server-side. Check `STRIPE_WEBHOOK_SECRET` / `SQUARE_WEBHOOK_SIGNATURE_KEY` and `SQUARE_WEBHOOK_URL` first (a blank `SQUARE_WEBHOOK_URL` counts as unset and answers 500 not-configured; padded values are trimmed) (a misconfigured secret is the most common cause), then DB errors. Stripe redelivers with backoff, so the damage self-heals once the root cause is fixed. A `gateway reference … matches multiple sales` 500 is neither: two distinct sales (possibly two tenants) carry payment rows naming one gateway payment, and the handler refuses to finalise either. Remove or correct the duplicate `payments` row; the event was not recorded, so the provider's redelivery then finalizes the real sale.
- **Escalation:** any sustained increase over 15 min → on-call (payment/plan state may be stale).

### 3.4 Token-mint brute force

- **Symptom:** `rate_limit_429_total{limiter="token"}` increases (minting is rare in normal operation — once per terminal boot or JWT expiry).
- **Action:** A 429 cluster on `token` means someone is hammering `POST /api/v1/tokens` (admin key or client credentials). Check the mint logs for the client IP, verify no leaked `OZ_ADMIN_KEY`/`OZ_API_SECRET`, rotate secrets if there is any doubt.
- **Escalation:** sustained 429s for 15 min → on-call; block the offending IP at the proxy.

### 3.5 Tenant hammering sync

- **Symptom:** `rate_limit_429_total{limiter="sync"}` sustained (per-tenant limiters: push 100/min, pull 300/min, snapshot 50/min, status 300/min).
- **Action:** A tenant in a 429 loop is a buggy client or misconfiguration, not an attack. Identify the tenant from logs; check its `client_id`/`client_secret` and the JWT expiry/re-mint path. The limiter already protects the DB — no emergency action needed beyond contacting the tenant.
- **Escalation:** if one tenant's traffic degrades the shared Postgres pool, disable that tenant's sync temporarily (the offline queue absorbs it).

### 3.6 Retention flatline

- **Symptom:** `prune_queue_deleted_total` **and** `prune_sent_reports_deleted_total` stay flat while the queue has rows older than 90 days.
- **Action:** The hourly prune (`start_prune_loop_pg`) deletes `offline_queue` rows > 90 days in 500-row batches plus `sent_reports` claims at the same horizon. A flatline with old rows present means the loop died — check the cloud-server logs for the prune task, then restart the server (supervisord restarts it).
- **Escalation:** flatline for 7 days with old rows present → on-call; unbounded `offline_queue` growth is a disk + pull-latency risk.

### 3.7 Pull decode failures (schema drift)

- **Symptom:** `sync_pull_row_decode_failures_total` increases.
- **Action:** This is a **code bug**, not an ops issue — the server and the row decoder disagree on the `offline_queue` schema. Clients receive 5xx, not silently truncated pages. Revert the offending deploy.
- **Escalation:** any increase → on-call (every client pull fails).

### 3.8 High error rate

- **Symptom:** `webhook_5xx_total` + `health_check_failures_total` climbing, sync latency degraded.
- **Action:** Check the latest deploy for regressions; verify external dependencies (payment gateway, license server, Postgres addon).
- **Escalation:** roll back the last deploy if error rate doesn't recover in 5 min (the image is one deployable unit — rolling back restores both functions together).

### 3.9 RLS fail-closed surprise (queries return 0 rows)

- **Symptom:** sync/REST handlers return empty results or rejected writes for data that exists; not a crash.
- **Cause:** RLS is **enforced** post-cutover (§6.3). Every tenant-touching query must run inside a transaction whose first statement is `SET LOCAL oz.tenant_id = '<tenant>'` (the sync data layer does this automatically in `apps/cloud-server/src/sync_store.rs`). A zero-rows result means the GUC was not set — a missed tenant scope is failing closed *by design*.
- **Action:** Check the handler actually went through the tenant-scoped sync layer rather than a raw connection. Do **not** "fix" it by disabling RLS.
- **Escalation:** if a legitimate path is broken, revert that path's code change.

---

## 4. Backup & Restore

### 4.1 Postgres (managed addon) — PITR

The sync DB is the only data that scales and the only one that must never lose
a committed write. Rely on the managed addon's backup service, **not** on the
container:

- **Enable** the addon's automated backups (daily full snapshot) and **PITR**
  (WAL archiving). Keep ≥ 7 days of PITR window so a logical corruption can be
  rewound past its introduction.
- **Verify** the backup job runs on schedule (Northflank dashboard) and that
  the storage target is outside the app's own volume.
- **RPO ≤ 5 min** (PITR replay of WAL), **RTO ≤ 1 h** (restore to a new addon
  instance + repoint `DATABASE_URL`).

**Restore drill (monthly):** restore the latest snapshot + PITR replay to a
throwaway addon instance, run the verification query set (§4.4), then delete
the throwaway. A drill that has never been executed is not a backup strategy.

### 4.2 PocketBase SQLite (auth)

Low-traffic, but irreplaceable: `tenants`, `license_keys`, `subscriptions`,
`tenant_machines`. Two acceptable strategies per `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md`:

**Option A — litestream (continuous, recommended):** replicate
`/data/pb_data/data.db` to object storage continuously. Minimal config:

```yaml
# litestream.yml
dbs:
  - path: /data/pb_data/data.db
    replicas:
      - url: s3://<bucket>/pb-data
        retention: 72h
```

**Option B — nightly `VACUUM INTO` + off-machine copy (simpler):** `VACUUM
INTO` produces a consistent, compacted snapshot that is safe to take while
PocketBase is running:

```bash
# cron — every night 02:00
0 2 * * * bash /opt/oz/backup-pb.sh
```

```bash
# /opt/oz/backup-pb.sh
set -euo pipefail
SNAP="/backups/pb-data-$(date +%Y%m%d-%H%M%S).db"
sqlite3 /data/pb_data/data.db "VACUUM INTO '$SNAP'"
gzip -f "$SNAP"                                   # then ship to S3/GCS
find /backups -name 'pb-data-*.db.gz' -mtime +30 -delete
```

The generic `scripts/db/backup-db.sh` also works against any SQLite file
(integrity check → consistent `.backup` → gzip → retention): `bash
scripts/db/backup-db.sh /data/pb_data/data.db` with `BACKUP_DIR=/backups`.

**RPO ≤ 24 h** (nightly) or **≤ 5 min** (litestream), **RTO ≤ 1 h**.

### 4.3 Desktop POS SQLite (per-install)

Each POS keeps its own local SQLite store. The shipped scripts handle it:

- Backup: `bash scripts/db/backup-db.sh [db-path]` (integrity check, consistent
  `.backup`, gzip, 30-day retention; `BACKUP_DIR`/`RETENTION_DAYS` env).
- Restore: `bash scripts/db/restore-db.sh <backup-file> [db-path]` (verifies the
  backup, snapshots the current DB as `.pre-restore`, replaces, drops stale
  `-wal`/`-shm` sidecars, final smoke query).

### 4.4 Restore drill checklist (quarterly — both databases)

1. **Postgres:** restore the newest snapshot + WAL to a throwaway addon;
   verify with `SELECT count(*) FROM offline_queue; SELECT count(*) FROM
   sales;` and a tenant-scoped spot check (`SELECT ... WHERE tenant_id =
   '<tenant>'` with `SET LOCAL oz.tenant_id`); confirm row counts match the
   production addon's `pg_stat_user_tables`.
2. **PocketBase:** restore the newest backup into a scratch PocketBase;
   verify `tenants`, `license_keys`, `subscriptions`, `tenant_machines` row
   counts and that a sample `api_key_lookup` still resolves (hash lookup is
   data — a truncation shows up as a failed lookup).
3. **Time the drill.** RTO is "restore + verify + repoint" end-to-end; if it
   exceeds the target, fix the process before you need it.
4. **Record** the drill result (date, RTO observed, any deviation).

---

## 5. Alerting

Rules below assume a Prometheus scraping `/metrics` on the cloud server and a
`/health` poller for queue depth (JSON, not a gauge — poll with curl + jq on a
cron, or a json_exporter scrape).

| Alert | Expression | For | Severity |
|-------|-----------|-----|----------|
| Retention flatline | `increase(prune_queue_deleted_total[7d]) == 0` **and** `increase(prune_sent_reports_deleted_total[7d]) == 0` | 7d | warning (prune loop dead; verify old rows actually exist first) |
| Queue depth growing | `/health` → `sync_queue_depth > 100` | 5 min | warning |
| Queue depth critical | `/health` → `sync_queue_depth > 500` | 10 min | page |
| Webhook 5xx | `increase(webhook_5xx_total[15m]) > 0` | 15 min | warning (payment events failing server-side) |
| Token-mint brute force | `increase(rate_limit_429_total{limiter="token"}[15m]) > 0` | 15 min | warning (minting is rare; 429s = attacker or broken client) |
| Sync tenant abuse | `increase(rate_limit_429_total{limiter="sync"}[5m]) > 0` | 5 min | info → warning if sustained |
| Health degraded | `increase(health_check_failures_total[5m]) > 0` | 5 min | page |
| Pull decode failures | `increase(sync_pull_row_decode_failures_total[1h]) > 0` | 1 h | page (schema drift — every client pull fails) |
| DB contention | p99 `db_connection_contention_seconds` > 1 s | 10 min | warning (pool starvation → raise `OZ_DB_POOL_SIZE` or add capacity) |

License-server 429s (5/IP/hr activate/renew/status) have no metric — alert
from access-log error counts (e.g. Prometheus mtail / Loki) if the auth
function comes under attack.

---

## 6. Deployment & Lifecycle

### 6.1 Process supervision

Supervisord runs both functions in one container and **restarts each
independently**; it forwards SIGTERM so rolling deploys shut down gracefully
(drain in-flight sync, flush WAL). `docker-entrypoint.sh` fixes volume
ownership before exec'ing supervisord. The container healthcheck
(`apps/unified/healthcheck.sh`) gates traffic on both functions + DB.

### 6.2 Startup secrets (fail closed)

The posture is mandatory in **every** environment (ADR-83), not only under
`OZ_PRODUCTION=1`: the server **refuses to start** when

- `OZ_ADMIN_KEY` is unset — otherwise `POST /api/v1/tokens` mints for any
  caller, and admin settings, plan changes and the outbound webhook registry
  are open; or
- the live PostgreSQL tenant-isolation posture does not read `enforced` — see
  §6.3 and `docs/operations/rls-cutover.md` §5.

Those two gates are the guarantees. `OZ_PRODUCTION=1` still means what it
always meant *in addition*: `OZ_API_SECRET` and `OZ_ADMIN_KEY` must both be
set, and it implies `OZ_DB_REQUIRE_TLS=1` (startup fails if `DATABASE_URL`
lacks `sslmode=require`). Keep all of it in the Northflank secret store, never
in the image.

The only escapes are loud and named: `OZ_ALLOW_OPEN_MINT=1` accepts an open
token mint, `OZ_ALLOW_RLS_UNENFORCED=1` accepts tenant isolation that is not
proven (`OZ_ALLOW_INERT_RLS=1` is its legacy alias). Each waiver is echoed at
ERROR on every boot and reported on `/health` — `"posture_ok":false` plus
`"open_mint_waived"` / `"rls_unenforced_waived"` — so a relaxed deployment can
be spotted after the fact. They exist for local development and the RLS cutover
window; `0`/`false`/empty do **not** waive.

The `ops/docker/docker-compose.yml` full-stack path enforces the admin-key half
even earlier: both `OZ_API_SECRET` and `OZ_ADMIN_KEY` use the `:?` required
interpolation, so `docker compose up` fails at parse time when either is unset
— regardless of `OZ_PRODUCTION` (DOCKER-04). Generate both with
`openssl rand -hex 32`.

The license server has its own fail-fast boot gates (Midtrans server key + price
tiers unconditional; Paddle webhook secret + price tiers only when Paddle is
enabled — `PADDLE_ENABLED=false` is the declared disabled mode for the ID-only
beta, unset means enabled; Brevo SMTP once `OZ_SMTP_HOST` is set) — the ordered,
paste-ready checklist for taking the deployed instance live
is [`go-live-checklist.md`](./go-live-checklist.md), with the full variable reference in
`apps/license-server/DEPLOY.md` §7.

### 6.3 RLS cutover (one-time deploy step)

Tenant isolation ships in two halves; both must be true before multi-tenant
data is exposed:

1. **Schema side (already shipped):** the generated PG migration enables RLS
   + a `tenant_isolation` policy on **32** tenant tables (the curated `ARRAY[...]` in `crates/kasirmu-core/migrations/20260813_init.pg.sql`, generated from `RLS_TABLES` in `scripts/db/generate-pg-migration.py`; this line said 15 until 2026-10-11 and 29 until 2026-12-28), and the sync data layer opens every transaction with `SET LOCAL oz.tenant_id`.
2. **Cutover (must be run):** as the DB owner, run
   `psql "$DATABASE_URL" -f scripts/db/rls-cutover.sql` — it creates the
   restricted `oz_app` role, grants DML (including the non-RLS webhook
   tables `processed_webhooks` / `payments`), creates the
   `oz_webhook_resolver` role (NOLOGIN BYPASSRLS — used by the webhook
   handlers for their pre-tenant resolution reads via tx-scoped `SET LOCAL
   ROLE`, so it never needs a password), and `FORCE ROW LEVEL SECURITY`s
   **22** tables (the array in `scripts/db/rls-cutover.sql:186-192` — fewer than the <!-- dead-ref: ok: verified 2026-10-19; rls-cutover.sql:186-192 IS the FORCE-list ARRAY (FOREACH t IN ARRAY at :186); the anchor is not on this line -->
   schema's 29, and the script's own verification note at `:198` expects 21 rows; read
   both numbers from those files rather than from this sentence) so the table-owner
   bypass no longer applies. Then enable
   login on the role and **point `DATABASE_URL` at `oz_app`** **and set
   `OZ_APPLY_SCHEMA=0`** — without it, startup re-applies `PG_INIT` (full
   DDL) and fails with `permission denied for schema public`, because
   `oz_app` only has DML grants. The schema is applied once by the
   migration tool as the owner; the app then boots without touching DDL.
   From then on, a missed `WHERE tenant_id = ?` returns zero rows instead
   of leaking. Reversible: `ALTER TABLE ... NO FORCE ROW LEVEL SECURITY`
   on all **22** FORCE'd tables (`scripts/db/rls-cutover.sql:186-192`; 29 tables carry
   RLS, 22 of them are FORCE'd) + `DROP ROLE oz_app` + `DROP ROLE oz_webhook_resolver`.

### 6.4 Rate limits (self-protection — do not weaken)

| Surface | Limit |
|---------|-------|
| `/api/sync/push` | 100/min per tenant |
| `/api/sync/pull` | 300/min per tenant |
| `/api/sync/snapshot` | 50/min per tenant |
| `/api/sync/status` | 300/min per tenant |
| `/api/v1/tokens` | 30/min per client IP |
| License activate/renew (credential lanes) | 5/hr per IP (persisted to SQLite — survives restarts) |
| License status (`POST /api/v1/license/status`) | 240/hr per IP, own in-memory bucket (resets on restart; Settings screen polls every 30s) |
| License attest | 60/hr per IP, own in-memory bucket |

Sync timestamps are bounded and canonicalized at ingest: envelope, location, snapshot, and materialize stamps must parse as RFC 3339 at or after 2000-01-01 and at most 300 seconds in the future on cloud ingest (24 hours on snapshot import), and are stored as canonical UTC-millisecond `Z` so offset or second-precision spellings cannot misorder last-writer-wins. A settings item whose LWW envelope stamp is not believed is refused per item; a snapshot carrying an unbelieved stamp is refused whole.

The sync limiter and snapshot cache are **per-process** (in-memory); scaling
past one sync instance requires moving both to a shared store (Redis) — see
the growth path in `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md`.

---

## 7. Disk Space Management

### Log Growth Cap (50 MB per service)

Every service in the Compose stack runs the `json-file` log driver with
`max-size: "10m"` and `max-file: "5"` (set in `ops/docker/docker-compose.yml` and
the prod/pg overrides) — so each service holds **at most 50 MB of logs
(5 × 10 MB) regardless of uptime**. Unbounded log growth that fills the
host disk is no longer possible.

### Check Current Usage

```bash
# Overall Docker disk usage — images, containers, volumes, build cache
docker system df

# Per-container / per-image / per-volume breakdown
docker system df -v

# Host disk (the real limit)
df -h
```

To confirm a service's log rotation is applied (its log file should stay
well under 50 MB):

```bash
# The service is `pos-cloud-server` (ops/docker/docker-compose.yml:41). No `container_name`
# is set, so Compose derives the container name from the PROJECT directory name — on a
# checkout at `kasirmu/` that is `kasirmu-pos-cloud-server-1`. Confirm with
# `docker ps --format '{{.Names}}'` rather than trusting the prefix here.
docker inspect -f '{{.LogPath}}' kasirmu-pos-cloud-server-1
ls -lh "$(docker inspect -f '{{.LogPath}}' kasirmu-pos-cloud-server-1)"
```

### Prune Policy (safe cron)

**Weekly cron — safe to automate.** Reclaims dangling images, build cache,
and stopped containers. Never touches volumes:

```bash
# crontab -e (root) — every Sunday 03:00, reclaim > 7 days old
0 3 * * 0 docker system prune -f --filter "until=168h"
```

Manual `docker compose down` stops containers without removing volumes,
so an abandoned stack's volumes accumulate until pruned manually.

**Volume pruning is deliberate, manual, and never in cron** — the data
volumes (`oz_cloud_data`, `pb_data`, `redis_data`, `oz_pg_data`) hold the
actual databases:

```bash
# Inspect before deleting anything
docker volume ls
# Named volume is `oz_cloud_data` (docker-compose.yml:167-170); Compose prefixes it with
# the project name, so on a `kasirmu/` checkout it is `kasirmu_oz_cloud_data`.
docker volume inspect kasirmu_oz_cloud_data

# Manual cleanup of orphaned volumes only
docker volume prune
```

> ⚠️ **Never** put `docker system prune --volumes` or `docker volume prune`
> in cron — it deletes the SQLite / PocketBase / PostgreSQL data volumes
> and their backups are not automatically restored.

### Incident: Disk Space Pressure

- **Symptom:** `df -h` shows > 85% used; `docker system df` reports large
  reclaimable build cache; services slow or fail to write
- **Action:** `docker system prune -f --filter "until=24h"`; identify the
  biggest consumer with `docker system df -v`; verify log rotation is
  applied (`docker inspect ... .LogPath`)
- **Escalation:** If a data volume (`oz_cloud_data`/`pb_data`) is the
  growth source, run `scripts/db/backup-db.sh` first, then investigate the
  DB size — never delete the volume as a shortcut

---

## 8. Unified Northflank Deployment (live config)

> **Status:** live since 2026-08-16. One service serves both auth
> (PocketBase) and sync (Rust) behind a single caddy, replacing the two
> standalone services (`oz-pos-license-service` + `oz-sync`).

### Service

| Setting | Value |
|---------|-------|
| Service name | `cloud` |
| Public URL | **two names, one service**: `https://license.kasir.mu` (canonical) and `https://license.ozpos.my.id` (alias) |
| Dockerfile | `ops/docker/Dockerfile.unified` (under `ops/docker/`) |
| Port | `80` (caddy; routes to :8080 PocketBase / :3099 Rust) |
| Volume | single volume at `/data` (Northflank free tier = 1 volume) |
| Build trigger | A push to **`main`** runs Dev CI, and `northflank-deploy` builds the linked branch automatically when `NORTHFLANK_API_TOKEN` is set (`dev-ci.yml:2677`, consumed as `secrets.NORTHFLANK_API_TOKEN` at `:2780` — both re-pointed 2026-12-08; the workflow grew past the :1671/:1685 this line carried). A manual **Actions → Dev CI → Run workflow** also works — but dispatch it **from `main`**: Northflank builds the service's linked branch (`main`, see §8.6) and a dispatch from a `0.0.*` branch is deliberately refused (§8.5), so **code reaches production by landing on `main`, not by dispatching from a release branch**. |

**Single-volume layout (DOCKER-11):**

| Function | Data path |
|----------|-----------|
| Sync (Rust SQLite) | `/data/kasir.db` |
| Auth (PocketBase) | `/data/pb_data/` (`serve --dir=/data/pb_data`) |

Both live under `/data` so one persistent volume covers the whole service.
The old `pb_data:/pb/pb_data` mount from the standalone license service no
longer exists — migrating that data requires a PocketBase backup → restore
(see `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md` §Phase 3.5).

### Environment variables

| Variable | Value / source | Notes |
|----------|----------------|-------|
| `OZ_LICENSE_PRIVATE_KEY` | RSA PEM | required — Go license server exits without it (`OZ_LICENSE_KEY` is the legacy alias) |
| `OZ_API_SECRET` | `openssl rand -hex 32` | required when `OZ_PRODUCTION=1` |
| `OZ_ADMIN_KEY` | `openssl rand -hex 32` | **required in every environment** (ADR-83) — the server refuses to start without it, `OZ_PRODUCTION` or not; `ops/docker/docker-compose.yml` also fails at parse time when unset. Gates token mint, admin settings, plan changes, the webhook registry |
| `OZ_ADMIN_EMAIL` | the admin tenant's email | web-dashboard admin identity — the gate compares this to the signed-in tenant's email, and falls back to a compiled-in inbox when unset. **Set it before the admin-identity repair ships — see directly below the table** |
| `OZ_PRODUCTION` | `1` | licence server: `1`/`true`/`yes`/`on` (case/padding forgiven) = production, unset/`0`/`false`/`no`/`off` = not, any other value refuses boot; the Rust sync service accepts the same true spellings but does not refuse typos — set `1`. Environment shaping only: additional requirement that both secrets are set, implies `OZ_DB_REQUIRE_TLS=1`, JSON logs. The posture gates of §6.2 hold with or without it (ADR-83) |
| `OZ_ALLOW_OPEN_MINT` | unset | `1`/`true`/`on` waives the mandatory `OZ_ADMIN_KEY` — open token mint. Local development only; logged at ERROR every boot, `/health` reports `posture_ok:false` |
| `OZ_ALLOW_RLS_UNENFORCED` | unset | `1`/`true`/`on` waives the mandatory RLS posture (`OZ_ALLOW_INERT_RLS` is the legacy alias). Cutover window / local development only; logged at ERROR, reported on `/health` |
| `OZ_ENFORCE_PLANS` | `1` | reject free-plan sync (403 plan_required) |
| `OZ_CORS_ORIGINS` | optional | extra origins beyond the default allowlist |
| `OZ_DB_POOL_SIZE` | `8` | Postgres pool size (ignored for SQLite). Unset or blank → 8 (`parse_db_pool_size_via` in `apps/cloud-server/src/config.rs`); a set value must be a whole number 1–1024 — anything else (non-numeric, 0, >1024) refuses the boot naming the variable, never silently defaults. |
| `DATABASE_URL` | `postgres://user:pass@host:5432/db?sslmode=require` | optional — switch from SQLite to the managed PostgreSQL addon (free on Northflank). Requires `sslmode=require` (fail-fast at boot). See `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md` §Phase 3.5 for the full cutover. The image defaults to `/data/kasir.db` (SQLite); this variable overrides the connection string. |
| `OZ_LOG_FORMAT` | `plain` | log format: unset/blank → plain; `json` or `plain` (trimmed, case-insensitive); anything else refuses the boot naming the variable |
| `OZ_APPLY_SCHEMA` | `0` post-cutover | default applies full DDL at startup; set `0` once the schema exists and the app runs as the restricted `oz_app` role (§6.3) |
| `OZ_REDIRECT_ONLY` / `OZ_SYNC_REDIRECT_URL` | optional | sync-redirect mode — `OZ_REDIRECT_ONLY=true` requires `OZ_SYNC_REDIRECT_URL`; dev/testing only |
| `PADDLE_ENABLED` | `false` (ID-only beta) | declared disabled mode: boot succeeds with no Paddle secret/tiers, webhook answers `503 paddle is disabled`, health reports `paddle.enabled=false`. Unset/blank/`true` = enabled; unparseable = fatal boot error |
| `PADDLE_WEBHOOK_SECRET` | sandbox endpoint secret | Paddle Billing webhook provisioning — **required at boot when Paddle is enabled** (fail-fast gate); not needed while disabled |
| `PADDLE_PRICE_TIERS` | `pri_…:tier_key:period` map | **required at boot when enabled** — real `pri_…` price ids only (parser rejects `pro_…` product ids); no ids needed until enablement. A set value must parse even when disabled |
| `MIDTRANS_SERVER_KEY` | `Mid-server-…` / `SB-Mid-server-…` | Midtrans Snap + webhook signature — **required at boot** (fail-fast gate) |
| `MIDTRANS_PRICE_TIERS` | canonical amount map | **required at boot** — `49000:plus:month,490000:plus:year,75000:plus:month:restaurant_starter,750000:plus:year:restaurant_starter,99000:pro:month,990000:pro:year,399000:premium:month,3990000:premium:year` (drop bundle pair if bundle not live); checkout charges only the published amount (a grandfathered amount may coexist for webhook renewals; a stale-only map fails safe) |
| `PADDLE_API_URL` | `https://api.paddle.com` (default) / `https://sandbox-api.paddle.com` | Paddle API base for webhook customer lookups; use the sandbox URL until the live catalog exists |
| `PADDLE_API_KEY` | optional | server-side API key — fallback `GET /customers/{id}` when `custom_data.email` is absent (checkout passes it, so rarely needed) |
| `PADDLE_WEBHOOK_MAX_AGE` | `5m` | webhook timestamp replay window; accepted `1m`–`1h`, otherwise `5m` |
| `OZ_SMTP_HOST` / `OZ_SMTP_PORT` / `OZ_SMTP_USER` / `OZ_SMTP_PASSWORD` / `OZ_SMTP_FROM` | Brevo relay creds | OTP + license-key receipt emails. Port 465 (including `0465` or padded, canonicalised numerically) = implicit TLS, other valid ports = STARTTLS; a non-decimal or out-of-range `OZ_SMTP_PORT` is refused, never guessed — boot fails when `OZ_SMTP_HOST` is set. `OZ_SMTP_FROM` required at boot once `OZ_SMTP_HOST` is set (sender must be verified with the relay) |
| `OZ_WEB_ALLOWED_ORIGINS` | optional | unset = defaults already include the deployed site + localhost |
| `OZ_WEB_SESSION_TTL` | `24h` | web session lifetime (Go duration); must be positive and within the 30-day absolute cap — invalid values fail boot in production, and sliding refresh never extends a session past 30 days from issuance |
| `STRIPE_PRO_PRICE_IDS` | unset = fail-closed | comma-separated Stripe `price_...` ids that entitle cloud sync Pro; empty/unset grants nothing on subscription events (downgrades still apply), and `checkout.session.completed` alone never grants |
| `OZ_DISCORD_WEBHOOK` | optional | support-contact target for `/api/v1/web/contact`; unset → 503 + mailto fallback |
| `OZ_HEALTH_SMTP_MAX_FAILS` | `3` | container healthcheck (unified image): fail after N consecutive `smtp.verified:false` probes |
| `OZ_HEALTH_PADDLE_MAX_FAILS` | `3` | container healthcheck (unified image): fail after N consecutive `paddle.secret_configured:false` probes; skipped entirely when `paddle.enabled:false` (declared disabled mode) |

> ⚠️ **`OZ_ADMIN_KEY` is required whether or not `OZ_PRODUCTION=1` is set**
> (ADR-83). Startup fails fast without it — there is no dev default for an
> open token mint any more. `OZ_PRODUCTION=1` additionally requires
> `OZ_API_SECRET`. The only way to run without the key is to say
> `OZ_ALLOW_OPEN_MINT=1` out loud, which logs an ERROR banner on every boot
> and reports `"posture_ok":false` on `/health`; never set it on Northflank.
> Compose deployments fail even earlier — the compose file refuses to parse
> unless both secrets are set (§6.2). Verify the live posture after any deploy
> with `curl -s <service>/api/v1/health | jq '.posture_ok, .open_mint_waived,
> .rls_unenforced_waived'`.

### Precondition: `OZ_ADMIN_EMAIL` before the admin-identity repair ships

Web admin access is an email match against this variable (`admin_dashboard.go:87-91`, same test at `addon_admin.go:278-282`, `admin_tenant_lifecycle.go:31-37`, `password_rotation.go:176`); while it is unset the match target is a compiled-in inbox (`defaultAdminEmail`, `password_rotation.go:42`). It is in no compose file and no workflow, so assume unset. The repair makes the gate **refuse to match when it is unset** — ship that code first and web admin access stops working until someone sets the variable and restarts. Operator steps, in order (exact commands: `apps/license-server/DEPLOY.md` §7.7.1):

1. Northflank carries `OZ_ADMIN_EMAIL`, and that email already has a `tenants` row with `status=active` — admin self-signup is refused, so the row must have been provisioned out of band.
2. Prove the owner reads that mailbox with one `request-otp` → `verify-otp` round trip: `email_verified` is false by migration default (`ensureEmailVerifiedField` in `main.go`) and false for webhook-created rows (`paddle_webhook.go:1278`), and admin login never reads it, so a row is not proof of an inbox.
3. Confirm `OZ_ADMIN_KEY` is present — it is break-glass for the **API only** (`admin_dashboard.go:65`, `addon_admin.go:263` authenticate by key), and `website/public/admin/login.js` is session-only, so key-only recovery does not restore the dashboard.
4. Treat `OZ_ADMIN_EMAIL` as write-once: it must never change after first boot, because a mid-session env change silently re-scopes who is admin.

Sessions are in-memory and per-process (`web_otp.go:13-19`), so a restart drops admin sessions; revoking a tenant also drops its web sessions immediately, an admin email rename drops sessions and pending OTP codes, and admin auth requires the tenant row to be `status=active`. A restart is not a way to remove an attacker who has the mailbox — they just request another OTP. Credential rotation does revoke: set-password drops every other web session for the tenant (keeping the rotating one) and reset-password drops all prior sessions before issuing the fresh one (`c77266a4d`); exchange codes are stored only as SHA-256 hashes and, when minted by `exchange-issue`, are bound to the originating session: consume refuses with the same uniform 401 as an unknown or expired code when the tenant is no longer `status=active`, the originating login's absolute deadline has passed, or the origin session has been logged out, rotated, or expired inside the code's 30-second TTL (Google-OAuth codes carry no origin binding — no web session exists yet — and remain plain 30-second bearer codes; the origin session is not revoked on consume, so sibling codes stay consumable while it lives). Consume validates before burning: no refusal spends the code — only the successful atomic take does, which is also the single-use gate for racing consumers — so a code refused for a suspended tenant, a dead origin, a tenant-lookup database failure (honest 500, never a 401 oracle; a missing tenant row is the uniform 401), or an entropy failure (500) can still be honoured on retry inside its TTL. `exchange-issue` likewise refuses a missing/non-active tenant with the uniform session 401 before the store ceiling, mint budget, and session touch (database failure: 500), so retrying while suspended neither burns budget nor keeps the session alive; exchange-code minting is bounded per tenant (20 per 15 minutes, keyed by the validated session's tenant, 429 past it, already-minted codes stay consumable while their origin session lives) and process-wide (5,000 pending codes, 503 at the ceiling without spending the tenant's budget; tenant erasure drops the limiter entry); sliding refresh is capped at 30 days from issuance and exchange successors inherit the original deadline (`22ea742f0`), with the 30-second exchange code itself the remaining bearer residual. Password login refuses while `email_verified=false` and first inbox proof clears any pre-verification hash (`89f2ec4bd`), so a planted pre-hijack password never works. Subscription pause refuses a non-active tenant on both arms, mirroring resume: the API-key arm (`POST /api/v1/license/pause`) answers the same uniform 401 `invalid API key` as an unknown key (after body validation and the per-IP limiter), and the web arm (`POST /api/v1/web/subscription/pause`) answers 403 `tenant account is suspended or revoked` before its limiter and months validation. A suspended/revoked tenant therefore cannot freeze the paid period and bank expiry credit a later resume would pay out; the subscription and its pause fields are untouched by the refusal. Resume is likewise snapshot-guarded (`resumeSubscription` in `apps/license-server/resume.go`, `eaae8f2f3`): before crediting a pause it re-reads the subscription row under the per-tenant lock and refuses unless the row is still `paused` in the same pause window the caller saw (`paused_at`/`paused_until` within 2 s, absorbing storage-precision truncation). The daily auto-resume scanner queries before taking that lock, so a snapshot taken before a manual resume, renewal, and re-pause is refused and logged instead of cancelling the new pause and rewinding `expires_at` over the paid renewal; the new pause is then resumed from a fresh snapshot once its own window passes. Manual API-key and web resumes fetch inside the lock, so their behaviour is unchanged. Pause is likewise snapshot-guarded (`pauseSubscription`, `0b2e6184c`): the API-key arm fetches under the per-tenant lock and the shared core re-reads the row, refusing unless it is still `active` and pausing the fresh row, so a concurrent renewal, web pause, or revoke is never rewound, moved, or resurrected; refusal answers 500 `failed to pause subscription`. Webhook writers follow the same discipline: Paddle/Midtrans provision, update, grace, resume, and downgrade paths take the per-tenant lock (then the per-key lock for `license_keys` writes) and mutate freshly re-fetched rows, so a racing webhook cannot revert an activation, lose an add-on, or overwrite an admin pause.

> **PocketBase generic API is superuser-only (2026-12-26, `c2b0d20a9`).**
> A boot sweep normalizes every non-system collection to nil API rules
> and deletes the default `users` auth collection when empty (kept,
> locked, with a warning when it holds records). The old
> `@request.auth.id != ""` rules admitted any authenticated PocketBase
> identity, not just admins. Operator consequence: generic
> `/api/collections/...` access needs superuser credentials; the Go
> handlers are unaffected. **The admin surface is also not
> publicly routable (2026-12-26, `ab3fddd26`):** `/_`, `/_/*` and the twelve
> `/api/{collections,backups,settings,logs,files,realtime,batch,sql,crons,admins}*`
> prefixes answer 404 before the `/api/*` default, so `curl "$BASE/_/"` returning
> 404 is CORRECT, not a regression. Reach the admin UI by exec'ing into the
> container (`http://127.0.0.1:8080/_/` on the container's own loopback, which
> is the only published bind) or by SSH-tunnelling that port — never by
> re-opening a public path.

> **Scaling beyond the free tier:** the unified image defaults to SQLite
> (sync `/data/kasir.db` + PocketBase `/data/pb_data/`), which is fine for
> the target 200–400 terminals. When you approach that ceiling — or observe
> SQLite lock contention in production (`SQLITE_BUSY` in the logs, sync
> latency growing) — enable the **free Northflank PostgreSQL addon** and set
> `DATABASE_URL` (see the env table above). The managed PG addon eliminates
> the single-writer lock and is the documented production target (see
> `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md` §Phase 3.5 for the full cutover,
> including the RLS migration). Keep the `/data` volume either way — PocketBase
> stays on SQLite under `/data/pb_data`.

> ⚠️ **Known defect — every client shares one rate-limit budget (measured 2026-09-21).**
> The licence server's limiters are keyed on `e.RealIP()` (`apps/license-server/ratelimit.go:23`, <!-- dead-ref: ok: verified 2026-10-19; cites the maxPerHr struct field (:23 is `maxPerHr int`); the literal `maxPerHr: 5` is on the next doc line -->
> `maxPerHr: 5`). PocketBase v0.39.6's `RealIP()` trusts `X-Forwarded-For` only once
> `Settings.TrustedProxy.Headers` is populated, and returns `RemoteIP()` when that set is
> **empty** — the Caddy reverse-proxy peer, i.e. loopback. Nothing in this repo seeded it, so the
> production key collapsed to loopback and **all clients shared ONE 5-per-hour budget across nine
> lanes**, meaning the fifth request from anywhere on earth 429'd everyone else. Full analysis:
> `docs/records/snapshots/2026-09-21-license-ratelimit-collapse.md`. A fix exists in commits `fb0626518`
> (attest split onto its own 60/hr budget), `e6e254881` (`seedClientIPSettings` + the
> XFF-collapsing middleware, `apps/license-server/main.go:131-144`), `0ce2483a1` (hop-index clamp, <!-- dead-ref: ok: verified 2026-10-19; cites the seedClientIPSettings block deliberately (fn at :138, logs to :141); the anchor word TrustedProxy appears earlier -->
> `helpers.go:307-310`) and `061f3bff6` (a 429 no longer advances the origin ladder) — **and it is
> NOT deployed.** Ship it, then follow the staged verification in §5 of that record.

### Verification checklist (post-deploy)

**Run one command first.** `python scripts/verify/verify-deployment.py` probes this surface and exits
non-zero while any ADR #54 route is missing, printing the expected status for each. Its default
base is `https://license.kasir.mu` (`scripts/verify/verify-deployment.py:299`, where `bases = a.base or [...]` defaults), the canonical name.

**Status measured 2026-09-21: the deployment is COMPLETE.** Every route the verifier checks
answers — `GET /api/v1/web/me` and `GET /api/v1/web/identities` → 401, `POST
/api/v1/desktop/link/email/request` → 400, `POST /api/v1/desktop/link/google/start` → 400,
`POST /api/v1/web/request-otp` → 400, `GET /api/sync/snapshot` → 401, `POST /api/v1/terminals`
→ 422, and both OAuth endpoints → 302 (configured) — so the `deployment COMPLETE` verdict is
current, not the 2026-09-20 `predated ADR #54` reading this section used to carry.

**Two probe paths that produce 404 by design — do not read them as a stale deploy.**
`/api/v1/desktop/link/` and `/api/v1/desktop/link/start` **do not exist in the source**; the
registered paths are `google/start`, `google/callback`, `consume`, `email/request` and
`email/consume` (route registration in `apps/license-server/main.go`). A 404 there is correct behaviour. On a
tablet the sign-in path is the emailed code and the link response is what carries the sync
credential, so a genuine gap in *that* surface presents as "the app cannot reach auth or sync",
and the client gets blamed — which is why the check to trust is the script's route list, not a
hand-typed URL.

> Two traps in this area, both measured. **Probe with the right method**: PocketBase answers 404,
> not 405, for a wrong method on an existing route, so `GET /api/v1/web/request-otp` looks dead
> while `POST` returns 400. And **pace the probes — but only on the alias**. `license.ozpos.my.id`
> is fronted by Cloudflare (measured 2026-09-21: `server: cloudflare` with a `cf-ray` header) and
> a burst from one IP gets 403 for every `/api/v1/*` path on **that name**, which reads as a
> broken deployment until a single paced request returns the real status. The canonical name
> carries no `cf-ray` at all — `license.kasir.mu` sits behind istio-envoy + Caddy (measured
> 2026-09-21: 12 spaced requests, no 403 and no rate-limit behaviour) — so a 403 burst is a
> property of the alias edge, not of the deployment. The verifier stops at the first throttle for
> this reason.

```bash
BASE="https://license.kasir.mu"
curl -s "$BASE/health"                                  # sync pill → 200 ok
curl -s "$BASE/api/health"                              # auth pill → 200
curl -s -X POST "$BASE/api/v1/license/activate" \
  -H 'Content-Type: application/json' -d '{}'           # PocketBase 400 (not 404)
curl -s -o /dev/null -w '%{http_code}' "$BASE/_/"       # admin UI → 404 (denied publicly; see below)
curl -s -o /dev/null -w '%{http_code}' -X POST \
  "$BASE/api/v1/paddle/webhook"                          # 503 paddle is disabled in declared disabled mode; 401 when enabled (not 404)

# Origin attestation (ADR #55). 200 proves the route exists; the openssl verify
# proves the deployed server signs with the key the POS binaries embed
# (crates/kasirmu-core/oz-license.key.pub). A 404 means the licence server
# predates the endpoint -- clients then stay on the compiled MAIN and the
# cascade is inert, which is safe but silent.
NONCE=$(openssl rand -hex 16); printf %s "$NONCE" > /tmp/attest.nonce
curl -s -X POST "$BASE/api/v1/license/attest" -H 'Content-Type: application/json' \
  -d "{\"nonce\":\"$NONCE\"}" -o /tmp/attest.json
python3 -c "import json,base64;d=json.load(open('/tmp/attest.json'));open('/tmp/attest.sig','wb').write(base64.b64decode(d['signature']));open('/tmp/attest.payload','wb').write(('ozpos-origin-attest-v1:'+open('/tmp/attest.nonce').read().strip()).encode())"
openssl dgst -sha256 -verify crates/kasirmu-core/oz-license.key.pub \
  -signature /tmp/attest.sig /tmp/attest.payload    # -> Verified OK

# Google sign-in (ADR #54). The two states are deliberately distinguishable:
curl -s -o /dev/null -w '%{http_code}\n' "$BASE/api/v1/web/oauth/google/start"
#   503 -> OZ_GOOGLE_CLIENT_ID is unset (nothing else to diagnose)
#   302 -> configured; the headers below prove BOTH endpoints are live without
#          touching Google, and that the browser-binding cookie is being set:
curl -s -D - -o /dev/null "$BASE/api/v1/web/oauth/google/start?next=/en/account" \
  | grep -Ei '^(HTTP|location|set-cookie)'
#   Location must be https://accounts.google.com/... and Set-Cookie must carry
#   oz_oauth_state (HttpOnly, Secure, Lax).

# The device link's server side. The wizard's own flow needs a real device, and a device's
# api_key never leaves it: it is issued once at activation and stored hashed here. So these
# check the WIRING — which is what breaks on a new deployment:
curl -s -o /dev/null -w '%{http_code}\n' -X POST "$BASE/api/v1/desktop/link/email/request" \
  -H 'Content-Type: application/json' -d '{}'
#   400 -> the route exists and rejects a body with no machine_id   404 -> the deploy predates it
curl -s -o /dev/null -w '%{http_code}\n' -X POST "$BASE/api/v1/desktop/link/email/consume" \
  -H 'Content-Type: application/json' -d '{}'
#   400 as well.

# The sync service the link will call (OZ_SYNC_API_URL). Production sets OZ_ADMIN_KEY, and the
# endpoint must say so:
curl -s -o /dev/null -w '%{http_code}\n' -X POST "$BASE/api/v1/terminals" \
  -H 'Content-Type: application/json' -d '{}'
#   401 -> reachable and demanding the admin key   404 -> caddy is not routing /api/v1/* to it
#   200 -> NO admin key is configured and the endpoint is OPEN: fix that before onboarding.
# Inside the unified container, confirm the address OZ_SYNC_API_URL names is the one answering:
#   docker exec <container> curl -s -o /dev/null -w '%{http_code}\n' -X POST \
#     http://127.0.0.1:3099/api/v1/terminals -H 'Content-Type: application/json' -d '{}'

# For the end-to-end check, take a throwaway tenant: activate (or recover) it and use the
# api_key the response returns — the only time a key is ever visible — with the machine_id that
# activation registered. Then request, read the code from the mailbox, and consume:
KEY="<the api_key activation returned>"; MACHINE="<that machine_id>"; ACCOUNT="<its email>"
curl -s -X POST "$BASE/api/v1/desktop/link/email/request" -H 'Content-Type: application/json' \
  -H "Authorization: Bearer $KEY" \
  -d "{\"machine_id\":\"$MACHINE\",\"email\":\"$ACCOUNT\"}"
#   503 -> OZ_SMTP_HOST is unset        403 -> not this store's account address
curl -s -X POST "$BASE/api/v1/desktop/link/email/consume" -H 'Content-Type: application/json' \
  -H "Authorization: Bearer $KEY" -d "{\"machine_id\":\"$MACHINE\",\"code\":\"<code>\"}"
#   expect {"tenantId":...,"verified":true,"terminal":{"issued":true,...}}
#   terminal.issued=false means OZ_SYNC_API_URL is unset or the sync service refused the
#   admin key: the account is linked, the device simply holds no sync credential.
```

Then finish **one real sign-in in a browser** and confirm the account portal lists it under *Sign-in methods* — that is the only check that exercises Google itself. Two failures to expect, and what each means:

- `redirect_uri_mismatch` from Google: the callback for **this** host **and this flow** is not
  registered. With `OZ_GOOGLE_REDIRECT_URI` pinned to the web callback (`DEPLOY.md` section 7b)
  that host's **two** paths are enough — `/api/v1/web/oauth/` and `/api/v1/desktop/link/` —
  because the link flow rewrites the path of the override, and a pinned one-URI console is
  simpler to keep correct. Leave the override unset and all **four** are needed: both hosts
  crossed with both paths, since each flow then derives its callback from the request's Host.
  A web sign-in that works while the wizard's Google button does not is exactly this: the
  desktop path missing from the console.
  > **You can check registration without the console.** Ask Google: build the authorize URL
  > with the client id and the callback under test and GET it. An unregistered `redirect_uri`
  > answers `400 redirect_uri_mismatch` *before* consent; a registered one answers `302`
  > onward. Measured 2026-09-20 — it settled a "did we register these?" question in one call,
  > and a `302` also proves the client id itself is valid.
- `400 invalid oauth state` after the consent screen: the browser did not send the
  `oz_oauth_state` cookie back — something in front of the licence host is stripping
  cookies, or the flow was started on one host and returned to the other.

**Known dead end, deliberate (ADR #54 §9 O2).** Account linking lives only in the setup wizard, so
a device that skipped the Account step — or whose credential was revoked — cannot be linked from
inside the running app; there is no Settings repair path. Recovery means re-running the wizard on a
fresh install. The wizard's failure copy says "continue without linking" rather than promising a
later path, because there is none.

Also: create the PocketBase superuser from INSIDE the container —
`pocketbase superuser upsert EMAIL PASS` (exec or `docker exec`). The `/_/`
first-boot installer link is not reachable publicly since `ab3fddd26`; use it
through a port-forward to the container's loopback if you prefer the UI.

### App-side URL references (ADR #55 — one compiled list, not five hardcoded spots)

All point at the unified host; each also has an env-var override:

| File | Change | Override |
|------|--------|----------|
| `crates/kasirmu-license/src/lib.rs` | `LICENSE_SERVER_URL` const | `OZ_LICENSE_SERVER_URL` |
| `apps/desktop-tauri/tauri.conf.json` | CSP `connect-src` | — |
| `apps/mobile-tauri/tauri.conf.json` | CSP `connect-src` | — |
| `crates/kasirmu-core/src/server_origin.rs` | `MAIN_SERVER_ORIGIN` / `FALLBACK_SERVER_ORIGIN` — the only compiled origins | `OZ_LICENSE_SERVER_URL` |
| `ui/src/features/auth/__tests__/LicenseActivationScreen.test.tsx` | pinned URL | — |

The **sync server URL** is per-install user config: Settings → Cloud Sync
→ enter `https://license.kasir.mu`. It is per-install user config, stored in the local DB —
and since ADR #55 it also has compiled fallbacks (`server_origin::MAIN_SERVER_ORIGIN` in the
bridge probe, `FALLBACK_SERVER_ORIGIN` in the desktop debug bootstrap, and the `SettingsContext`
draft), so the earlier claim that it is "never compiled in" no longer holds.

The row this table used to carry for `AUTH_SERVICE_URL` / `VITE_AUTH_SERVICE_URL` was stale:
grep `ui/src` for either name and neither exists. `node scripts/checks/check-server-origins.mjs` is the
guard that keeps this table honest.

### 8.5 Automated deploys — token-gated, on merge to `main`

> ⚠️ **This section claimed automation that does not happen.** Verified 08-09-26:
> * `.github/workflows/deploy.yml` **does not exist** — `23c963303` retired it to
>   `deploy.yml.bak` on 2026-09-02, and the file named in this heading has not run since.
> * The deploy logic moved **into** `dev-ci.yml` as the `northflank-deploy` job, and that
>   job's condition read
>   `(github.event_name == 'push' && (github.ref == 'refs/heads/main' || startsWith(github.ref, 'refs/heads/0.0.'))) || github.event_name == 'workflow_dispatch'`.
>   But `dev-ci.yml`'s own `on:` block declares only `pull_request` and
>   `workflow_dispatch` — **there is no `push` trigger** (AGENTS.md says the same). The
>   first half of that condition can therefore never be true. It is dead logic, not a
>   documentation problem: whoever moved the job carried the `if:` across and left the
>   trigger behind.
>
> **What actually deploys:** `workflow_dispatch` only — Actions → Dev CI → Run workflow.
> A merge to `main` triggers nothing deploy-related, and a PR run never deploys either
> (the condition excludes `pull_request`). The consequence is the mirror image of what
> this page promised: a stale deploy cannot hide, but neither can it happen by itself.
>
> **Corrected 2026-09-15 — three of the four statements above are now false, and the
> fourth has changed shape.** `dev-ci.yml` *does* declare `push: branches: [main]`
> (`:6-7`; the "no `push` trigger" line and the AGENTS.md it cites were both corrected on
> 2026-09-14), so a merge to `main` **does** deploy, and the "code-level finding" below
> was carried out rather than merely flagged. The condition has been tightened to
> `(github.event_name == 'push' || github.event_name == 'workflow_dispatch') && github.ref == 'refs/heads/main'`,
> which closes the hole that was live until that date: `workflow_dispatch` declares **no**
> branch filter, so a dispatch off a `0.0.*` branch reached the deploy job and shipped to
> production with no workflow edit at all. A release branch no longer deploys by either
> route. The paragraph below is kept as the dated record it is.
>
> **Code-level finding, flagged not fixed.** Adding `push: branches: [main]` to
> `dev-ci.yml` would make the old claim true again. That reinstates automatic production
> deploys gated only by the seven jobs `northflank-deploy` `needs`, so it is a decision
> for whoever owns the deploy. It is also entangled with the gap AGENTS.md records: that
> job omits `release-readiness` from its `needs`, so a re-armed push path would
> auto-deploy without the updater-signing check having passed.
>
> > **WITHDRAWN 2026-10-01 — the `release-readiness` half of that finding is not a gap.**
> > It was carried here from AGENTS.md, which records it as a code-level finding. The
> > workflow now answers it directly, and the answer is a decision, not an oversight
> > (`dev-ci.yml:2712`, "FOUR jobs are left out of `needs` as decisions, not as
> > oversights"):
> >
> >   * `release-readiness` proves the **desktop updater signing chain**; this job
> >     consumes none of it. The deploy POSTs a commit sha to Northflank, which builds
> >     `ops/docker/Dockerfile.unified` — a backend container carrying no installer, no
> >     `latest.json` and no updater pubkey. That chain is already hard-gated where it
> >     actually binds: `release.yml` runs the same `check-updater-compat.mjs` in
> >     `release-validate`, which `release-build` needs and `release-publish` needs.
> >     Adding the edge here would bind 100% of deploys to a check unrelated to the
> >     artifact shipped — and the router forces `release=true` on every non-PR event,
> > so the cost is total, not occasional.
> >   * Its own failure surface argues the same way: an unstable rust-toolchain pin,
> >     the then-current Node 24 pin and a cold cargo build under the workflow-wide `RUSTFLAGS` could stop a
> >     deploy of an artifact they cannot affect. Measured by the workflow's own
> >     argument: the release router paths held 140 of 7,841 commits over 90 days
> >     (1.79%), so the check would be paid on nearly every deploy to guard nearly
> >     nothing.
> >   * `ci-docs-drift` is omitted for a different reason: its `drift` step ends on
> >     `[ "$status" = "PASS" ]`, so it is not advisory, and a docs-truthfulness
> >     mismatch should not hold a production deploy hostage.
> >
> > **So the two jobs' absence from `needs` is settled, and the residual risk is named
> > rather than hidden:** `main` is protected by the "only from merge" ruleset, whose 20 required
> > contexts include both `CI Docs Drift` and `Release Readiness` (verified
> > 2026-12-25; count 21 → 20 by owner ruling on 2026-12-28 — the
> > cli-build matrix is advisory with no aggregator after repeated macOS
> > runner-queue abandonments), so a red either blocks merge. Neither fails the deploy path.
> > That is a protection question, not a missing edge — and the push path is already
> > armed (`:6-7`), so this paragraph describes a live state, not a hypothetical.
> >
> > Re-derived against `dev-ci.yml` at commit-level read on 2026-10-01; the finding
> > above is kept verbatim as the dated record it was.

The mechanism below is real and is what `northflank-deploy` does when it runs: it
triggers a Northflank API build of the exact commit (`POST
/v1/projects/{projectId}/services/{serviceId}/build` with `{"sha": ...}`),
polls until the build concludes (a combined service auto-deploys after a
successful build). The whole lifecycle is one auditable check on the commit — no
dashboard clicks. **There is no post-deploy health smoke step.** The live job runs
exactly three steps — *Check Northflank credentials* (`dev-ci.yml:2777`), *Trigger
Northflank build* (`:2788`), *Wait for build to conclude* (`:2823`) — and
`NORTHFLANK_SERVICE_URL` has no reader outside the retired `.github/workflows/attic/deploy.yml.bak`.
A concluded build is the only signal CI gives that the service came up.

**One-time setup:**

1. **Create a team API token** — Northflank → Team settings → **API
   tokens** → create one with permission **Project > Services > General >
   Update** (trigger the build) + **Read** (poll it). Least privilege only.
2. **Find the IDs** — resource header (top of the service page) → ⋮ →
   **View specification**; or with the token:
   `curl -s -H "Authorization: Bearer $TOKEN" https://api.northflank.com/v1/projects`
   then `…/v1/projects/{projectId}/services`.
3. **Set GitHub Actions secrets/vars:**
   - secret `NORTHFLANK_API_TOKEN`
   - vars `NORTHFLANK_PROJECT_ID`, `NORTHFLANK_SERVICE_ID`
     (there is deliberately no `NORTHFLANK_SERVICE_URL`: only the retired
     `.github/workflows/attic/deploy.yml.bak` read one)

**Behavior:** runs on push to `main` filtered to the unified-image inputs
(`ops/docker/Dockerfile.unified`, `Cargo.toml`/`Cargo.lock`, `rust-toolchain.toml`,
`crates/**`, `foundation/**`, `platform/**`, `modules/**`, `apps/**`) plus
`workflow_dispatch` for manual redeploys. Fail-closed: missing token/IDs
fails the job loudly. A service that boots but cannot serve (a missing §8 env
row) is NOT caught here: the job watches the build, not the running service.
If the service's native git trigger beats the workflow to the API (HTTP
409 "only one build may be active"), the workflow **adopts the in-flight
build for the same commit** and watches it to conclusion — a merge shows
one green, auditable check either way.

> **⏱️ Expected build time:** the unified image compiles the full Rust
> workspace (`kasirmu-cloud` + its dependency graph), which takes roughly
> **15 minutes** on Northflank's 4-core / 16 GB builders. The deploy job's
> 90-minute timeout and 50-minute poll window are sized for worst-case
> cold caches — a warm cache (unchanged `Cargo.toml`/`Cargo.lock` between
> builds) lands closer to ~10 minutes. A push that touches only docs or the
> `website/`/`ui/` tree does not trigger a deploy (path filter above), so
> these builds are backend-only.

**Manual redeploy from a shell** (same API call, no GitHub needed):

```bash
TOKEN="<team API token>"; PROJECT="<projectId>"; SERVICE="<serviceId>"
curl -sS -X POST "https://api.northflank.com/v1/projects/$PROJECT/services/$SERVICE/build" \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{}'
```

(empty body = build the latest commit of the service's linked branch.)

**Alternative (zero repo code):** enable native git triggers on the service
— Build configuration → branch restrictions → `main` — Northflank then
auto-builds + auto-deploys on every push itself. Same outcome, but invisible in
GitHub Actions. Until 2026-09-02 this sentence recommended `deploy.yml` as "the
preferred, auditable path"; that workflow is retired (`deploy.yml.bak`, `23c963303`)
and its `northflank-deploy` successor **is live** in `dev-ci.yml` and **does** fire on push
(`on.push` at `:6-7`), gated for *both* entry points on `github.ref == 'refs/heads/main'`
(`:753-763`): a merge to `main` deploys, a dispatch **from `main`** deploys, and a dispatch
from a `0.0.*` branch is refused on purpose. The sentence that stood here claimed the deploy
"cannot fire on push"; the workflow's own comment at `:749-751` names that claim as false.
So the native git trigger is an **alternative** automatic path, not the only one —
`dev-ci.yml` deploys on a push to `main` as well. The difference is *visibility*, not
capability: the GitHub job is auditable in the Actions UI and reports its own failures, while
the Northflank git trigger is invisible from this repository.

### 8.6 Logging & Debugging

The unified image runs three processes under supervisord (caddy, license,
sync); all write to the container's stdout/stderr, which Northflank
captures and surfaces in **Dashboard → service → Logs**.

**Client logs are on the device since 2026-09-29 — this section says where.**
Both Tauri apps initialise logging near the top of their `setup` closure
(`app_setup::configure`, wired in `app_builder.rs`) via
`kasirmu_logging::try_init_with_file_or_stdout(dir, "kasirmu", 30)`
(`configure` at `apps/desktop-tauri/src/app_setup.rs:17`, `apps/mobile-tauri/src/app_setup.rs:16`; the init call sits inside it). The helper
resolves `app.path().app_log_dir()`, runs the LOG-2 writability pre-flight and
starts an hourly rolling file sink with 30-day retention; if the directory
cannot be prepared it reports on stderr and falls back to stdout rather than
going silent. On desktop a non-absolute `app_log_dir()` resolution (relative, empty, or `.`) is refused outright (`resolve_log_dir`, `apps/desktop-tauri/src/state.rs:1622`) rather than writing rolling logs and crash telemetry under the launch working directory; startup then logs to stdout only, and diagnostics export / crash reporting treat the log directory as unavailable instead of reading or writing launch-directory files. Where the file is:

| Client | Log directory |
|---|---|
| Windows | `%LOCALAPPDATA%\<bundle identifier>\logs\` |
| Linux | `<local data dir>/<bundle identifier>/logs/` |
| macOS | `~/Library/Logs/<bundle identifier>/` |
| Android tablet | `<app config dir>/logs/` — app-private storage, so a debuggable build via `adb run-as`, or root, to read it |

Re-derive the call sites with
`grep -rn 'try_init_with_file_or_stdout' --include='*.rs' apps/` → the two
shells. `apps/cloud-server` deliberately stays on `try_init_json()` (stdout):
the container's stdout is already collected, and a file written inside the
container would die with it. The `init_syslog` and `init_eventlog` sinks no
longer exist — both were deleted 2026-09-29 (C29 / D13) as unwired and
redundant with what the host already captures.

The tablet now writes the same rolling file, but nothing **ships** it: Android
does not persist its logcat, no log-pull runs, and the device never reaches the
container's stdout — so pulling a tablet's log still needs physical access to
the directory above, while desktop support can simply ask for the file.

**Recommended log format:** set `OZ_LOG_FORMAT=json` in the service env
(§8 table) so the Rust cloud-server emits structured, queryable log lines
instead of plain text. The Go license server (PocketBase) logs plain text
regardless — the JSON toggle only affects the sync function.

**Common debugging flows:**

| Goal | How |
|------|-----|
| Tail live logs | Northflank dashboard → service → **Logs** (stream). |
| Increase Rust log verbosity | temporarily add `RUST_LOG=debug` (or `=trace`) to the service env and redeploy; remove afterwards. |
| Find a crash / restart reason | check the Logs tab around the restart timestamp; supervisord restarts a crashed process automatically (`autorestart=true`), so the crash line precedes the restart marker. |
| Inspect process state | `exec` into the service from the Northflank dashboard: `ps aux`, `supervisorctl status`, `wget -qO- http://localhost:3099/health`. |

**Structured querying tip:** with `OZ_LOG_FORMAT=json`, the Logs viewer's
filter box can match `"level":"error"` or `"component":"sync"` — far easier
than scanning plain-text lines. When diagnosing a specific endpoint, add
the request path to the filter (e.g. `/api/v1/tokens`).

**Unmapped `product_type` — from one log line to the affected rows:**
filter the Logs viewer for the prefix `unmapped product_type`. One warning
carries it — `unmapped product_type; falling back to default (retail)`
(`foundation/src/inventory.rs`, `parse_stored_or_default`). The former
sale-line warning from the removed inventory stock handler no longer exists;
its absence is not a health signal either way. Each line carries
`sku`, `stored` in `Debug` form — so a NULL (`None`), an empty string
(`Some("")`) and an uppercase miss (`Some("RETAIL")`) stay three
distinguishable causes — and `operation`, which names the reader that hit
it. A non-empty result below means every row it returns is being served to
the listing, to stock deduction and to reports as `retail`, which is
exactly the ambiguity the warning exists to break. The statement is safe to
run read-only against a live merchant database while terminals are serving
customers: it is a `SELECT`, so it touches no write path, and the write
path stays deliberately unvalidated because a `CHECK` constraint or a
reject-on-read would break CSV import, `.ozpkg` restore and sync ingest —
this diagnostic is the shipped half. Keep the `IS NULL` clause even though
it looks redundant: `NOT IN` is three-valued, so a NULL matches nothing and
drops out of the result silently instead of being reported, and although
the column is `TEXT NOT NULL DEFAULT 'retail'` in both engines
(`20260813_init.sql:451`, `20260813_init.pg.sql:2558`), `None` is the shape a
missing or unwritten value takes on the read path, which is what the
operator is actually asking about. If the column is absent entirely the
statement errors — its own answer, and a better one than a clean count.

```sql
SELECT id, sku, name, product_type
  FROM products
 WHERE product_type IS NULL
    OR product_type NOT IN ('retail','restaurant','both','service');
```

**Runnable on a device — the same census without a log.** Because no client
persists a log, the on-device question is never "which rows warned" but "which
rows *could* have": group the stored values by their form.

```sql
-- Device form: sqlite3 /data/kasir.db  (per-install desktop/tablet DB)
-- The identical statement runs on PostgreSQL unchanged; add `tenant_id` to the
-- SELECT and GROUP BY when you run it hosted, and the forms group per tenant.
SELECT CASE
         WHEN product_type IS NULL         THEN 'NULL'
         WHEN trim(product_type) = ''      THEN 'EMPTY'
         ELSE product_type
       END AS stored_form,
       COUNT(*) AS rows
  FROM products
 GROUP BY 1
 ORDER BY 2 DESC;
```

It is the **stored form** that picks the repair, not the count:

- `EMPTY` → the **importer** wrote an empty string (CSV column blank, or a
  header that matched nothing), so the fix is at the import boundary.
- `NULL` → the **ingest mapping** never populated the column — a sync or
  `.ozpkg` restore lane, not the importer.
- a **case or padding variant** (`RETAIL`, `retail `) → the **accepted set** is
  the problem: the parser is case-sensitive, so the value is legal to an
  operator and unmapped to the code.

Only `retail`, `restaurant`, `both` and `service` are clean; anything else in
that first column is a row that reads as `retail` at runtime.

> ⚠️ **Log volume is not a proxy for row count.** The parse runs per row on a
> *read* path, so one bad hosted row logs once per listed row per query — a
> single unmapped row behind a busy listing can out-log a table full of them.
> Never size the problem by counting warning lines; count rows with the
> statement above.

> ⚠️ Crash logs are retained only as long as Northflank's log retention
> policy — for long-term diagnostics export the log stream before a
> container is replaced.

### 8.7 Converted-tender currency census (hosted data only)

`migration 20260821_tender_currency.sql` added three nullable columns to the
sale header — `base_currency`, `base_total_minor`, `tender_rate_millionths` —
and its own comment records that **all three are NULL for single-currency
sales, the common case**. The question this census answers is whether any
hosted tenant has ever completed a currency conversion: a sale whose tender
`currency` differs from its recorded `base_currency`.

> 🛑 **Run this against hosted data. Every local store is empty.** Measured
> 2026-09-12 on the dev machine: the six local databases hold **zero sales
> rows**, so the question is undecidable on a workstation and any number read
> from a local run is an artifact of an empty table. Re-measure that emptiness
> rather than trusting this sentence — `SELECT COUNT(*) FROM sales;` is the
> first statement in both blocks below for exactly that reason.

**The three numbers are not equally bad news.** `base_currency_null_or_empty`
is not a defect count: it is expected to be most of the table, because a
single-currency sale legitimately stores no base currency. It is the
denominator that makes the other two readable. Only `mismatch_all_time` and
`mismatch_last_90d` count rows where both columns are present, non-empty, and
differ.

- **Non-zero mismatch** → those receipts cannot substantiate a completed
  currency conversion, and there is paper in the world that cannot be
  reconciled: the conversion happened, was printed, and the record does not
  support it. Live exposure, escalate to the currency owner.
- **Zero mismatch with a non-zero `sales_rows`** → the defect is **latent**.
  The columns and the code path exist and nothing has exercised them; the work
  is documentation plus a dormant code path, not remediation.
- **`sales_rows = 0`** → the census means **nothing at all**. That is not a
  zero-mismatch result, it is an absent measurement — the state of every
  database on this machine tonight, and also the state an RLS-scoped
  connection returns for a tenant that does have rows (§3.9, §6.3).

SQLite form (per-install `.db`, the desktop/tablet lane):

```sql
SELECT COUNT(*) AS sales_rows FROM sales;  -- 0 ⇒ everything below is an absent measurement

SELECT tenant_id,
       SUM(CASE WHEN currency      IS NOT NULL AND currency      <> ''
                 AND base_currency IS NOT NULL AND base_currency <> ''
                THEN 1 ELSE 0 END) AS mismatch_all_time,
       SUM(CASE WHEN currency      IS NOT NULL AND currency      <> ''
                 AND base_currency IS NOT NULL AND base_currency <> ''
                 AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-90 day')
                THEN 1 ELSE 0 END) AS mismatch_last_90d,
       SUM(CASE WHEN base_currency IS NULL OR base_currency = ''
                THEN 1 ELSE 0 END) AS base_currency_null_or_empty,
       COUNT(*)                    AS rows_for_tenant
  FROM sales
 GROUP BY tenant_id
 ORDER BY mismatch_all_time DESC, tenant_id;
```

PostgreSQL form (the hosted `sales` table):

```sql
SELECT COUNT(*) AS sales_rows FROM sales;  -- 0 ⇒ check the RLS scope before believing it

SELECT tenant_id,
       SUM(CASE WHEN currency      IS NOT NULL AND currency      <> ''
                 AND base_currency IS NOT NULL AND base_currency <> ''
                THEN 1 ELSE 0 END) AS mismatch_all_time,
       SUM(CASE WHEN currency      IS NOT NULL AND currency      <> ''
                 AND base_currency IS NOT NULL AND base_currency <> ''
                 AND created_at::timestamptz >= now() - interval '90 days'
                THEN 1 ELSE 0 END) AS mismatch_last_90d,
       SUM(CASE WHEN base_currency IS NULL OR base_currency = ''
                THEN 1 ELSE 0 END) AS base_currency_null_or_empty,
       COUNT(*)                    AS rows_for_tenant
  FROM sales
 GROUP BY tenant_id
 ORDER BY mismatch_all_time DESC, tenant_id;
```

**What actually differs between the two engines.** Both declare
`sales.currency TEXT NOT NULL`, both carry the three CUR-02 columns as nullable
(`TEXT`/`BIGINT` in PG at `20260813_init.pg.sql:1028`, `TEXT`/`INTEGER` in
SQLite), and both reach `tenant_id` — SQLite through
`20260814_sales_tenant.sql`, PG from the init schema. `created_at` is `TEXT` in
**both**, and in PG it is a `to_char(now() AT TIME ZONE 'UTC', …)` string, not a
native timestamp (`20260813_init.pg.sql:1012`). So the only real divergence is
the 90-day boundary: SQLite compares against a `strftime` text boundary, PG
must cast `created_at::timestamptz` — or, if any malformed row makes that cast
abort the scan, compare text against a `to_char`-formatted boundary instead.
`SUM(CASE …)` is used rather than `COUNT(*) FILTER (WHERE …)` so one shape runs
on both engines and the SQLite copy needs no ≥ 3.30 FILTER support.

On a hosted read, run it as the schema owner or per tenant inside a
transaction that opens with `SET LOCAL oz.tenant_id = '<tenant>'` (§6.3).

### 8.8 Legacy cleartext credential rows — how to look, and the one-machine fix

This is a **dev-machine and locally-built-binary note, not an incident
procedure.** Transparent encryption at rest for the sync / PG / rate-sync
credentials arrived at `e105109f6` (2026-08-29), and it deliberately passes a **legacy plaintext** value — one with no ciphertext
shape — through instead of failing, so an install already holding one keeps
working. A ciphertext-shaped value that will not decrypt (v1, v2, or an unknown
`kasirmu.v<N>.` envelope) fails closed instead, `license.api_key` included; it is
never handed back or sent as though it were the secret. The key it now encrypts, `sync_api_key`, had been written raw
since it first existed at `2ea09a595` (2026-06-29) — a **61-day primary window**.
A row written in that window and never re-saved is still stored in the clear
today, and nothing converts it by itself. The published-release version of the
question does not arise: `v0.0.5` is the only tag in the repository, it predates
the window's close, nothing was ever published against it, and zero releases
exist. So the population is a workstation, or a binary you built, and the fix
below is for one machine at a time.

The grep that produced the zero — re-run it rather than trusting this sentence:
`git grep -lE "encrypt|decrypt|cipher" tags/v0.0.5 -- platform/core/src/settings`
→ **0 files**. Tree-wide at that same tag the identical pattern hits 6 files and
none of them is the settings lane, so the zero is about these accessors, not about
the repository having no crypto vocabulary at all.

**1. Look — read-only, and it prints keys and forms, never values.**

```sql
-- Device form: sqlite3 <the per-install .db the app already uses>
SELECT key,
       length(value) AS chars,
       CASE
         WHEN trim(value) = ''                       THEN 'EMPTY — never written, nothing to convert'
         WHEN value GLOB 'kasirmu.v2.*'              THEN 'V2-SHAPED — sealed envelope; survey key-id, do not re-save as cleartext'
         WHEN value GLOB 'kasirmu.v[0-9]*.*'         THEN 'UNKNOWN ENVELOPE — reader fails closed; do not edit the row'
         WHEN length(value) >= 38
              AND value NOT GLOB '*[^A-Za-z0-9_-]*' THEN 'V1-BASE64-SHAPED — read step 2'
         ELSE 'NOT-SHAPED — cleartext, re-save it'
       END AS form
  FROM settings
 WHERE key IN ('sync_api_key','sync.auth_token','sync_terminal_secret',
               'pg_sync.password','redis.url','rate_sync.api_key','lan_server.psk','lan_client.noise_static',
               'local_api.secret','local_api.lan_tls_key','smtp_config','license.api_key','license.payload',
               'license.signature','license.tenant_id','license.phone',
               'stripe.api_key','square.api_key','midtrans.server_key')
 ORDER BY form DESC, key;
```

That key list is `SECRET_KEY_DENY_LIST` in `platform/core/src/settings/keys.rs` —
copy it from there if it has moved since this section was written, and note that
the comparison in `is_non_exportable_setting_key` is trim-then-ASCII-case-fold,
so an oddly spelled row is judged on its folded form. The 38-character floor is the **v1 payload** floor (12-byte nonce + 16-byte GCM
tag, base64url without padding); envelope v2 (G5.1) prefixes it with a
`kasirmu.v2.<key-id>.` header, so a v2 row is surveyable by version and key-id
without decrypting (`kasirmu_crypto::survey_envelope`). On PostgreSQL the same
thinking applies but `GLOB` does not exist — use `value !~ '^[A-Za-z0-9_-]+$'` for
the inverted class.

**2. Read the rung, not the column.** Three rungs, and the middle one is weaker
than it sounds:

- **`NOT-SHAPED`** → cleartext, unless it carries a `.<16-hex>.<payload>` tail: a damaged envelope (corrupted brand/version segment) the reader fails closed on — re-save through the owning surface, do not treat it as cleartext.
- **`V2-SHAPED`** → sealed in envelope v2; the key-id names the derivation that
  wrote it. A malformed v2 value still fails closed on read — shape alone is not
  proof it authenticates.
- **`UNKNOWN ENVELOPE`** → a `kasirmu.v<N>.` value this build refuses; leave it
  untouched for a newer build. One exception: a zero-padded spelling of the
  current version (`kasirmu.v02.…`) lands here by glob but is a corrupted v2
  row the reader judges `Malformed` — re-save the credential through its
  owning surface; it is not a newer format to leave for a future build.
- **`V1-BASE64-SHAPED`** → either a genuine pre-v2 ciphertext or a plaintext that
  happens to look like one; the v1 envelope carries no prefix, version or marker,
  so a hand-authored value in that character class is indistinguishable by inspection.
- **`V1-BASE64-SHAPED` and it authenticates** → encrypted against someone who does not
  have the source. That is the whole of it; see the block below.

> ⚠️ **The portable family keys are obfuscation, not confidentiality — and one rung
> is out of reach from the row alone.** For these credentials
> `encrypt_sync_api_key` and its siblings derive through `portable_key_checked`, whose
> fallback is `derive_key` over SHA-256 of the domain prefix concatenated with the
> literal `"static"` — not machine-bound. The crate says so about itself, plainly,
> in the threat-model note on `derive_static_key` in `crates/kasirmu-crypto/src/lib.rs`:
> that key is a public constant, anyone with the repository can derive it and
> decrypt every portable at-rest value in any deployment's database, and what the
> encoding buys is protection against opportunistic inspection of the file, not
> confidentiality. Read the ladder that way: a `NOT-SHAPED` row is cleartext to
> anyone who can open it, and a shaped row is cleartext to anyone holding
> both the file and the source.
>
> And the branch no query can see. If `KASIRMU_MASTER_KEY` (legacy alias `OZ_MASTER_KEY`, 64 hex chars) was set in the
> environment that wrote the row, the value went through the HMAC derivation
> instead, so it will NOT authenticate under the portable key on a machine where
> that variable is absent — a shaped row that fails to decrypt is therefore not
> evidence of tampering and not evidence of cleartext either; it may simply be a
> different derivation. For the process in front of you, ask the code rather than
> guessing: `kasirmu_crypto::master_key_derivation_active()` is `true` only for a valid
> master key — unset, malformed and all-zero all report `false`, and this
> report deliberately does not distinguish them (on the cloud server, the
> `/health` `master_key_posture` field separates `valid` from `absent`;
> malformed/all-zero refuse boot there) — and nothing else — a historical
> install may have had the
> variable set and be long gone. Whether these families should move to
> machine-bound derivation is a rewrap decision, and it is deliberately not taken
> here: it changes what every existing install can read back.

**3. Fix one machine — re-save the credential, do not edit the row.** Open
Settings, on the surface that owns the field (Cloud sync, PostgreSQL sync, exchange
rate sync, LAN server), type the credential in again and save. The save goes
through the typed setter, which encrypts on the way in, so this is a single-key
targeted conversion with no migration, no batch mutation and no downtime. The five
setters that do it are `set_sync_api_key`
(`platform/core/src/settings/typed.rs:638`, encrypting at `:639`),
`set_sync_terminal_secret` (`:679`, `:680`), `set_pg_sync_password` (`:771`, `:772`),
`set_rate_sync_api_key` (`:942`, `:943`) and `set_lan_server_psk` (`:1143`, `:1152`) —
and they are the only production call sites of their `encrypt_*` functions, which is
why following the save is the conversion and no other route is. Re-run
step 1 afterwards: it is read-only and idempotent, and it is the only evidence that
the row actually moved. Two limits worth saying plainly. Re-saving converts only a
key you still know — if you no longer know it, rotate it at the provider and enter
the replacement, which was the better hygiene outcome before you needed to. And
where a form preserves the stored secret instead of rewriting it, saving its other
field converts nothing; step 1 shows you exactly that, so read it after every fix,
not before.

**Which of those saves is wired today, measured at HEAD, because three are and two
are not.** `set_sync_api_key` is called from command lanes both shells reach
(`crates/kasirmu-bridge/src/sync.rs:143` and `crates/kasirmu-bridge/src/sync.rs:221`, both `Settings::set_sync_api_key`; the tablet shell reaches the second through its `update_sync_settings_data` adapter at `apps/mobile-tauri/src/commands/sync.rs:60`), from
the sync daemon (`platform/sync/src/daemon.rs:628`, `Settings::set_sync_api_key` with an `unwrap_or(false)` fallback), from terminal auth
(`crates/kasirmu-core/src/sync_auth.rs:526`) and from desktop auto-provisioning <!-- dead-ref: ok: verified 2026-10-19; :472 IS Settings::set_sync_api_key -->
(`apps/desktop-tauri/src/sync_bootstrap.rs:93`); `set_sync_terminal_secret` from the <!-- dead-ref: ok: verified 2026-10-19; cites Settings::set_sync_api_key at :93 exactly; set_sync_terminal_secret is the NEXT item of the sentence -->
pairing path at `apps/desktop-tauri/src/sync_bootstrap.rs:574`; `set_pg_sync_password` from <!-- dead-ref: ok: verified 2026-12-31; cites the set_sync_terminal_secret call at :574; the anchor word on that line belongs to the previous clause -->
`crates/kasirmu-bridge/src/sync.rs:266`. The terminal id and secret persist in one transaction: a failed write leaves the previous pairing untouched and stops bootstrap with the install still unconfigured (`CredentialResolution::LeaveUnconfigured`, `apps/desktop-tauri/src/sync_bootstrap.rs:347,580`) — it must not fall back to label minting, which would persist the URL, a label-minted key and `sync_enabled`, after which no later launch would ever re-pair; the next launch retries pairing instead. The same stop applies when registration was accepted but its credentials came back unusable — a 2xx carrying blank or whitespace/control-bearing credentials, or a body that does not parse (`registration_was_accepted_but_unusable`, `apps/desktop-tauri/src/sync_bootstrap.rs:329`): the registration already rotated the device secret server-side, so label-minting over it would mark the install configured and no later launch would re-pair. Label-mint fallback is reserved for a server that rejects registration, a transport failure, an unreadable device identity, and a terminal-row resolve error. A stored pairing the server itself refuses is repaired in place: when minting with reused stored credentials is refused with 401/403 (`mint_was_refused`, `apps/desktop-tauri/src/sync_bootstrap.rs:314`), bootstrap re-registers once under the same terminal identity, rotating the secret, and mints again; a transient mint failure (e.g. 500) never rotates a stored pairing, and a pairing registered earlier in the same bootstrap run is never re-registered, even when a later probe attempt reads it back as the stored pairing — a refusal of a secret issued seconds earlier is not a stale stored secret, so registration happens at most once per run, fresh or repair. A stored pairing is reused only when it names this device's own terminal row exactly; a pairing copied from another terminal, or stored under the device-id/hostname spelling, no longer counts as resolving — bootstrap logs the mismatch and re-pairs under the current row instead of minting claims for the wrong terminal. Reuse also requires a presentable secret: a stored secret bearing any whitespace or control character (padded or interior — only an all-blank secret reads as absent) is not reused either (`apps/desktop-tauri/src/sync_bootstrap.rs:452`); bootstrap re-pairs under the current row and persists the freshly registered secret instead of presenting a value the server refuses on every launch. When no row resolves and bootstrap mirrors the device into the global terminals table, the pairing names the row that actually covers the device after the mirror — re-resolved, so a row landed by a boot-race auto-register between resolve and mirror is adopted rather than pairing under the mirror's fresh id, which no row answers for and which the next launch would discard, rotating the secret on every boot (`mirror_terminal_row`, `apps/desktop-tauri/src/sync_bootstrap.rs:299-306`); if the mirrored row still does not resolve, bootstrap falls back to the legacy random pairing id (or label minting) instead of pairing under an unresolvable id. The legacy id itself is reused only when presentable: a stored legacy id bearing whitespace or a control character is replaced like an absent one — a fresh UUID is minted and persisted before registration (`legacy_pairing_id`, `apps/desktop-tauri/src/sync_bootstrap.rs:600-603`) — while an unreadable stored id is left untouched and bootstrap falls back to admin-key/open (label) minting rather than minting over it. A terminal-row resolve **error** is not "no row": bootstrap logs it, leaves any stored pairing untouched, and falls back to label minting rather than re-pairing over it. Likewise an accepted (2xx) registration that echoes back a different terminal id than the one requested, or that carries no device secret, is refused whole, never persisted, and never label-minted over (`CredentialResolution::LeaveUnconfigured`, `apps/desktop-tauri/src/sync_bootstrap.rs:557,565`) — the server already created/rotated a secret, so bootstrap leaves the install unconfigured and a later launch re-pairs (an absent echo still pairs under the requested id). Those three keys have a walkable ladder.
`set_rate_sync_api_key` (`platform/core/src/settings/typed.rs:961`) and
`set_lan_server_psk` (`platform/core/src/settings/typed.rs:1194`) have **no production
caller at all** — the only hits are their own definitions, the never-invoked
`set_rate_sync_api_key` facade wrapper at `crates/kasirmu-core/src/settings.rs:985`, tests and comments, and
`crates/kasirmu-core/tests/integration/credential_storage_form.rs:303` already records one of them in
those terms. So the only production write of `rate_sync.api_key` and `lan_server.psk`
is `platform/core/src/settings/typed.rs:948` <!-- dead-ref: ok: verified 2027-01-02; :948 IS the Self::set write inside set_rate_sync_api_key; the anchor literal rate_sync.api_key lives in keys.rs --> and
`platform/core/src/settings/typed.rs:1189`, inside setters nobody invokes, while both
keys are refused by the generic funnel as manager-owned. Debug builds never derive the sync URL from the attested production origin; the loopback auto-provision owns the unconfigured state. If an operator saves sync settings while bootstrap probing/pairing is in flight, the operator configuration wins and bootstrap writes nothing. Credential/body-bearing sync and desktop-link clients ignore environment/system proxies, do not follow redirects, treat 3xx as refusal, and fail closed if the hardened client cannot be built; configure the final origin directly. For those two rows this step
is a shape to copy, not a lane to walk: there is no in-app re-save to perform, so
rotate at whoever holds the value and let the lane that owns it write it. Re-run step 1
after anything in this section — it is the only evidence either way.

> **Line numbers re-derived 2026-12-26.** The tablet sync/settings bodies delegated to the
> bridge, so the `set_sync_api_key` saves above are both bridge call sites reached through
> shell adapters, and every coordinate in the two paragraphs above was re-derived against
> its symbol. Re-derive with `grep -n '\bfn <name>\b' <file>`; these move whenever the file is
> edited above them, which is the general hazard this whole section describes.

`smtp_config` is in step 1's list and is **not** written by any of those setters, so
here is the chain instead of a sentence of prose to trust:
`setSettingScoped` (`ui/src/features/settings/EmailReportSettings.tsx:563`) → `run_set_setting` in `crates/kasirmu-bridge/src/settings/core.rs:156` (tablet `run_set_setting` at `apps/mobile-tauri/src/commands/settings.rs:102`) → `merged_smtp_password_json` (`crates/kasirmu-core/src/export.rs:327`, delegating to `merged_smtp_password_json` in `crates/kasirmu-export/src/email_report.rs:393`) → `encrypt_smtp_at_rest` called at `crates/kasirmu-export/src/email_report.rs:275`. Note what that chain does and does not seal: it replaces the `password` **field of a JSON blob**, and only when a password was supplied (the guard at `crates/kasirmu-export/src/email_report.rs:272`) — a value the keep-on-blank merge merely carried over is never re-encrypted, which is the second limit above stated exactly. The merge also drops a stored optional field whose JSON type is not a non-empty string (`carriable_value`, `crates/kasirmu-export/src/email_report.rs:323`): carrying an ill-typed value forward would persist a blob that no longer deserializes, while a valid secret in the same blob is still preserved. And name the shape honestly, because the family names invite the wrong reading: the credential-sealed-inside-its-own-settings-value pattern this section recommends is live through the **portable** family (`encrypt_smtp_at_rest`, `crates/kasirmu-crypto/src/lib.rs:1211`), while the machine-bound sibling it resembles, `encrypt_smtp_password` (`crates/kasirmu-crypto/src/lib.rs:1177`), has no caller left in the
tree at all. A reader who looks for that function as the exemplar lane will not find
one; what they can follow is the seam above, and that seam is a recommendation about
an envelope shape, not a conversion any of the four surfaces above performs.

**4. What not to do.**

- **Do not hand-edit `settings.value`.** The encrypted form cannot be written by
  hand: it is produced by the setter, and a value you wrap yourself fails to
  authenticate on read — and the read path **fails closed** on any
  ciphertext-shaped value that decrypts under no known derivation, rather than
  handing it back as though it were the secret (pinned by the
  `fail_closed_*_rejects_shaped_undecryptable_bytes` tests in
  `platform/core/src/settings/tests.rs`, and for `license.api_key` by
  `sealed_api_key_refuses_ciphertext_that_fails_decryption`). Only a value with no
  ciphertext shape at all still reads as legacy plaintext. The remedy for a
  refused row is to re-save/re-activate through its owning surface, not to edit it.
- **Do not aim `kasir credential-deltas purge` at the settings table.** That lane
  walks the `setting_updated` delta ledger and its delete path belongs there; the
  live settings row is untouched by it on purpose, which is the property that makes
  the purge safe to run at all.
- **Do not bulk-rewrite values in SQL** for tidiness. Step 3 is one credential at a
  time precisely so that a mistaken save costs one credential.

---

---

## 9. Website Deploy Token (Cloudflare) — lifecycle & rotation

The marketing site (Astro, `website/`) deploys to Cloudflare Workers static assets
(`oz-pos` worker → `https://kasir.mu`) via **`.github/workflows/website.yml`
("Website Deploy")**, which runs on a push to main touching `website/**`,
`prototypes/**` or `scripts/release/wrangler-deploy.sh` (and on manual dispatch): it
gates the build, then calls `scripts/release/wrangler-deploy.sh`. **A manual deploy
still works** — `npm run deploy` from `website/` (`website/package.json:26`)
shells out to the same script.

> ✅ **A workflow deploys the website again — since 2026-09-24.** This section
> said the opposite from 08-09-26 (when `.github/workflows/website.yml` was
> retired to `attic/website.yml.bak`) until 2026-09-24, when that workflow was
> restored: it builds, runs `check:links` + `check:seo`, then calls
> `scripts/release/wrangler-deploy.sh`, so `grep -rn wrangler .github/workflows/*.yml`
> is no longer empty. The `dev-ci.yml#website` job is unchanged — PRs only
> check and build; only `website.yml` deploys, and only on push to main.
> Everything below about the token holds for both paths; what differs is *who*
> supplies it — the pipeline reads the GitHub secrets `CLOUDFLARE_API_TOKEN` /
> `CLOUDFLARE_ACCOUNT_ID`, the manual path reads the same **bare** names from `.env`
> (or the environment). No `KASIRMU_`-prefixed spelling of either exists.
>
> ⚠️ **On Windows the documented command can hang.** `scripts/release/wrangler-deploy.sh` is
> invoked as `bash ../scripts/release/wrangler-deploy.sh` — the only npm script in the repo
> that calls bare `bash`. AGENTS.md's "Running CLI Tools on Windows" section records
> that bare `bash` resolves to `C:\Windows\System32\bash.exe` (WSL), which here either
> **hangs until killed** or runs the Linux node against the Windows-built
> `website/node_modules`. <!-- dead-ref: ok: `website/node_modules` is a build artifact created by `npm ci` in `website/`, named here as the tree WSL's Linux node resolves against — not a documentation path and never committed, so it cannot resolve in a clean checkout. --> The script's own usage header shows the same form. Until it
> is changed, call it through Git's bash explicitly:
> `& 'C:\Program Files\Git\bin\bash.exe' scripts/release/wrangler-deploy.sh`. Editing the npm
> script is a code change and is deliberately not made here. The deploy authenticates
with the **`CLOUDFLARE_API_TOKEN`** GitHub Actions repo secret; `CLOUDFLARE_ACCOUNT_ID`
(the sibling secret) is not a credential — it is the account id shown in the Cloudflare
dashboard and simply names which account the token acts on.

### 9.1 Required scopes (least privilege)

- **Account → Workers Scripts → Edit** — the only permission an assets-only Worker
  needs (`wrangler deploy` of `name = "oz-pos"`): full CRUDL on the worker; no
  Zone/DNS/Pages/KV permissions required.
- Create it at **My Profile → API Tokens → Create Token** (a user token; an Account
  token under Manage Account → API Tokens also works). The secret is **shown only
  once** — copy it straight into wherever the deploy reads it from.
  `scripts/release/wrangler-deploy.sh` reads the **bare** `CLOUDFLARE_API_TOKEN` /
  `CLOUDFLARE_ACCOUNT_ID` (`:52-53`) and exits 1 without them (`:67-71`); there is no
  `KASIRMU_CLOUDFLARE_*` spelling anywhere in the tree. A GitHub Actions secret of the
  same name is exactly what the restored pipeline reads:
  `git grep -l CLOUDFLARE_API_TOKEN -- .github/workflows` now matches the LIVE
  `.github/workflows/website.yml` (its fail-fast verify step and its deploy step)
  as well as the historical `attic/website.yml.bak`. A secret that rots therefore
  fails the next website deploy in ~1s rather than waiting for a person to try.
- Optional hardening: restrict to the single account; skip Client IP filtering unless
  you accept the tradeoff — GitHub-hosted runner egress IPs change, so IP filters are
  a frequent false-failure source.

### 9.2 Expiry — how a token rots silently

- TTL is **optional** at creation. A token **without a TTL never expires on its own** —
  it stays valid until revoked, its scopes change, or the account relationship changes.
  That is exactly how this bit us (2026-08-17): no TTL, no calendar event, and nothing
  alerted when the token stopped working.
- **Observed failure mode (as it presented on 2026-08-17, when a workflow still
  deployed the site — the two job names below are retired `.bak` content, see the
  bullet after this one):** the deploy job errors with `Authentication error [code:
  10000]` / `Invalid access token [code: 9109]` on `/accounts/<id>/workers/services/oz-pos`.
  The job "fails loudly" in its own log, but **nobody is paged**: the PR-side `check`
  job (retired `website.yml`, still readable at `website.yml.bak:71`) stays green
  because it does not deploy, so the Actions list looks healthy until you open the
  `deploy` job (`website.yml.bak:144`). The live site keeps serving the last good
  build — here, the pre-portal 1-card docs hub — for ~20 failed runs before the
  outage was noticed.
- **What replaced that failure mode: a live workflow, since 2026-09-24.**
  `.github/workflows/website.yml` (`name: Website Deploy`, `:34`) deploys on any push to
  `main` touching `website/**`, `prototypes/**` or `scripts/release/wrangler-deploy.sh`
  (`:36-47`), and its first step validates the credential and fails in ~1 s when it is
  dead (`:90-131`). So a rotted token DOES have a CI surface again — that part of the
  2026-08-17 lesson is repaired. **What is still missing is a schedule:** a token that
  rots on a day with no `website/**` push is caught by nothing until someone deploys,
  which is why §9.5 still asks for a scheduled probe #2.
- **Policy:** give every token a **TTL ≤ 1 year** (Cloudflare's maximum is 10 years)
  and put the expiry date in the ops calendar. A TTL forces a deliberate review cadence
  instead of silent rot.

### 9.3 Detection (run these on any deploy suspicion)

```bash
# 1. Did the deploy run, and did it go green? (the workflow is live again since
#    2026-09-24 — `name: Website Deploy` at .github/workflows/website.yml:34)
gh run list --workflow "Website Deploy" --limit 5
# expect: a run per push to main touching website/**. A run whose first step
# ("Verify Cloudflare credentials") failed in ~1s is a dead token, not a bad build.
# An EMPTY list means nothing has been pushed to website/** since the restore —
# check the site itself (probe #3) rather than reading emptiness as health.

# 2. Is the token itself valid? (authoritative — Cloudflare's verify endpoint)
curl "https://api.cloudflare.com/client/v4/user/tokens/verify" \
  -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN"
# expect: {"result":{"status":"active"},...} with message code 10000 "valid and active"
# Note: SHORT-LIVED tokens (cfat_ prefix, e.g. dashboard quick-creates) are
# account-scoped only: /user/tokens/verify answers 401 while the token is fine.
# Probe them against their own account instead (same call the deploy gate makes):
curl "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/tokens/verify" \
  -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN"
# A cfat_ token also EXPIRES by design — prefer a regular token with a TTL ≤ 1y
# for the CI secret so the deploy never silently rots mid-cycle.

# 3. Is the LIVE site carrying the latest build? The site is served from the Worker's
#    static assets, so a stale deploy shows as old content while CI is green.
curl -sf -o /dev/null -w '%{http_code}\n' https://kasir.mu/            # want 200
curl -sf -o /dev/null -w '%{http_code}\n' https://kasir.mu/id/         # want 200
# The docs PORTAL is deliberately NOT built by the pipeline, so this one wants 404:
curl -so /dev/null -w '%{http_code}\n' https://kasir.mu/docs-portal/intro.html   # want 404
```

GitHub's secret store exposes no expiry/rotation metadata, so rely on these three
probes (fold probe #3 into the §5 poller or an uptime monitor). The fail-fast step
this section used to describe — "Validate Cloudflare deploy credentials
(fail-fast)" — was restored with the workflow on 2026-09-24 as the first step of
`.github/workflows/website.yml`, so probe #2 now runs automatically before every
CI deploy; the manual path validates at the top of `scripts/release/wrangler-deploy.sh`
(`:67-71`, exit 1 on a missing credential). Probe #3 remains the ground truth for
what actually shipped.

### 9.4 Rotation (zero-downtime, ~5 min)

1. **Create the new token first** (My Profile → API Tokens → Create Token): Account →
   Workers Scripts → Edit, **set a TTL**, note the expiry in the calendar. Copy it
   immediately — shown only once.
2. **Verify before touching GitHub:** run the §9.3 probe #2 with the new token →
   `"status": "active"`.
3. **Update BOTH consumers, or half the deploy path keeps a dead token:** the
   `.env` / environment `CLOUDFLARE_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID` that
   `scripts/release/wrangler-deploy.sh` reads (`:52-53`), AND the GitHub Actions secrets of the
   same two names (Settings → Secrets and variables → Actions) that `website.yml`
   reads. They are independent copies; rotating one leaves the other stale.
4. **Confirm with a real deploy:** either re-run the last `Website Deploy` run
   (Actions → Website Deploy → Re-run), dispatch it manually, or run `npm run deploy`
   from `website/`; then confirm probe #3 returns 200. Note the asymmetry that makes
   the GitHub-secret half easy to forget: a `website/**` push DOES deploy
   (`website.yml:36-47`), while `dev-ci.yml#website` only audits the site on PRs.
5. **Revoke the old token** (API Tokens → Roll / Delete). Two overlapping tokens
   during rotation is fine — the old one must die only after the new one is proven.

### 9.5 Prevention (so this cannot recur silently)

- **TTL policy from §9.2:** every token gets a TTL ≤ 1 year + a calendar entry. A token
  with no TTL is a standing silent-rot risk — treat it as an incident to fix.
- **Automated token-verify smoke — BUILT 2026-09-24 for the deploy path; the
  scheduled half is still missing.** `.github/workflows/website.yml` runs probe #2
  as its fail-fast first step, so every website deploy validates the token against
  Cloudflare before the build and an invalid one fails in ~1s. What is still
  absent is a `schedule` trigger: a token that rots on a day with no deploy to
  `website/**` is caught by nothing until someone deploys. The recommendation is
  unchanged — wire probe #2 into a scheduled workflow (or the §5 poller); no live
  workflow declares a schedule today, so that means writing one.
  The token is a repo secret; the verify endpoint needs no other permission.
- **Live-site poller:** probe #3 is the ground truth for "did the deploy actually
  land" — a stale page means stale assets regardless of what CI says. Add `https://kasir.mu/`
  to the §5 alert rules as a page-level check, and expect **404** on
  `/docs-portal/intro.html` (the pipeline does not build the portal).
- **Treat a stale site as an incident:** `Website Deploy` can go red again (it was
  restored 2026-09-24), so "the deploy job failed" is an alert a system can raise —
  but only for pushes that touch `website/**`. A merge that changed nothing the site
  consumes cannot refresh it, and a green PR tells you nothing about what shipped.
  Page-level monitoring of probe #3 in §3 is what closes that gap.

---

## 10. Desktop SQLite — pre-upgrade pre-flight (C11b)

The desktop and tablet stores are one SQLite file each, and **every app start runs the
migration runner before anything else** — `migrations::run` runs inside the
database-open helpers `AppState::new` calls (`open_prepared_db` on desktop, `open_store_db` on tablet), before a UI exists (desktop
`apps/desktop-tauri/src/state.rs:710`, tablet `apps/mobile-tauri/src/state.rs:502`). "Upgrading" this product therefore means "opening the
database with a newer build", and the runner is the only component that touches live data
before the app can refuse anything.

### 10.1 The snapshot the app takes for you

`platform/core/src/database/migrations.rs` copies the whole database **before it writes any
migration SQL**:

- **When** — `run` calls `snapshot_before_migration` when `will_execute_migration_sql` is
  true (`:97-99`), i.e. when at least one registered migration is unapplied (`None`) or
  drifted (a stored checksum that no longer matches, `:169-175`). A run whose only work is the
  one-time legacy-checksum `UPDATE` takes **no** snapshot: that path cannot damage user data,
  and a full copy per start is the cost that gets a feature deleted (`:153-160`).
- **How** — rusqlite's online-backup API (`conn.backup`, `:233`): a page-level copy of a live
  connection, not a raw file copy, which would race the `-wal` and miss every committed page
  still sitting in it (`:203-211`).
- **Where** — beside the database it copies, as **`<db>.pre-migration.bak`**
  (`SNAPSHOT_SUFFIX`, `:179`; the path is derived from `Connection::path()` at `:192-201`).
  For the desktop store that is `<app_data_dir>/kasir.db.pre-migration.bak`.
- **Atomic** — written under a temp name (`<destination>.<pid>.<seq>.tmp`, `:224-228`) and
  renamed into place only after the copy completed (`:239-244`), so a snapshot that fails
  midway cannot overwrite the previous good one. A leftover temp is removed first (`:232`),
  because the backup API would otherwise copy *into* an existing database.
- **Fails loudly** — a snapshot that cannot be taken is an error, not a warning; the run fails
  instead of migrating without one (`:216-217`, `:235-237`, `:241-243`).
- **No snapshot at all** for a temporary or in-memory database: `Connection::path()` returns
  `Some("")`, so there is no file to protect and no snapshot path (`:189-191`).

> ⚠️ **`<db>.pre-migration.bak` is ONE file, not a rotation.** It is replaced in place on every
> upgrade that writes SQL — unlike `<db>.backup.db`, which keeps three generations
> (`BACKUP_GENERATIONS`, `crates/kasirmu-core/src/db/mod.rs:294`). If you want history across
> upgrades, copy it somewhere else before the next one.

> ⚠️ **Budget disk space for three copies, not one.** At the moment of the rename the live
> database, the temp copy and the previous `<db>.pre-migration.bak` all exist (`:218-244`). A
> store whose database is 800 MB needs roughly 2.4 GB free.

### 10.2 Why the snapshot exists: migrations that cannot be re-run

The runner has **two** paths that execute SQL against data that already exists, and neither is
a fresh-install-only path:

1. **Drift repair** — when an already-applied migration's file no longer matches its stored
   SHA-256, the runner re-applies the script on live data rather than hard-failing
   (`:118-135`, `reapply_for_drift`).
2. **Per-statement fallback** — if that re-apply fails, `reapply_script` retries
   statement-by-statement, skipping only the statements whose effect is provably already
   present, which **gives up per-file atomicity** (`:119-125`, and the audit note at `:5-6`).

That is survivable for most of the registry and **not** survivable for the entries below, which are
nailed by the dropped/renamed source each one reads — verified in the migration SQL itself, and
incident-documented for the first of them at `init_script_re_applies_after_a_later_migration_replaces_its_seed_column` (`crates/kasirmu-core/src/migrations_tests.rs:551`, with the incident narrative at `:530-549`):

| Migration | Why re-running it is impossible by construction |
|---|---|
| `20260831_loyalty_multiplier_fixedpoint.sql` | Converts a column and then **drops the source it reads** |
| `20260906_rename_store_to_location.sql` | **Renames the tables it reads** |
| `20260911_memo_fk_restrict.sql` | Rebuilds `memos` reading `location_id`, which its successor then drops |
| `20260913_memo_locations.sql` | Rebuilds a table out of a definition it replaces |
| `20261229_boolean_check_constraints.sql` | Rebuilds 21 tables from frozen DDL; `boolean_repair_log` is created without `IF NOT EXISTS` so a drift re-apply fails closed instead of dropping later columns |

All five files are present in `crates/kasirmu-core/migrations/`. (The full measured sets are larger — `NOT_REAPPLIABLE` and `NOT_REAPPLIABLE_AGAINST_FINAL_SCHEMA` in `migrations_tests.rs` also pin exact-shape and column-drop entries; this table is the consumes-its-own-state class.) The reasoning is the SQL's
own: each is a one-shot data/rename migration whose script **consumes the state it transforms**
— `20260831` drops the `earn_multiplier` column it converted FROM; `20260906` renames two tables
(`store_profiles`, `user_store_access`) and four columns; `20260911` rebuilds both `memos` and
`memo_recipients`; and `20260913` rebuilds `memos` a second time to drop its `location_id`. The forward-only contract (DB-03, `crates/kasirmu-core/src/migrations.rs:20-37`) <!-- dead-ref: ok: verified 2026-10-19; cites the migrations.rs doc header band, not a symbol definition -->
already assigns that class to *backup-plus-forward-repair* rather than to re-apply.

**This is why an operator must not start an upgrade without the snapshot.** A migration that
cannot be re-run safely has no second attempt: the only recovery is the copy taken before the
first one.

### 10.3 Pre-flight (run before every upgrade)

1. **Quit the app completely** — not just close the window. The snapshot is taken by the app's
   own boot path, and the runner is the only writer you want on that file.
2. **Confirm where the store is.** The path is `resolve_db_path(app)` = Tauri's
   `app_data_dir()` + `kasir.db` (desktop `resolve_db_path` at `apps/desktop-tauri/src/state.rs:1295`, tablet
   `resolve_db_path` at `apps/mobile-tauri/src/state.rs:647`). The bundle identifier is `mu.kasir.app`
   (`apps/desktop-tauri/tauri.conf.json:5`), so on Windows the path is
   `%APPDATA%\mu.kasir.app\kasir.db` — **derived from those two verified inputs, not observed**;
   this runbook has no way to call the OS API. The same function copies a pre-rename store from
   `<base>/com.ozpos.app/oz-pos.db` into the new location on first boot (desktop `prepare_db_path`, `apps/desktop-tauri/src/state.rs:1313`), so an old
   install's data follows the identifier change by copy. Three shapes refuse before anything is copied or hardened, by name: an app-data path that exists but is not a directory (a stray file or broken symlink; a symlink to a directory and a missing directory are both fine), and — only while the canonical `kasir.db` is absent — a legacy `oz-pos.db` that is not a regular file (symlink, FIFO, device, directory), which is never copied through; when `kasir.db` already exists the legacy path is left untouched whatever it is. The third shape is on both shells: a canonical `kasir.db` that exists but is not a regular file (directory, FIFO, device, broken symlink, or a symlink to one) refuses as `canonical database path … exists and is not a regular file; refusing to open or migrate onto it`, so a broken link can never make the legacy migration create its target outside the hardened data directory; a missing `kasir.db` is the fresh install and a symlink to a regular database stays legitimate. The tablet has the canonical-path refusal but neither desktop-only shape yet. A non-absolute app-data resolution is refused outright; the database is never opened relative to the launch working directory. The same refusal applies to the media cache root: product-image/avatar doors refuse instead of reading, writing, or evicting under a launch-CWD-relative directory.

   Symlink qualification: a symlinked app-data directory or canonical `kasir.db` symlink-to-regular still opens, but Unix permission hardening now refuses the symlinked leaf and warns instead of chmodding the target, so its permissions are not repaired. A per-store database symlink/non-regular path refuses to open and does not count as existing, and terminal-profile load refuses a symlinked/non-regular profile file and save refuses symlinked/non-directory parents or a symlinked/non-regular final or `.tmp` profile path (valid `.bak` recovery still applies; the DB row remains canonical) — replace links with real paths to recover.


An unregistered terminal's hardware profile is keyed by the literal `unknown` identity. On the desktop, deactivating a terminal takes effect at the next startup: `resolve_startup_terminal_id` (`apps/desktop-tauri/src/state.rs:198`) does not pin a deactivated (`is_active = 0`) terminal, so LAN discovery, table leases, the hardware profile (keyed `unknown`, as for an unregistered terminal) and inventory pub/sub attribution run without the withdrawn identity, and the boot log warns `registered terminal is deactivated; not pinning terminal_id at startup`. Reactivating the row restores the pin at the next boot; deactivation does not unpin an already-running process, and the tablet boot identity has no equivalent `is_active` check yet. A bound terminal id that is blank, control-carrying, or path-shaped registers no hardware profile at startup (warning logged, id not logged) rather than falling back to the unregistered profile — check the terminal registration row if a printer does not register. If the tablet refuses to boot citing a non-absolute database/app-data directory, do not work around it by launching from another directory: the refusal prevents plugins, store databases, caches, and profiles from being read or written relative to the launch directory. Fix the app-data resolution and restart. Stale-`-shm` cleanup follows a symlinked store database to the real file's directory; a not-yet-created database path is derived lexically. Session TTL (`session.ttl_seconds`, both shells) is always bounded: surrounding whitespace is trimmed before parsing on both shells, so a padded short TTL takes effect instead of falling back; a missing, unparseable, or non-positive value defaults to 86,400 seconds (24 hours) — no value, including 0, disables session expiry — and a value above 366 days is clamped to 366 days. Cache housekeeping (LRU seeding and budget eviction) still runs each cycle when sync is disabled/unconfigured, the config is unusable or unreadable, or no timed client exists, as long as the referenced-images read succeeds; only downloads wait for a usable config. Product-image download runs only with an absolute cache directory — resolved once when the tablet shell configures its LAN/image daemons, so if none resolves at boot the download daemon stays idle until restart rather than re-resolving per cycle — a canonical http(s) sync base URL, and a usable API key; the client follows no redirects and honours no environment proxy, so the sync bearer token cannot be re-aimed after validation. At desktop startup a blank or control-carrying `COMPUTERNAME` does not shadow `HOSTNAME`, and padded values are trimmed before the terminal lookup. The interval daemons wired in each shell's `setup_daemons::configure` skip missed ticks instead of bursting on wake: after sleep or Android doze, one due sweep runs promptly and the cadence resumes at the next boundary, so a long sleep never replays hundreds of redundant sweeps against the database. Startup timing is per daemon — trash purge and audit-chain verification (hourly, both shells) sweep immediately at boot; on desktop, audit-chain verification judges the global database and each open store independently — a failed global query warn-logs (`audit chain verification (global) query failed`) and does not suppress the store checks, and a store whose query fails warn-logs without being counted as tampered, only a verified broken chain logs CRITICAL; session cleanup and memo expiry (5 minutes), audit retention (15 minutes), and desktop-only KDS health (1 minute) and topology revision retention (5 minutes) first run after one full period. Daemons delegated to other crates (sync, image push, email reports, ledger prune) keep their own scheduling and are not covered by this rule. On the tablet, a LAN event burst that outruns the client drops the oldest queued events (logged as `tablet LAN client lagged; dropped events, session continues` with the skipped count) and the session continues on the same client — lag is not a disconnect, no second client is started, and dropped events are not replayed; only a closed client channel enters the reconnect ladder from lag; the ladder waits 5 s at base, doubles after a flap to a 30 s cap, and resets to base once a session lasted at least 30 s (a 29 s session still climbs) or no peer was configured; a stored-configuration change (server address, key, noise identity, terminal id, or a cleared pairing/unreadable key or address) is detected on a 15-second recheck, ends the session, and redials at base backoff, so moving the desktop, rotating the PSK, or clearing the pairing takes effect without an app restart and a cleared pairing disconnects. Desktop image push with an unresolvable or relative app cache directory is disabled with a warning before the daemon is registered, so its absence from the daemon registry is a disable, not a death; an absolute cache dir starts the scheduler as before. Desktop sync and PG sync launchers are one-shots that start each daemon's own worker loop, so their absence from the daemon registry's dead set is completion, not a death.
3. **Free the disk** — see the 3× note above.
4. **Take an independent copy anyway.** The app's own snapshot is taken at boot, which is
   already *inside* the upgrade; an off-machine copy is the only thing that survives a failure
   before that point:
   ```bash
   # repo script: integrity check → consistent .backup → gzip → 30-day retention
   BACKUP_DIR=/backups bash scripts/db/backup-db.sh "$DB"
   ```
   (`scripts/db/backup-db.sh` usage header; `RETENTION_DAYS` overrides the 30-day default.)
5. **Note the store's current schema position**, so "forward" and "backward" are
   distinguishable after the fact:
   ```bash
   sqlite3 "$DB" "SELECT id, applied_at FROM schema_migrations ORDER BY applied_at DESC LIMIT 1;"
   ```
   (columns `id, applied_at, checksum` — `platform/core/src/database/migrations.rs:320-324`.)

### 10.4 After the upgrade

**If it succeeded**, confirm the snapshot exists and is a real database, then keep it:

```bash
ls -l "$DB.pre-migration.bak"
sqlite3 "$DB.pre-migration.bak" "PRAGMA integrity_check;"      # want: ok
sqlite3 "$DB" "SELECT id FROM schema_migrations ORDER BY applied_at DESC LIMIT 1;"
```

The app never deletes this file and never rotates it. Keep it until the new build has run
through a normal business day **and** a fresh `<db>.backup.db` exists from the new build; then
archive it off-machine rather than deleting it.

**If it failed**, the app refuses to boot — a migration error propagates out of
`AppState::new` (impl at `apps/desktop-tauri/src/state.rs:507`). Do **not** re-run the upgrade and
do not keep re-opening the app. Quit it, then restore:

```bash
kasir --db "$DB" restore --input "$DB.pre-migration.bak"
```

`kasir` is the CLI binary name (`crates/kasirmu-cli/Cargo.toml:10-12`), `--db` is the global
database flag defaulting to `./var/kasir.db` (`crates/kasirmu-cli/src/cli.rs:39-41`, the `pub db: String` arg), and
`restore --input` takes the backup path (`:68-73`). It checkpoints the WAL, closes the
connection, then hands the swap to `restore_from` — validate, stage the candidate
beside the live database **through its own write-ahead log** and verify it (before the
snapshot, so the candidate may itself be `<db>.pre-restore.db` — restoring it is the
undo path — and a crashed terminal's uncheckpointed commits come with it; a candidate
that is the live database itself, including a hard-link alias of it on Unix, is refused),
snapshot the live database, drop the `-wal`/`-shm` sidecars, atomic rename, re-verify.
A failure before the rename removes the staged candidate and leaves the live database
unswapped; a rename/re-verify failure rolls back from the snapshot. Rollback never copies over the live path in place: it copies the pre-restore snapshot byte-for-byte (unverified — it may legitimately hold the corrupt bytes that prompted the restore) to a hardened `.rollback-<uuid>` sibling, clears the live `-wal`/`-shm` failed-verify sidecars, and renames over the live path; when no live database existed it removes the half-swapped file and its sidecars. A staging or rename failure removes the temporary and the error names the snapshot as not put back.
(`run_restore` at `crates/kasirmu-cli/src/commands/backup.rs:518`, with the CLI-4 rationale at `:501-509`). It prints the candidate's verdict reason
and the pre-restore snapshot path (or that none was taken when the destination held no schema). §11 covers the boot-time request path and the rest of the
recovery surface.

---

## 11. Restore and Safe Mode (C8 S7)

### 11.1 The restore request file

A restore is **requested, not performed in-process**. The live connection is an
`Arc<Mutex<Connection>>` cloned into daemons spawned detached with no handle registry
(`apps/desktop-tauri/src/lib.rs:127-138`), so an in-process swap would fight every one of them. <!-- dead-ref: ok: :127-138 is the instance-guard acquisition block the sentence names -->
The swap therefore happens at boot, before anything opens the database.

The request is a file beside the live database:

- **`<db>.restore-request.json`** — writer `restore_prepare` (`crates/kasirmu-bridge/src/data/restore.rs:219`, and the struct it fills runs to `:305`)
  (constant `:43`); consumers `RESTORE_REQUEST_SUFFIX` at `apps/desktop-tauri/src/recovery.rs:33` and
  `apps/mobile-tauri/src/recovery.rs:38`. The suffix exists as two copies on purpose (the
  bridge's is private) and is pinned against the **consumer's own literal** by a bridge test
  (`crates/kasirmu-bridge/src/data_tests.rs:995-1002`). <!-- dead-ref: ok: verified 2026-10-19; :995-1002 is the assertion block naming Kopi Senja -->
- **Shape** — six keys: `candidate_path`, `requested_at`, `verdict`,
  `candidate_schema`, `confirmed_store_name`, `candidate_sha256`. The
  boot path re-validates everything itself, so a verdict written by an
  earlier process is never trusted — but the desktop boot path now
  **requires** the `candidate_sha256` pin: a request with no pin, or a
  candidate whose bytes changed since the restore was prepared, is
  refused rather than promoted. The mobile boot path verifies the
  same pin since `1851df0bb`, so an unpinned request is refused on
  both shells. `confirmed_store_name` is compared **exactly as written**, never trimmed (a store name may carry surrounding whitespace; reproduce it byte-for-byte or the candidate is refused at every boot); blank means none recorded and skips the check. On both shells, `verify_candidate_pin` also refuses a candidate carrying a non-empty `<candidate>-wal` or `<candidate>-journal` sidecar: the pin hashes only the main file, so an uncheckpointed WAL could promote bytes nobody confirmed, and a non-empty rollback journal means the candidate is mid-transaction or crash-torn with its pre-transaction pages outside the pinned file — checkpoint the candidate (wal) or let it finish or roll back its transaction (journal), then re-prepare. An empty regular `-journal` and a stray `-shm` without a wal hold no pages and do not refuse. On both shells a non-regular candidate sidecar (FIFO/device/directory, or a symlink to one) refuses regardless of length — it reports length zero, yet the read-only opens would block on it forever — and a non-regular `-wal`/`-journal` beside the live database likewise refuses before the request is archived, since the pre-restore snapshot opens the live database through its wal; the request stays pending, a regular sidecar of any size is untouched, and a symlink to a regular sidecar passes. On both shells the sidecar paths are derived after canonicalizing the candidate, so a symlinked candidate is checked beside its real target, where SQLite puts the sidecars, not beside the link name.

### 11.2 How a restore is requested

Two mechanisms exist, and **which one is available is not the same on the two shells.**

**A. In-app request — the preferred path. Registered on the DESKTOP shell only.**
`restore_prepare` validates the candidate, checks a typed confirmation against the candidate's
own `store.name`, requires `SETTINGS_EDIT`, and writes the request file
(`crates/kasirmu-bridge/src/data/restore.rs:219-305`). `list_restore_candidates` lists the backup <!-- dead-ref: ok: verified 2026-12-27; cites restore_prepare's body (:219-305), not list_restore_candidates (:168) -->
generations with their verdicts (`:168-195`); `restore_status` reports what is pending
(`:338-369`).

> **Re-derive this, do not trust it — it changed once already.**
> This section stated "no IPC command is registered for any of the three" until 2026-09-23,
> which was true when written and false from the commit that registered them. A census of
> registrations is one grep:
> ```bash
> grep -rn 'commands::data::\(list_restore_candidates\|restore_status\|restore_prepare\),' apps/*/src --include='*.rs'
> ```
> **Expected today: three hits, all in the desktop shell, and none at all in the tablet's.** The
> pattern is registration-only on purpose — it matches the `generate_handler!` entries and skips
> the bridge, the command bodies and their doc mentions — so it needs no file coordinate and cannot
> be invalidated by a module split. It reads the same before and after one: run against the split
> tree it answers three consecutive lines in the desktop shell's `app_builder.rs`; against the
> pre-split tree, three consecutive lines in that shell's `lib.rs`. If the COUNT or the shell
> changes, this section is stale again.
>
> This note used to spell out two file paths for the same grep. That is why it went stale on
> 2026-12-10: one of the two named a file the shell split had introduced but never committed, so
> the recipe reported zero hits for a tree that was shipping. A recipe that names no file cannot
> lag a file.
>
> **It changed once, and the block above caught it — 2026-10-07.** The count and the file were
> still right (three hits, all desktop, none mobile); the LINE numbers had moved `:971-973` →
> `:1341-1343`, which is exactly the drift the "re-derive, do not trust it" instruction exists
> for. The same pass found six more citations in §11 that a **module split on 2026-09-28** had
> invalidated: the restore surface moved out of `crates/kasirmu-bridge/src/data.rs` into
> `crates/kasirmu-bridge/src/data/restore.rs` (`restore.rs:8` records the split), leaving that
> file 786 lines where the doc quoted `:1043`, `:1075`, `:1092`, `:1152` and `:1233` — the last
> three past its own end. All six were repointed to the module they now live in, and each was
> verified to land on the named item rather than merely on an existing line.

**The three commands, and the permission each one enforces.** The gate sits on the
renderer-reachable wrapper in `apps/desktop-tauri/src/commands/data.rs`, not on the bridge
function — the wrapper is the path the renderer actually takes, and the wrapper is what the
registration sweep reads:

| IPC command | Permission | Where the gate is | What it does |
|---|---|---|---|
| `list_restore_candidates` | `SETTINGS_READ` | `commands/data.rs:144` | Lists the backup generations with their verdicts. Read-only. |
| `restore_status` | `SETTINGS_READ` | `commands/data.rs:163` | Reports whether a request file is pending. Read-only. |
| `restore_prepare` | **`SETTINGS_EDIT`** | `commands/data.rs:194` | Writes `<db>.restore-request.json` — the file the next boot promotes. **The only one that changes anything.** |

The read/write split is deliberate and load-bearing: the two reads take the **read** half of the
same family, so an operator who may *see* that a restore is pending does not thereby gain the
right to *request* one. The asymmetry is pinned by
`apps/desktop-tauri/src/commands/data_tests.rs:153-179` (`restore_status_is_readable_without_the_write_permission`)
and by the registration ledger row `("data", 10, &["DATA_EXPORT", "SETTINGS_EDIT", "SETTINGS_READ"])`
at `apps/desktop-tauri/tests/gate_audit.rs:117-121`.

> ⚠️ **What the bridge functions themselves take is NOT uniform — do not generalise from the two
> reads.** `list_restore_candidates(db_path)` and `restore_status(db_path)` take **no session
> token by design** — they are pure reads (`list_restore_candidates` at `crates/kasirmu-bridge/src/data/restore.rs:168`, `:338`).
> `restore_prepare` **does** take one: its signature is
> `(ctx, session_token, db_path, args)` and it enforces `SETTINGS_EDIT` itself at `:225-227`.
> So the wrapper gate on `restore_prepare` is not an independent second check — removing it still
> denies via the bridge, which is why `gate_audit.rs:111-116` calls the ledger row, not the
> runtime behaviour, the thing that makes the wrapper gate observable.

**Which role has to hold `SETTINGS_EDIT` to request a restore.** The permission keys are
`SETTINGS_READ` (`settings:read`, `platform/core/src/rbac.rs:479`) and `SETTINGS_EDIT` (`settings:edit`, `platform/core/src/rbac.rs:481`). Of the built-in
role presets (`platform/core/src/rbac_presets.rs`), the roles that carry `SETTINGS_EDIT` are:

| Role | `SETTINGS_EDIT`? | Evidence |
|---|---|---|
| **Owner** | yes — via the `["*"]` wildcard grant | `permissions: &["*"]` at `rbac_presets.rs:75` |
| **Manager** | yes, explicitly | `permissions::SETTINGS_EDIT` at `rbac_presets.rs:109` |
| **Admin** | yes, explicitly | `permissions::SETTINGS_EDIT` at `rbac_presets.rs:267` |
| Staff | **no** — the preset grants neither key | `builtin_roles::STAFF` at `rbac_presets.rs:176` |
| Auditor | **no** — `SETTINGS_READ` only, deliberately | `permissions::SETTINGS_READ` at `rbac_presets.rs:349` |

**COORDINATES RE-MEASURED 2026-10-25 (round 223).** Every line reference in the table above was
stale, and the verdicts were all still correct — which is the dangerous combination, because a
reader who spot-checks one citation finds nothing there and cannot tell whether the FACT or the
COORDINATE decayed. Measured at `rbac_presets.rs` HEAD: the six presets begin at :73 Owner, :79
Manager, :169 Staff, :203 Admin, :304 Auditor, :327 Custom, and the settings pair sits at :108-109
(Manager) and :233-234 (Admin), with Auditor's lone `SETTINGS_READ` at :311. The old table also
pointed Manager at :79-80, which are its `name` and `description` lines — a plausible-looking
citation that proves nothing about the permission. `check-cite-lines.py` grades only LIVE docs
under its own roots and pairs a citation with the nearest backticked symbol in a window, so a
correct line number on the WRONG fact passes it; the only defence is reading the line, which is
what this round did. Verdicts left exactly as they were: Owner/Manager/Admin yes, Staff/Auditor no.

So: **an Owner, Manager or Admin can request a restore; Staff and Auditor cannot** — and an
Auditor *can* still list candidates and see that one is pending, which is the split working as
designed. A custom role needs `settings:edit` added explicitly.

**What an operator sees when they do not hold it.** The gate denies fail-closed and the renderer
receives `{ kind: "permissionDenied", message: … }`
(`PermissionDenied` at `apps/desktop-tauri/src/error.rs:145` and `:51`; the underlying denial text is produced
in `crates/kasirmu-core/src/db/staff.rs:692-732`, e.g. `"user is inactive"`,
`"role <id> not found"`). The UI maps that kind to the localized string
**"You don't have permission to do this."** (`ui/src/utils/app-error.ts:248-249` →
`app-error-permission` in `shared-ui/locales/shared.ftl:40`; the Indonesian form is
`shared-ui/locales/shared.id.ftl:125`). A session that is not recognised at all is refused
earlier and separately, as `AppError::InvalidSession`
(`apps/desktop-tauri/src/commands/data_tests.rs:135-151`). <!-- dead-ref: ok: verified 2026-10-19; :135-151 is the permission-refusal test block -->

**The TABLET registers NONE of the three.** The tablet's `generate_handler!` lists exactly five
`commands::data` registrations — `export_data`, `import_preview`, `import_data`,
`create_backup_to` and `export_data_without_session` — and no restore command. A tablet operator
therefore still has **only the CLI path** (§11.8). This is the position this section previously
stated for both shells; it is now true for exactly one of them. Re-derive it with the same grep
above: the tablet side must return no line at all.

**Re-check every claim in this table in one command:**
```bash
python3 scripts/verify/verify-ipc-parity.py    # the repo's own parity gate; step "ipc parity" in scripts/check.sh:252
```
It cross-checks each shell's `generate_handler!` against the UI's command strings and the
registration ledger, and it is what would have caught this section going stale.

**Registered is not the same as clickable.** No React code calls any of the three:
`ui/src/api/data.ts` wraps only `get_backup_status`, `create_backup`, `create_backup_to`,
`export_data`, `import_preview` and `import_data` (`:210`–`:336`), and grepping the three
names across `ui/src` returns nothing. So on desktop the request path is **reachable over IPC**
but **has no UI caller yet** — do not send an operator looking for a restore button in
Settings → Data Management; the screen there is Backup status plus one-click snapshot
(`ui/src/features/settings/DataManagementScreen.tsx` — the live one, imported by
`ui/src/features/settings/register.tsx:7` and registered at `:31` as route `data-management` <!-- dead-ref: ok: verified 2026-10-19; cites the lazy() import at :7 and registerPage at :31 as a pair -->
with `requiredRole: 'owner'`; the same-named file under `settings/screens/` is a blank
placeholder shell). Re-derive with
`grep -rn 'restore_prepare\|list_restore_candidates\|restore_status' ui/src`.

**Why the in-app path is nonetheless the intended one.** On Android the default backup lands in
app-private storage an operator cannot reach with a file manager, so a shell is not an available
tool on that shell; that is the whole reason D5 chose a safe-mode boot consumer over an
in-process restore (`docs/plans/_done/done-manager-codebase-review-decisions.md:105-118` <!-- dead-ref: ok: a prose range in a dated record, not a symbol -->).

**B. The CLI restore** — reachable on both shells today, and it does **not** use the request
file. See §11.8.

### 11.3 What the operator sees on the next boot

The consumer runs from the setup closure **before** `AppState::new` opens and migrates the
database (desktop `apps/desktop-tauri/src/app_setup.rs:48-82`; tablet <!-- dead-ref: ok: the range names the consume_pending_restore match arm; AppState::new is cited on the line above -->
`apps/mobile-tauri/src/app_setup.rs:48-82`). It never fails the boot: every outcome is a value the
caller logs, and the app starts on the existing database either way.

| Outcome | What happened | Log line |
|---|---|---|
| `NothingPending` | No request file — the ordinary boot. | (nothing logged) |
| `AlreadyClaimed` | A request is pending but another boot holds the lock; this boot leaves it alone. | `warn`: "a restore request is pending but another boot holds the lock; leaving it alone" |
| `Restored` | The candidate was promoted before the database was opened. | `info`: "pending restore request consumed — the database was replaced before it was opened" |
| `Refused` | The request exists but was not consumed; the app boots on the existing database. The request normally stays pending; the one exception is a swap failure on either shell whose request could not be moved back, where the refusal reason names the archived `.done…` path it remains at. | `error`: "a pending restore request was refused; booting on the existing database and leaving the request in place" |

> **Where these lines live:** in a log file on the device. Both shells
> initialise logging in their `setup` closure via
> `kasirmu_logging::try_init_with_file_or_stdout(...)` — desktop
> `configure` at `apps/desktop-tauri/src/app_setup.rs:17`, and
> `configure` at `apps/mobile-tauri/src/app_setup.rs:16`, which writes hourly rolling files into the platform log
> directory — §8.6 has the per-platform table — and falls back to stdout only
> when that directory cannot be prepared. `apps/cloud-server` stays on
> `try_init_json()` (stdout) because the container already collects it.

A `Refused` reason names the failing check. Only a candidate that no longer validates carries the verdict name and the validator's own sentence (`apps/desktop-tauri/src/recovery.rs:152-161`), e.g. `candidate '<path>' is Corrupt: '<path>' failed integrity_check: ...`; a lock, request-parse, hash-pin, or promotion failure reports that error directly, with no verdict.

### 11.4 The verdict enum — never a bare bool

`CandidateVerdict` (`platform/core/src/database/recovery.rs:210-219`, re-exported by `kasirmu_core::db::recovery`) has exactly four values,
each carrying a human-readable `reason`. The wire names are spelled out rather than derived
from `Debug`, so a refactor cannot silently change what the file and the IPC surface say
(`crates/kasirmu-bridge/src/data/restore.rs:101-108`).

| Verdict | Meaning | Restorable? | What the boot does |
|---|---|---|---|
| `Acceptable` | Newest dated id matches this build's and no unknown at-or-after id is present. | yes | Promotes it. |
| `OlderButAcceptable` | Candidate is behind this build; migrations re-apply forward. Also the verdict for a candidate with **no** `schema_migrations` at all. | yes | Promotes it; the forward runner brings it up to date. |
| `NewerThanThisBuild` | Candidate carries an unknown migration dated at or after this build's newest (incl. same-day newer build), or a newer dated schema. | **no** | Refuses; this is the boot-brick path. |
| `Corrupt` | Could not be opened, or failed `PRAGMA integrity_check`. | **no** | Refuses. |

`OlderButAcceptable` is what keeps a **pre-migration snapshot restorable**
(`platform/core/src/database/recovery.rs:40-47`) — which is the reason §10 and this section
compose: the file §10 protects is a legal restore candidate under §11.

### 11.5 The pre-restore snapshot and the lock

- **`<db>.pre-restore.db`** — `PRE_RESTORE_SUFFIX`, `platform/core/src/database/recovery.rs:73`,
  path derived by `pre_restore_snapshot_path` at `platform/core/src/database/recovery.rs:1022-1024`. Taken after the candidate is staged, **before** the swap, and
  only when a live database existed, so it is the rollback source *and* the copy that survives a **successful**
  restore — it holds the database that was replaced. It is one file, replaced in place on each
  restore, not a rotation.
- **`<db>.restore-boot.lock`** — the single-consumer claim:
  `apps/desktop-tauri/src/recovery.rs:38` and the tablet twin
  `RESTORE_BOOT_LOCK_SUFFIX` at `apps/mobile-tauri/src/recovery.rs:53`.

> ⚠️ **The lock is `<db>.restore-boot.lock`, not `<db>.restore.lock`.** The design note in
> `docs/plans/_done/done-manager-codebase-review-checklist.md:112` names `<db>.restore.lock`; the constant that
> actually ships in both shells is `.restore-boot.lock`. Documenting the design name would send
> an operator to a file that never exists.

The claim is an exclusive OS advisory lock held on the open lock file
(`try_lock_exclusive`, `platform/instance-guard/src/file_lock.rs:54`), taken by
`BootLock::acquire` (`apps/desktop-tauri/src/recovery.rs:462`; tablet twin
`apps/mobile-tauri/src/recovery.rs:469`). The lock lives as long as the boot's open handle:
it is released on **every** exit path, success or refusal, and by the kernel if the process
dies. The lock file itself stays on disk on purpose; its mere existence never blocks a later
boot. Pinned on both shells by `refuses_a_double_boot_holding_the_lock`
(`apps/desktop-tauri/src/recovery_tests.rs:247-271`) and
`a_leftover_lock_file_from_a_crashed_boot_does_not_block` (`:276-290`).
The request file is re-checked *under* the claim (`request_path.is_file()`), so a request
consumed between the existence check and the lock is not consumed twice
(`apps/desktop-tauri/src/recovery.rs:128-132`) <!-- dead-ref: ok: verified 2026-12-27; :128-132 IS the re-check-under-claim comment and is_file guard; the checker anchors on archive_request from the next sentence, whose call sits at :180 -->. On both shells the request is archived **before** the swap (desktop `archive_request`, `apps/desktop-tauri/src/recovery.rs:419`, called at `:180`; tablet `archive_request`, `apps/mobile-tauri/src/recovery.rs:426`, called at `:185`): to `<db>.restore-request.json.done` while that name is free, otherwise to a unique `<db>.restore-request.json.done-<pid>-<nanos>` sibling — an earlier archived request is never overwritten or deleted. If it cannot be archived, the restore refuses before anything is swapped and the request stays pending; if the swap then fails, the request is moved back unless a fresh request occupies the path, in which case the refusal names the archived path. A non-regular candidate (FIFO/device/directory, or a symlink to one) refuses before hashing with `candidate … is not a regular file; refusing to open it`. Both shells likewise refuse a non-regular candidate or live-database `-wal`/`-journal` sidecar before archiving, leaving the request pending (desktop `refuse_non_regular_live_sidecars`, `apps/desktop-tauri/src/recovery.rs:392`, called at `:172`; tablet twin `apps/mobile-tauri/src/recovery.rs:397`, called at `:177`).

### 11.6 The one behavioural consequence: a restore is REFUSED, not queued

There is no queue, no retry loop and no background worker anywhere in this path. Two distinct
cases, and they are not the same:

- **Another live boot holds the OS lock on `<db>.restore-boot.lock`.** This boot returns
  `AlreadyClaimed`, logs the warning, and leaves the request untouched. Nothing is queued — the
  *next* boot re-attempts the whole thing, because the request file is still there. A lock file
  left behind by a killed process holds no lock and is inert, so it does not even defer a boot.
- **Another process holds the database itself** (the app is still running, a `sqlite3` shell has
  it open, a backup tool is mid-copy). `restore_from` stages the candidate through its
  WAL, snapshots the live database, deletes the `-wal`/`-shm` sidecars and renames over it
  (`restore_from` at `platform/core/src/database/recovery.rs:1146-1301`; the `kasirmu_core::db::recovery` shim supplies this build's candidate policy). Those are plain filesystem operations with
  **no retry and no wait**: a failure before the rename removes the staged candidate and
  leaves the live database unswapped, while a rename/re-verify failure — an open handle, a
  read-only directory, a permissions problem — rolls the swap back from
  `<db>.pre-restore.db` and returns an error (the `swapped` match at `platform/core/src/database/recovery.rs:1267-1300`, rollback helper `rollback_restore` at `platform/core/src/database/recovery.rs:1314-1349`),
  which the boot path reports as `Outcome::Refused`. **The restore does not wait for the other
  process to finish and does not run later.** It fails, the live database is left as it was, and
  the request stays on disk for the next boot on the tablet; on desktop it is moved back to the pending path, or, if that path is occupied or the move fails, remains archived at the path the refusal names.

### 11.7 When a restore is refused

A refusal changes **not one byte** of the live database or its sidecars — the module's stated
invariant (the `//!` module header at `platform/core/src/database/recovery.rs:22-23` <!-- dead-ref: ok: the invariant is prose in a module doc; no symbol lives there -->), pinned on both shells
(`consumes_a_request_and_restores_the_candidate` at `apps/desktop-tauri/src/recovery_tests.rs:108-146`,
`apps/mobile-tauri/src/recovery_tests.rs:89-134`).

1. **Read the request** — plain JSON beside the database, naming what was asked for and under
   which verdict:
   ```bash
   cat "$DB.restore-request.json"
   ```
2. **Read the reason** from the boot output (§11.3). It names the failing check; only a
   validation failure carries a verdict and the validator's sentence.
3. **Fix the cause, or decide not to restore.** The common cases:
   - `Corrupt` — the candidate is unusable. Choose another generation.
     `list_restore_candidates` lists every generation that exists **including** the unusable
     ones, precisely so you can read why (`crates/kasirmu-bridge/src/data/restore.rs:168-195`).
     `list_restore_candidates` is itself an IPC command on the desktop shell (§11.2), so you can
     read the verdicts without leaving the app.
   - `NewerThanThisBuild` — the candidate came from a **newer** build (including a same-day build, G6.2). Do not force it: run the
     newer build, or restore an older generation.
   - "the restore request names the relative path …" or "… a path containing '..'" — the request
     file was hand-edited or written by something else; the boot path treats it as untrusted
     input (`read_request` at `apps/desktop-tauri/src/recovery.rs:210`; the tablet twin is `read_request` at `apps/mobile-tauri/src/recovery.rs:223`).
   - "cannot open lock file …" or "cannot lock …" — the lock file could not be opened or its
     advisory lock taken (permissions, read-only volume). The request was not attempted.
   - "candidate and destination are the same file …" — the request names the live database itself as its own candidate. It passes validation (it is a valid database), so the promotion step refuses it rather than snapshotting the live database, deleting its WAL sidecars, and renaming a copy of itself over itself. The request stays in place and is not archived as done; delete it or re-prepare against a real backup generation.
4. **Abandon the request** if you are not going to retry — delete it. Nothing has happened yet,
   and deleting it is the only way to stop the next boot re-attempting the same candidate:
   ```bash
   rm "$DB.restore-request.json"
   ```
5. **Restore by the other route** if you need the data back now and the request path is blocked
   — §11.8.

### 11.8 The CLI restore (the only route on the TABLET, and the direct one on desktop)

```bash
# the app must be CLOSED first
kasir --db "$DB" restore --input "/path/to/kasir.db.backup.db"
```

It prints the candidate's verdict reason and the pre-restore snapshot path — or that none was taken when the destination held no schema (`status_line` at `crates/kasirmu-cli/src/commands/backup.rs:515`). It uses the **same** validator and the
same swap as the boot path — one `validate_candidate`, one `restore_from` — so every verdict in
§11.4 applies identically. What it does *not* do is use `<db>.restore-request.json`: it performs
the swap directly, which is why the app must be closed.

> ⚠️ **`scripts/db/restore-db.sh` is a third, weaker route and should not be used for a kasir.mu
> store.** It checks `PRAGMA integrity_check` with the `sqlite3` CLI, snapshots the live file as
> `<db>.pre-restore` (no `.db` suffix), `mv`s the candidate over the live path and drops the
> sidecars (`scripts/db/restore-db.sh:44-98`). It does **not** call `validate_candidate`, so it has <!-- dead-ref: ok: verified 2026-10-19; cites a shell function body in restore-db.sh, no Rust symbol to anchor -->
> no schema-version gate and no rollback: a newer-than-this-build candidate goes straight in and
> bricks the next boot. §4.3 documents it for the generic SQLite case; for a store, prefer
> `kasir restore`.

### 11.9 Aftermath

- `<db>.pre-restore.db` holds the database the restore replaced, on **both** outcomes. Keep it
  until the restored database has been verified in use: it is the only copy of the data the
  restore discarded. To undo a restore, restore `<db>.pre-restore.db` itself; the snapshot
  then holds the database the undo replaced.
- `<db>.restore-request.json.done` (or a `.done-<pid>-<nanos>` sibling when an earlier archive held the plain name) is the consumed request. Safe to delete once you have read it; later restores never overwrite it.
- The tablet's copies sit beside its own `kasir.db` in app-private storage
  (`apps/mobile-tauri/src/state.rs:643`, `app_data_dir()`), which is not operator-browsable. **On that shell
  the in-app request path is not merely unavailable in the UI — none of the three IPC commands
  is registered at all (§11.2)**, so the CLI in §11.8 is the only route an operator has there.
  Getting the file onto a machine where the CLI can reach it is part of the procedure.

---

> **Sections 10–11 added for C11b + C8 S7 (workstream date 2026-09-23) and NOT covered by the
> 09-09-26 audit stamp above.** Every path, file name, command and line reference in these two
> sections was read out of the source named beside it.
>
> **§11.2 was corrected on 2026-09-23 (C57) and this note is part of that correction.** It
> previously read that the in-app request trigger "has no registered IPC command today" — true
> when written, false from the commit that registered them. What is true now: the three
> commands `list_restore_candidates`, `restore_status` and `restore_prepare` are registered
> on the **desktop** shell and gated in
> `apps/desktop-tauri/src/commands/data.rs` — `SETTINGS_EDIT` for `restore_prepare` (`:228`),
> `SETTINGS_READ` for the two reads (`:177`, `:196`); the **tablet registers none of the
> three** (its five `commands::data` registrations are the export/import/backup set, with no
> restore command). Re-derive the whole census with <!-- dead-ref: ok: verified 2026-10-19; the tablet's data registrations ARE commands::data::{export_data,import_preview,import_data,…}, the five the note counts -->
> `grep -rn 'commands::data::\(list_restore_candidates\|restore_status\|restore_prepare\),' apps/*/src --include='*.rs'`
> (expect three hits, all desktop) or `python3 scripts/verify/verify-ipc-parity.py`. This is the
> second correction to this section in one day, so it is stated with its command rather than
> as a fact to be trusted.
>
> One step remains deliberately marked rather than asserted: §10.3's literal Windows path is
> derived from the verified identifier and `app_data_dir()` join, not observed by calling the
> OS API.
>
> **The 2026-10-11 citation repair note is retained as history.** The registrations move when
> commands are added, which is exactly what happened. The current census is the grep above, which
> names no file: the desktop shell registers all three and the tablet registers none, and that
> answer is the same on either side of the 2026-12-10 shell split. The three per-permission line
> numbers in `apps/desktop-tauri/src/commands/data.rs` (`:177`, `:196`, `:228`) remain exact —
> that file did not split. The old coordinates `apps/desktop-tauri/src/lib.rs:971-973` and <!-- dead-ref: ok: historical coordinate from 2026-10-11 repair -->
> `apps/mobile-tauri/src/lib.rs:644-656` are historical examples from the 2026-10-11 repair; <!-- dead-ref: ok: historical coordinate from 2026-10-11 repair -->
> they landed respectively in the LAN PSK comment and sync-wakeup loop before the split. An
> earlier revision of this note cited `app_builder.rs:85-87` and `:141-153` as though they existed
> in the tracked tree; they are coordinates of an uncommitted split and were removed on
> 2026-12-10 for that reason.

## 12. Re-verification, 2026-12-09 — scope, and one enumeration repaired

Scope: incident-deciding sections were re-derived from source; the rest was read, not re-measured.

- **Repaired, §10.2.** "`20260906` renames six tables" miscounted: two tables
  (`store_profiles` → `locations`, `user_store_access` → `user_location_access`) and four
  columns; six *renames*, not six tables. "`20260911`/`20260913` drop and recreate
  `memos`/`memo_recipients`" paired each file with one table and got the second pair
  backwards: `20260911` rebuilds **both** tables; `20260913` rebuilds `memos` again,
  without `location_id` — the "successor drops it" the table row asserts.
- **Verified true, §1–§2, §7, §11.4.** All thirteen metric names exist in source;
  `rate_limit.rs:17-20` matches the four buckets; `/health`, `/api/health` and
  `/api/v1/health` are routed (compose curls the last).
  `RETENTION_DAYS` is 90 (`apps/cloud-server/src/prune.rs:20`); compose service
  `pos-cloud-server` has **no** `container_name`; log cap `max-size: "10m"` × `max-file: "5"` is §7's 50 MB.
  `CandidateVerdict` still has those four variants, wire names spelled out.
- **Spot-checked, §8.** `OZ_ADMIN_KEY`/`OZ_API_SECRET` are `${VAR:?…}` in compose (parse-time failure);
  `OZ_DB_POOL_SIZE` defaults to 8; `OZ_HEALTH_*_MAX_FAILS` are read by the healthcheck script,
  not the Go service — the "do not set" note is right.
- **NOT re-measured:** §3–§6, the live Northflank environment (§8.5–§8.8), the Cloudflare
  token state (§9), §10.1/§10.3/§10.4, §11.1–§11.3/§11.5–§11.9 — read for internal
  consistency only. A green citation check is a floor: it catches no wrong NUMBER, which
  is how both §10.2 defects survived four prior stamps.

> last audited 27-12-26 by docs-auditor

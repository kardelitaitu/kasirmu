# unified

Container glue for the one-image deployment: Caddy on one public port,
supervisord to run the two processes, and the health checks.

- **Language:** configuration and shell · **Tier:** `apps/` (no `Cargo.toml`)
- **Source of truth:** `supervisord.conf`, `Caddyfile`, `docker-entrypoint.sh`

## What runs inside

| Process | Port | Runs as |
|---|---|---|
| Caddy (the only public entry point) | `:80` | root, so it can bind a privileged port |
| PocketBase (the licence server) | `:8080` | `ozpos` |
| `kasirmu-cloud` (sync) | `:3099` | `ozpos` |

Both application processes drop to the non-root `ozpos` user (finding DOCKER-01).
Supervisord itself runs as root only to let Caddy bind `:80`.

## Routing

The first matching `handle` in the `Caddyfile` wins, so the most specific paths
come first.

- **Denied (404) before anything else:** `/_`, `/_/*` (the admin SPA) and the
  twelve PocketBase admin prefixes `/api/{collections,backups,settings,logs,files,realtime,batch,sql,crons,admins}*`.
  These answer 404 on purpose and are NOT routed to PocketBase; reach the admin
  UI through the container's own loopback (`http://127.0.0.1:8080/_/`) via
  exec or a port-forward. Verified by `scripts/checks/check-unified-routes.mjs`
  (with a self-test and a red-proof against the pre-fix Caddyfile).
- PocketBase: `/api/v1/{license,web,admin,paddle,desktop,pairing,midtrans}/*`, then bare `/api/*` by default.
- Sync server: `/api/v1/*` (REST), `/api/sync/*`, `/api/webhooks/*`, `/api/openapi.json`, `/api/health`, `/metrics`.

One stored trap, from the file itself: PocketBase serves its admin API under bare
`/api/<route>` **with no trailing slash**. A matcher written as
`/api/collections/*` misses every call — which is why the deny list spells the
prefixes WITHOUT a trailing slash (`/api/collections*`) as well as with one.
The default `/api/*` route still goes to PocketBase and the sync server's own
paths are carved out; the deny handles sit first so the file, not caddy's
specificity sort, guarantees the refusal.

## Configuration

- Environment variables are inherited from the container. No secret is written in
  these files (AGENTS.md §4).
- One persistent volume holds both databases: `/data/kasir.db` and `/data/pb_data`.
  `--dir=/data/pb_data` keeps PocketBase inside it (finding DOCKER-11).
- TLS terminates at the platform edge for the one-deployment shape. Add a `tls`
  directive to self-manage it; `ops/gateway/Caddyfile.example` shows the shape.

## Build and check

The image is built from `ops/docker/Dockerfile.unified` (see `ops/docker/`).

```bash
bash apps/unified/test-healthcheck.sh     # exercises healthcheck.sh
bash apps/unified/healthcheck.sh          # the probe the container runs
```

## Related

- [`apps/cloud-server/README.md`](../cloud-server/README.md) — the sync process.
- [`apps/license-server/README.md`](../license-server/README.md) — the auth process.
- [`docs/operations/docker-deployment.md`](../../docs/operations/docker-deployment.md) — deployment steps.

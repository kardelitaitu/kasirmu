# kasirmu-local-api

Headless local REST API for the register. It embeds the `kasirmu-api` router
on loopback (`127.0.0.1`) and, opt-in, a keys-only TLS LAN listener, so a
merchant can run scripts against their own store.

- **Package:** `kasirmu-local-api` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc

## Purpose

Some merchants want to read their own data with curl, Python or Node. This crate
serves one store's database over a loopback HTTP API (plus the ADR-88 LAN
listener), with the same routes the cloud API uses.

It has no Tauri dependency, so a headless binary can drive it.

## Public surface

| Item | What it does |
|---|---|
| `start` / `start_with_audit` / `start_with_audit_and_keys` | Start the server (the last also mounts named-API-key verification against the global DB, bound to the served store); yield a `LocalApiHandle` that can be signalled to stop. |
| `api_keys` (`ApiKeyStore`) | Named API keys (ADR-87 D4): `kasir_` + 64 hex, SHA-256 only stored, 365-day default expiry (chosen 1–3650 days or never-expire), scoped permissions. Verification re-judges the stored identity mint-equivalently (id ≤128 bytes and identity-shaped, name and store binding exactly as mint stored them); a blank/padded/control-carrying or over-long stored id/name/binding fails closed as `CorruptIdentity` before any valid/revoked/expired outcome, answering `invalid_token` over HTTP — the verbatim-authorization cleanup path on the doors below does not make such a key verifiable. Stored expiry is judged as the instant it names (exclusive — at exactly `expires_at` the key is dead): an unparseable stored `expires_at` fails closed as expired (`token_expired` over HTTP), offset spellings are judged by instant, `NULL` never expires, and revoked outranks expired. |
| `api_key_doors` | IPC-door logic for keys: create/list/revoke/revoke-all, preset xor explicit permissions, store-scoped, audited (create is audit-fail-closed); the desktop shell gates them `settings:edit`/`settings:read` and the Settings panel is the UI. | A stored `permissions` value that is not a JSON string array does not brick key inventory: list/get metadata reports it as an empty permission list, so the row remains visible and revocable and does not hide keys in other stores. Metadata is not authorization — verification re-parses and re-validates the stored permissions and fails closed with `CorruptPermissions`, granting nothing. A parseable but ungrantable list likewise reports as an empty permission list — metadata shows the effective grant only (deduped, as verify would grant it), never a grant the key cannot exercise — and likewise never verifies. Pinned by `ungrantable_stored_permissions_list_as_none_not_a_grant`.
| `mint_token` / `mint_token_scoped` / `resolve_mint_permissions` | Mint an API token signed by the install secret. `mint_token` is the legacy wrapper (no scope claim); the desktop door resolves scope through `resolve_mint_permissions` — preset xor `full_access: true`, scopeless defaults to the `dashboard` preset. |
| `LocalApiRotateResult` | Rotation outcome returned over IPC: status plus the revoked-key count. |
| `rotate_secret` / `load_or_create_secret` | Manage the per-install signing secret. |
| `StoreAuditSink` | Writes request auditing into the served store's `audit_log`. |
| `tls_identity` | LAN TLS identity (ADR-88 D3): generate/seal/store, fail-closed load, fingerprint/PEM pairing, rotation; served via the desktop LAN doors below. |
| `lan` / `lan_doors` | Keys-only LAN TLS listener (ADR-88 Slice 4) with per-peer rate limiting, tier gate and peer/surface audit, plus the door service/lifecycle seams (`LanStatusDto`/`LanCertDto`, boot decision, atomic settings persist); wired by the desktop shell through `commands::local_api_lan` plus boot auto-start, default-off, independent of the loopback toggle. `lan_discovery` is the opt-in mDNS advertiser (ADR-88 D8): `_kasirmu-api._tcp`, neutral instance/host, bind address only, TXT exactly `v=1` + `fp` fingerprint prefix, owned by the LAN handle so it advertises only while the listener runs; failure is non-fatal and surfaces in LAN status. |
| `webhooks` / `webhook_destination` / `webhook_doors` / `webhook_sender` / `webhook_delivery` | Webhook endpoint registry store (ADR-89 D4), registration destination shape validation (D5), and the door service with tier cap, real signed ping, delivery log and dead-letter requeue (D7/D8); the delivery log has two doors — raw `list_webhook_deliveries` (store-DB only; a row naming another store's endpoint lists) and `list_webhook_deliveries_bound` (judges each row by its endpoint's bound store, hides foreign-bound rows, keeps orphaned rows whose endpoint was deleted, fetches the 200-row maximum before filtering so foreign rows cannot crowd own rows out of the caller's limit) — branch-scoped readers must use the bound door, plus the sender/delivery engine (per-send SSRF vetting, timestamped HMAC, fan-out/leases/backoff/dead-letter; outcome recording is compare-and-set on the claim identity (`delivering` + attempt count + claim lease), so a stale worker's late result cannot resurrect a finished or cancelled delivery, overwrite a reclaimed-and-re-claimed one, or fire its endpoint side effects); the desktop shell spawns the delivery daemon (boot drain, 15 s poll) and hosts the Settings panel, so a stock install delivers while the app runs. Caller-supplied store targets trim padding (empty = primary); a blank or padded bound store read off a stored key or webhook endpoint row is authorized verbatim and names no branch, so branch-scoped holders are refused while a global/legacy unrestricted holder can still clean up the corrupt row. |
| `SETTINGS_*` constants | Keys listed below. |

## Settings keys (global DB, device-level)

| Key | Meaning |
|---|---|
| `local_api.enabled` | `"1"` enables the API. Default off. |
| `local_api.port` | TCP port. Default `3099`. |
| `local_api.secret` | Per-install random hex, generated on first enable. Signs tokens and doubles as the operator admin key. |
| `local_api.store_id` | The store to serve. Unset = the primary store. |
| `local_api.lan_tls_cert` | LAN TLS chain PEM (leaf block, then anchor block) — non-exportable device row; only the anchor PEM is exported for pairing. |
| `local_api.lan_tls_key` | Sealed LAN TLS private key — deny-listed, never exported. |
| `local_api.lan_enabled` | `"1"` enables the LAN listener. Default off; started by the desktop shell (Settings LAN panel / boot) independent of `local_api.enabled`. |
| `local_api.lan_bind` | Entered private-IP bind for the LAN listener (exact bind, fail-closed, no fallback). |
| `local_api.lan_port` | LAN listen port. Default `3100` (range 1024–65535; refuses the loopback port and 9180). |
| `local_api.lan_discovery_enabled` | `"1"` enables opt-in mDNS discovery (ADR-88 D8). Default off, independent of `local_api.lan_enabled`; advertisement exists only while the LAN listener runs. |

## Invariants

- **Two listeners, separately declared.** Loopback binds `127.0.0.1` only; LAN
  (ADR-88) is a second, default-off, keys-only TLS listener on the entered
  private bind (default port 3100), never a widened loopback. Store switch /
  secret rotation restart a running LAN listener onto the new served state;
  failure stops LAN with `last_error` set and surfaces, the switch/rotation
  standing. The webhook delivery daemon (desktop-spawned, boot drain +
  15 s poll) and Settings panel are live, so a stock install delivers
  captured events while the app runs; nothing sends while it is closed.
- **One store at a time.** The store id resolves on the global DB and the file is
  opened as a dedicated WAL connection to `store-{id}.sqlite` — the same file the
  scoped Tauri commands read, so a script sees what the register shows.
- **The secret never leaves the backend** except through the dedicated mint and
  status commands. It is on the settings secret deny-list.
- **Debug never prints a destination or a sealed row.** `WebhookEndpoint`,
  `WebhookEndpointDto`, `NewWebhook`, `UpdateWebhook` and
  `ValidatedDestination` print `url` (and `secret_prefix` where present) as
  `<redacted>` — a tokenised query must not reach a log line through a stray
  `{:?}`; `host` stays as the log-safe handle. `IdentityRows` likewise prints
  only cert/key presence, never the sealed LAN TLS key row. This is Debug-only:
  the IPC wire still carries the full `url` and `secretPrefix` for the edit form.
- **Mutating requests are audited** into that store's `audit_log`.
- **CORS is fail-closed** (empty allowlist). Local scripts are not browser pages.
- `GET /api/openapi.json` serves `kasirmu_api::spec::local_spec()`, the shared
  contract; operations are tagged `x-oz-scope: "both"` plus local-only `"local"`.
- **Named keys never travel.** Backup/restore/pre-migration copies are stripped
  of key rows, and rotating the install secret revokes every live key in the
  same transaction as the secret write (ADR-87 D5). Stripping folds case-variant table names and refuses — rather than reporting zero — when a credential name is a view or delete triggers keep rows, so a copy that cannot be proven clean does not travel.
- `#![deny(unsafe_code)]` at the crate root.

## How to test

```bash
cargo test -p kasirmu-local-api
```

## Related

- [`crates/kasirmu-api/README.md`](../kasirmu-api/README.md) — the router this crate embeds.
- [`docs/guides/developer/api-reference.md`](../../docs/guides/developer/api-reference.md) — the API surface.
- [`docs/decisions/2026-09-19-adr55-server-origin-model.md`](../../docs/decisions/2026-09-19-adr55-server-origin-model.md) — local vs cloud origin.

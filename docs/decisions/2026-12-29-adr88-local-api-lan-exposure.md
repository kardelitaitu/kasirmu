---
num: 88
area: api
title: "ADR-88: Local API LAN exposure — a keys-only TLS listener beside loopback, never a widened loopback"
status: ACCEPTED (2026-12-29) — the owner queued ADR-87 Phase 3 (LAN exposure) on 2026-12-29; the defaults in this record were presented to the owner without objection the same day; implementation landed through Slice 6 plus Slice 8 verification on 2026-12-29/30 — Slice 2 `MountSurface`/keys-only Lan surface/`lan_spec`, Slice 3 TLS identity with sealed key and fingerprint pairing, Slice 4 keys-only TLS listener, Slice 5 per-peer rate limiting, peer/surface audit and the 16-in-64 handshake cap, Slice 6 desktop lifecycle (boot auto-start independent of loopback, store-switch/secret-rotation restart), Settings LAN panel with fingerprint/PEM export and rotate re-pair confirm, and the per-request D10 tier gate; LAN mode is user-reachable and documented in EXTENDING §7.8 (Slice 8 docs landing), stays default-off; Slice 8 verification landed 2026-12-30 (`28928c227` anchor/leaf identity, `2c6500ed8` recipe E2E); Slice 7 discovery landed 2026-12-30 — opt-in `local_api.lan_discovery_enabled` (default off, independent of `lan_enabled`), advertising `_kasirmu-api._tcp` only while the LAN listener runs, TXT exactly `v=1` and `fp=` plus the first 16 hex characters of the SHA-256 fingerprint, neutral instance name with no store/terminal/role/key material, advertiser failure non-fatal with the error shown in status, and discovery explicitly not authentication (clients still verify the pinned fingerprint/PEM) — slice sequence in §6
---

# ADR-88: Local API LAN exposure

**Status:** ACCEPTED (2026-12-29) — the owner queued ADR-87 Phase 3 on 2026-12-29 and the
defaults recorded here were presented without objection. This record is that decision;
implementation has landed through Slice 6 plus Slice 8 verification
(2026-12-29/30: `MountSurface` and the
keys-only Lan surface, TLS identity, the LAN listener, rate limiting and audit,
then desktop lifecycle — boot auto-start independent of loopback, restart on
served-store switch and secret rotation — the Settings LAN panel with
fingerprint/PEM export and rotate re-pair confirm, and the per-request D10 tier
gate). LAN mode is user-reachable from Settings, documented for integrators in
EXTENDING §7.8 (the Slice 8 docs landing with this note), and stays default-off.
Slice 8 verification landed 2026-12-30: the identity is now a
pathlen-0 self-signed anchor signing one leaf (exported PEM and
fingerprint are the anchor's, the anchor key is never persisted, the
leaf carries the bind/`kasirmu.local` SANs; legacy single-block rows
still load/serve with rotation as the remedy), and the integrator
recipes were run verbatim end to end. Slice 7 discovery landed
2026-12-30: the opt-in `local_api.lan_discovery_enabled` toggle
(default off, independent of `lan_enabled`, so enabling LAN never
silently starts broadcasting) advertises `_kasirmu-api._tcp` only
while the LAN listener is running, under a neutral instance name
with no store, terminal, role, or key material. The TXT record
carries exactly `v=1` and `fp=` followed by the first 16 hex
characters of the anchor SHA-256 fingerprint. Advertiser failure
is non-fatal — the listener keeps serving and status shows the
discovery error. Discovery is a convenience for finding the
register after a DHCP move, not authentication: any device on the
segment can advertise the same service type, so clients must still
verify TLS against the pinned fingerprint or exported PEM.
Final verification (2026-12-30, clean external worktree at `bdf1c2511`):
`kasirmu-api` nextest 826 passed / 5 skipped, `kasirmu-local-api` nextest
218 passed / 0 skipped, desktop `local_api`/`webhook` scoped nextest 89/89
(clean-HEAD desktop test compilation is blocked by unrelated daemon-sweep
test references whose functions exist only in uncommitted work from
another lane; the scoped run used that one file plus a `ui/dist` link), UI
`LocalApiSection` + `LocalApiWebhooksPanel` 57/57. Per-crate coverage,
twice each: `kasirmu-api` 93.55% / 93.68% lines against floor 92.6 (the
14-line delta is nondeterminism in `sales.rs`); `kasirmu-local-api` 86.52%
twice identical against floor 93.3, rising to 90.33% with the desktop
suite included — the floor is not met on these measures, was not lowered,
and the canonical workspace coverage pair remains owed (desktop compile
break above, plus load). Residuals: identities
generated before the anchor/leaf fix need rotation before recipe pairing
works; the Settings LAN panel is visually unverified; an
`await_audit_writers` counter leak can hang plain `cargo test` in
`kasirmu-local-api` (nextest process isolation masks it). Implemented refusals answer `429
rate_limited` with `Retry-After` when shed and `403 lan_tier_required` below the
D10 tier; failure summaries flush on a 15 s timer in the listener. One default is explicitly commercial and remains vetoable before it
is built into UI copy or pricing pages: the tier split in D10.

Implementation note (Slice 3): the sealed key is `settings.local_api.lan_tls_key` under
`AtRestFamily::LanTlsKey`, registered in `SECRET_KEY_DENY_LIST`; the certificate is
`settings.local_api.lan_tls_cert`, registered in `NON_EXPORTABLE_DEVICE_KEYS` only
(public pairing material, readable). Database copies strip both rows, including
case-variant/padded spellings.
**Date:** 2026-12-29
**Owner:** the owner (ruling); API/local-api lanes own enforcement
**Related:** ADR-87 (scoped integration surface; this record is its Phase 3 LAN half —
webhooks are a separate record), ADR-85 (LAN trust model), ADR-86 (TLS and transport
policy; D3 below records a narrow exception to its D4), ADR-84 (unified threat model),
ADR-75 (legacy token full access is loopback-only), ADR-81 (entitlement is the verified
payload), `crates/kasirmu-local-api/src/lib.rs`, `crates/kasirmu-api/src/lib.rs`,
`crates/kasirmu-api/src/api_key_auth.rs`, `crates/kasirmu-api/src/door.rs`,
`crates/kasirmu-lan/src/noise.rs`
**Tags:** api, local-api, lan, tls, api-keys, integrations, rate-limiting

---

## 1. Context

ADR-87 made the local API a scoped integration surface and deliberately stopped at the
loopback boundary: "LAN mode and webhooks are Phase 3, after scopes, under ADR-85/86
constraints." The use case Phase 3 answers is the integration host that is not the
register — an accounting sync on the back-office PC, a stock feed from a warehouse
machine, an e-commerce order pusher on a small server in the same shop. Today those
integrations must either run on the register itself or go through the cloud, and neither
is always acceptable in a shop that chose an offline-first register.

**Prerequisite, verified.** ADR-87 Slice 5 has landed (`5172941fa`): on grantable routes
scope replaces the install-secret admin factor, so a scoped credential writes with no
`X-Admin-Key` while a legacy token keeps that factor and terminal identity stays refused
(`crates/kasirmu-api/src/routes/write_auth.rs:7`). This was the hard prerequisite for LAN
exposure. Without it, a network-facing write would have required the script to hold the
per-install secret — the exact credential ADR-87 exists to retire from scripts — and LAN
mode would have widened the door Wave 5 closed. With it, the only credential a LAN
integration ever needs is a named, scoped, revocable `kasir_…` key (ADR-87 D4/D5), and
this record's job is to make sure nothing weaker is ever accepted on the network.

Investigation on 2026-12-29 (planning at `9a78eddb6`, every citation below re-verified
against `b00e8d716`) found the current shape and the traps a LAN listener must not fall
into:

- **Loopback is a bind, a Host guard, and a set of mount declarations — not one switch.**
  The local API binds `127.0.0.1` only (`crates/kasirmu-local-api/src/lib.rs:884`, default
  port 3099 at `:71`), refuses any request whose `Host` is not `127.0.0.1`, `localhost`
  or `[::1]` (`:362`, guard at `:423`, layered at `:968`) as a DNS-rebinding defence,
  declares `multi_tenant: false` (`:909`), empty CORS (`:912`), terminal credentials
  disabled (`:906`), and the per-install secret as the admin key (`:897`). There is no
  "bind wider" knob to turn; a LAN surface is a second listener with its own declarations,
  or it is a regression in five places at once.
- **`multi_tenant: bool` conflates three facts.** The flag on `AppState`
  (`crates/kasirmu-api/src/lib.rs:135`) simultaneously means "many tenants" (cloud sets it
  true, `apps/cloud-server/src/main.rs:1120`), "legacy writes refused" (ADR-75, enforced
  in `crates/kasirmu-api/src/read_tiers.rs:639-661`), and "not single-tenant, so
  `SCOPE_LOCAL` routes do not register" (`crates/kasirmu-api/src/lib.rs:557-572`). A LAN
  mount is single-tenant like loopback (so the daily summary should register), must
  refuse legacy credentials harder than cloud does (at authentication, not at the write
  gate), and is network-facing like cloud. No boolean value says that; reusing either
  value imports a wrong consequence silently.
- **The auth door already branches on credential shape.** `combined_auth_middleware`
  (`crates/kasirmu-api/src/api_key_auth.rs:168`) sends `kasir_…` bearers to the key
  verifier and delegates everything else to JWT validation (`:178-185`); a mount with no
  verifier refuses keys as `invalid_token` (`:187-190`), which is how the cloud mount
  rejects them today. Keys-only LAN is therefore a branch-order change at a door that
  already exists, not a new auth system — but the delegation arm is exactly what must not
  survive onto the LAN mount, because every JWT class (legacy full-access, scoped,
  terminal) would otherwise be one header away from the network.
- **The admin tier has a dev-open trap.** `admin_key_authorised`
  (`crates/kasirmu-api/src/routes/tokens.rs:133`) returns `true` when no admin key is
  configured (`:137-139`, "dev mode"), and the admin sub-router — terminal register/
  revoke, token revoke/revoke-all, tenant plan, settings read/write — sits behind it via
  `require_admin_middleware` (`crates/kasirmu-api/src/lib.rs:421-448`,
  `crates/kasirmu-api/src/door.rs:190`). On loopback this is backstopped by the
  always-generated install secret and the empty-secret start refusal
  (`crates/kasirmu-local-api/src/lib.rs:844-856`). On a network mount, "the admin routes
  are present but gated" means one configuration slip — a `None` admin key, an empty
  secret — converts directly into unauthenticated settings and plan writes from the LAN.
  The public mint (`POST /api/v1/tokens`, `crates/kasirmu-api/src/lib.rs:413-415`) is the
  same class of hazard: it authenticates from its body, so its presence on LAN is a
  credential-guessing and credential-minting surface that no integration needs.
- **The cloud rate limiter's client-IP logic is wrong for LAN by design.** Since the
  CLOUD-RATELIMIT-XFF-KEYED-01 fix, `client_ip`
  (`apps/cloud-server/src/rate_limit.rs:455`) trusts the peer address when it is public
  and falls back to `X-Forwarded-For` / `X-Real-IP` when the peer is loopback or
  private (`:437-483`) — correct behind the deployed reverse proxy, where a private peer
  *is* the proxy. On a LAN listener every peer is private and there is no proxy, so
  reusing that logic would let any LAN caller rotate `X-Forwarded-For` and mint itself
  unlimited fresh rate-limit buckets. LAN limiting must key on the socket peer and ignore
  forwarding headers entirely.
- **TLS exists only as a client.** The workspace pins `rustls` 0.23 with the `ring`
  provider, `std`, `tls12` and `logging` (`Cargo.toml:178`), used client-side with native
  roots for direct-Postgres sync (`platform/sync/src/pg_transport.rs:626-644`, explicit
  `ring::default_provider()` at `:638`). `tokio-rustls` 0.26.4 is in `Cargo.lock` only
  transitively (hyper-rustls, tokio-postgres-rustls, lettre); it is not a direct
  dependency of any crate that would serve, and `kasirmu-local-api` depends on neither it
  nor `rustls`. There is no `rcgen` and no `aws-lc-rs` anywhere in the lockfile. A TLS
  listener is therefore new dependency surface — one new crate (`rcgen`) plus a promotion
  (`tokio-rustls`) — and must not drag in a second crypto provider.
- **The shop already has a LAN channel, and it is not this.** Terminals talk over
  `kasirmu-lan`: Noise XXpsk3 (`Noise_XXpsk3_25519_ChaChaPoly_SHA256`,
  `crates/kasirmu-lan/src/noise.rs:71`) on port 9180
  (`apps/desktop-tauri/src/setup_lan.rs:1144,1163`), where the PSK is the shop boundary and
  identity inside it is asserted-then-bound (ADR-85 D1–D4). That channel carries leases,
  KDS and delta broadcast between the shop's own terminals. An integration host is not a
  terminal, must never hold the shop PSK, and gains nothing from asserted identity; the
  two surfaces share a network and nothing else.
- **Discovery precedent is a warning, not a template.** The legacy mDNS advertiser
  (`crates/kasirmu-core/src/sync/lan_discovery.rs`, `mdns-sd` 0.23 at `Cargo.toml:187`,
  optional `lan-mdns` feature in `crates/kasirmu-core/Cargo.toml:39-45`) publishes
  `_oz-pos._tcp.local.` with TXT records carrying `terminal_id`, `role` and `tcp_port`
  (`lan_discovery.rs:9-12,29`). That is terminal-finding metadata broadcast to the whole
  segment. An integration API advertiser that copied the shape would broadcast shop
  identity to anyone who asks; if discovery exists at all, its TXT payload must be
  near-empty.
- **Useful pieces already exist.** The door limits — 2 MiB body cap, 30 s request
  deadline, 64 in-flight shed, 10 s header-read timeout, 64-header / 64 KiB header caps,
  connection ceiling with shedding (`crates/kasirmu-api/src/door.rs:59-124`, loopback
  serves at 128 connections, `crates/kasirmu-local-api/src/lib.rs:984`) — are mount-
  agnostic and reusable. The write-audit hook already carries `key_id`
  (`crates/kasirmu-api/src/api_audit.rs:47,89-110`) but no peer address or surface. The
  default-route local-IP trick (UDP connect to `8.8.8.8:80`, read `local_addr`, degrade
  to loopback) already exists in `crates/kasirmu-bridge/src/health.rs:114-137`. Sealed
  settings have a family registry — `AtRestFamily` in `crates/kasirmu-crypto/src/lib.rs:1348`
  with `LocalApiSecret` and `LanPsk` precedents — and a deny-list / non-exportable
  mechanism (`platform/core/src/settings/keys.rs:232,312,626`) that `local_api.secret`
  already rides.

## 2. Threat analysis

Actors are ADR-84's, specialised to a shop LAN. The register's network is assumed
hostile-adjacent: customer Wi-Fi on the same segment, a compromised phone, a former
employee's laptop that still knows the Wi-Fi password, and the shop's own terminals are
all on it. "Inside the LAN" is not a trust level in this record; it is merely reachability.

- **LAN attacker, no credentials** (ADR-84's LAN attacker without the PSK). Can reach the
  listener, open TLS connections, and send arbitrary requests. Must learn nothing beyond
  "a TLS service exists here" — no store name, tenant, version, route inventory or
  credential oracle — and must not be able to exhaust the register (connection, handshake
  and request floods are availability attacks on the till, not just on the API) or guess
  credentials at unbounded rate. A `kasir_…` key is 256-bit (ADR-87 D4), so guessing is
  futile *if* the failure rate is bounded and failures are visible; an unbounded,
  unaudited failure path would still be a free oracle for testing stolen key material.
- **Passive sniffer / active man-in-the-middle on the segment.** Plain HTTP would hand
  every key and every sales record to anyone who can ARP-spoof the switch, which on shop
  hardware is anyone. TLS with a self-signed certificate stops the passive case outright;
  the active case is stopped only if the integration actually verifies — by pinned
  fingerprint or exported certificate — which is why D3 makes verification material a
  first-class UI artefact and the docs must never teach `-k` / `verify=False`. An
  integrator who disables verification has re-created plain HTTP with extra steps; the
  product's duty is to make the verifying path the easy path.
- **PSK holder / compromised or departed terminal** (ADR-85's stronger variant). Holds
  the shop boundary secret for the terminal channel, can assert a device identity there,
  and can reach the LAN listener like anyone else. Must gain nothing on the API surface
  from the PSK: no key minting, no settings, no read. This is the concrete reason D9
  forbids merging the surfaces — if integration auth ever accepted PSK-derived material,
  every tablet in the shop would silently become an integration credential with whatever
  scope that implied, and PSK rotation (ADR-85 D5, the only revocation that channel has)
  would become an integration outage.
- **Compromised integration host / stolen key.** The realistic worst case: the accounting
  PC is breached and a live key is taken. The blast radius must be exactly the key's
  scope (ADR-87 D6/D7 census — an accounting key reads, it does not write settings, mint
  users or publish topology, because those routes are never-grantable *and*, per D5,
  mostly absent from this mount), revocation must be one operator action effective on
  the next request (ADR-87 D4: no positive auth cache), and the audit trail must show
  which key, from which peer address, on which surface, did what (D7). A key is also
  store-bound (ADR-87 D4), so a stolen key cannot be re-pointed at another branch by
  switching the served store.
- **Browser on the LAN** (DNS rebinding, CSRF-shaped abuse). A web page in any browser
  on the segment can be steered at the register's address. It cannot present a
  `kasir_…` key it does not have, but it can probe, and — if CORS ever allowed an origin
  or the Host guard were absent — read responses same-origin with the attacker's page,
  the exact failure the loopback Host guard exists to prevent
  (`crates/kasirmu-local-api/src/lib.rs:347-362`). CORS stays empty and the Host
  allowlist stays narrow (D5); there is no browser integration story in v1, matching
  ADR-87's rejection of browser CORS dashboards.
- **Local process / restore transplant.** Unchanged from loopback in kind: a local
  process that can read the database file already has the data (ADR-84 residual), and a
  restored backup must not transplant credentials into another install (ADR-87 D5 for
  keys; D3 applies the same rule to the TLS private key, whose transplant would let a
  restored copy impersonate the original register to every pinned integrator).
- **Misconfiguration by the operator.** The most likely incident is not an attack: it is
  LAN mode enabled on the wrong interface (the customer-Wi-Fi-facing one), bound wider
  than intended, or left on after the integration is retired. Defaults must therefore be
  off, narrow and explicit (D2), the UI must state in plain language who can now reach
  the register, and disabling must be one toggle that actually closes the listener.

Out of scope, named so they are not silently assumed: internet exposure (port-forwarding
the LAN listener is an operator act this record neither supports nor can prevent; the
UI copy says so), per-integration-IP allowlisting (a possible later slice; keys plus
rate limits are v1), mutual TLS client certificates (key scope is the identity; see
rejected alternatives), and IPv6-first shops (ULA binds are accepted by D2's validation,
but discovery, recipes and testing are IPv4-first in v1).

## 3. Decision

**D1 — LAN is keys-only; every JWT class is refused before JWT validation.** On the LAN
mount, the only accepted credential is a named `kasir_…` API key. A bearer that does not
carry the `kasir_` prefix — legacy full-access token, scoped token, terminal token,
garbage — is refused `401 invalid_token` at the auth door *before* any JWT parsing,
signature check or revocation lookup, so the LAN surface never becomes an oracle for
token validity and a token minted for loopback or cloud gains nothing by being replayed
at the network address. This is stricter than the cloud mount (which refuses keys and
accepts JWTs) and stricter than loopback (which accepts both); the three mounts'
credential sets are deliberately disjoint where it matters. Key verification itself is
unchanged from ADR-87 D4: hash lookup in the global DB, store binding fail-closed,
revoked/expired distinct, unknown/wrong-store indistinguishable, no positive cache.
Scope enforcement is likewise unchanged: `READ_KEY_MAP` / `WRITE_KEY_MAP` decide what a
key may do, exactly as on loopback, including the daily summary (`SCOPE_LOCAL` registers
on LAN because LAN is single-tenant; see D4). There is no LAN-specific scope vocabulary.

**D2 — A separate listener, toggle and port; bind one entered private IP, never
`0.0.0.0`; fail closed at save.** LAN mode is a second listener beside loopback, not a
rebind of it: loopback keeps `127.0.0.1:3099` and its existing behaviour whether LAN is
on or off, and the two can be enabled independently. Settings, on the global DB beside
the existing `local_api.*` family: `local_api.lan_enabled` (default off),
`local_api.lan_bind` (an entered IP literal), `local_api.lan_port` (default 3100).
The bind value must be a private IP literal — RFC 1918 IPv4 or IPv6 unique-local —
entered or confirmed by the operator. The settings UI *suggests* the default-route
address (the UDP-connect trick, `crates/kasirmu-bridge/src/health.rs:114-137`) as a
prefill the operator can accept or replace; the suggestion is never silently adopted,
because the default-route interface is not necessarily the shop-LAN interface and the
whole point of an entered literal is that a human chose the segment. The listener binds
exactly that address and no other: never `0.0.0.0`, never `::`, never "all private
interfaces". Loopback, unspecified, multicast, link-local (zone-id ambiguity) and public
addresses are refused. Validation is fail-closed at save: enabling with an invalid bind,
a port outside `1024..=65535`, a port colliding with the loopback port or 9180, or a
bind address not currently assigned to a local interface refuses the save with the reason
named, and persists nothing partial. The same validation re-runs at listener start; if
DHCP has moved the register and the entered address is no longer local, LAN mode fails
closed and surfaces the error in Settings — it does not fall back to another interface,
a wider bind, or plain HTTP. Changing bind or port restarts the LAN listener only;
loopback and the terminal channel are untouched.

**D3 — Self-signed TLS via `rcgen`; fingerprint pairing; the ADR-86 D4 exception.**
The LAN listener speaks TLS only; there is no plain-HTTP LAN mode and no redirect
listener. The certificate is self-signed, generated on first enable by the new `rcgen`
dependency, served through `tokio-rustls` promoted to a direct workspace dependency with
the `ring` provider selected explicitly (`builder_with_provider`, the
`platform/sync/src/pg_transport.rs:638` precedent) — not `aws-lc-rs`, which stays out of
the lockfile, so the tree keeps one crypto provider. TLS 1.2 is the floor. Subject
alternative names are exactly the bind IP and `kasirmu.local`; no store name, tenant or
terminal identity appears in the certificate. Validity is five years; rotation is a
manual, audited operator action in Settings (generate a fresh keypair and certificate),
with expiry warnings at 90 and 30 days and a fail-closed refusal to start LAN mode on an
expired certificate rather than serving one integrators will be trained to click past.
If the bind IP changes so it is no longer in the SAN list, LAN start refuses with the
remedy named (rotate) instead of serving a name-mismatched certificate.

The private key is sealed in encrypted settings under a new `AtRestFamily` variant
(beside `LocalApiSecret`, `crates/kasirmu-crypto/src/lib.rs:1348`), deny-listed from raw
read doors and non-exportable (`platform/core/src/settings/keys.rs:626` mechanism), so it
never travels in a `.kasirpkg`, a settings export or a peer sync. Restore wipes the key
and certificate and regenerates on next enable — the ADR-87 D5 transplant rule applied
to server identity: a restored install is a new server and must present a new
fingerprint. Pairing is by SHA-256 fingerprint of the anchor certificate DER (implementation note above; D3's single-certificate wording is superseded by the anchor/leaf shape), displayed in
Settings grouped for visual comparison, plus an exportable certificate PEM (copy /
download from the same panel; the certificate is public material). The worked recipes
ship with the feature and verify properly: `curl --cacert kasirmu-lan.pem`,
Python `verify="kasirmu-lan.pem"`, Node `ca: fs.readFileSync(...)` — and, for clients
that pin instead, the fingerprint. No shipped doc, recipe or error message ever suggests
disabling verification.

This is a recorded, narrow exception to ADR-86 D4 ("certificates are validated, never
bypassed; pinning is not currently used"). ADR-86 governs the install as a *client* of
cloud origins, where platform roots exist and bypass would be silent downgrade. A LAN
listener has no public CA to issue for a private address; the alternatives are plain
HTTP (rejected: keys and sales data sniffable by the whole segment) or no LAN mode.
The exception is therefore: a self-signed server certificate is permitted *only* on this
listener, *only* with fingerprint/PEM verification material surfaced to the operator,
and it creates no accept-invalid switch anywhere in our own client code — ADR-86 D4
stands everywhere else, including for any future client of this API that we ship.

**D4 — `MountSurface::{Loopback, Lan, Cloud}` replaces the `multi_tenant` boolean.**
The mount declares what it is, once, at router construction, and every mount-dependent
behaviour matches on the enum exhaustively — a fourth surface cannot compile until each
decision point has answered for it. The mapping that today hides inside one boolean
becomes explicit:

| Behaviour | Loopback | Lan | Cloud |
|---|---|---|---|
| Tenancy | single | single | multi |
| Credentials | JWT + `kasir_…` keys | `kasir_…` keys only (D1) | JWT only; keys refused |
| Legacy-token writes | per ADR-75 / ADR-87 D9 stages | n/a — refused at auth | refused at write gate |
| `SCOPE_LOCAL` routes (daily summary) | registered | registered | absent (404) |
| Admin sub-router + public mint | present | absent by construction (D5) | present |
| OpenAPI document | `local_spec`, public on loopback | `lan_spec`, key-gated (D5) | base/cloud spec |
| CORS | empty | empty | configured allowlist |
| Rate limiting | door limits only | door limits + per-peer buckets (D6) | existing cloud limiters |

`multi_tenant` is deleted, not deprecated: its three conflated meanings (tenancy, legacy
write policy, `SCOPE_LOCAL` registration) each become a named match arm, and the census
tests grow a per-surface route table so a route registered on the wrong surface fails
the build the way an unclassified mutating route already does (ADR-87 D6).

**D5 — Subtract by construction: no admin router, no mint, key-gated spec, empty CORS,
narrow Host.** On the LAN mount the admin sub-router (terminals, token revoke, tenant
plan, settings) and the public mint (`POST /api/v1/tokens`) are not registered at all.
Requests to those paths answer `404` like any unknown path — not `401`, not `403` —
because a route that does not exist cannot be reached through a configuration slip, and
the `admin_key_authorised(None)` dev-open trap (`routes/tokens.rs:137-139`) becomes
unreachable on this surface rather than merely backstopped. There is likewise no public
health route: liveness for an integrator is an authenticated read, and an unauthenticated
probe learns nothing, not even that the service is kasir.mu. The OpenAPI document is a
new `lan_spec` — the `local_spec` operation set (`crates/kasirmu-api/src/spec/mod.rs:128`)
re-stamped for this mount (`x-legacy-full-access` false everywhere, `x-admin-key` false
everywhere because scope is the only factor, server URL the LAN bind) — served only to a
valid key, since the route inventory is reconnaissance material on a network surface
even though it is public on loopback. CORS is the empty allowlist, same as loopback
(`crates/kasirmu-local-api/src/lib.rs:912`): no browser origin may call this API, and
preflights get nothing. The Host guard mirrors loopback's: only the bind IP literal and
`kasirmu.local` (with optional port) are accepted as `Host` / `:authority`; anything
else is refused before routing, so a rebound name cannot make a LAN browser treat
responses as same-origin.

**D6 — Rate limiting keys on the socket peer, ignores forwarding headers, and bounds
the handshake.** Two per-peer-IP token buckets, both keyed on the TCP peer address from
`ConnectInfo` and nothing else — `X-Forwarded-For` and `X-Real-IP` are ignored entirely
on this mount, for the reason §1 gives: every LAN peer is private, so the cloud
limiter's proxy logic would hand bucket rotation to the caller. The first bucket runs
before authentication on every request (default shape: burst 60, refill 300/minute —
generous for an accounting poller, fatal to a scanner) and sheds with `429` +
`Retry-After`. The second, stricter bucket counts authentication failures only (default:
20 failures per 5 minutes per peer), so credential probing throttles hard while a
legitimate integration with a revoked key fails visibly instead of hammering; successes
do not consume it. Bucket state is bounded (stale peers swept, map capped) so the
limiter itself is not a memory-exhaustion door. Below HTTP, the TLS handshake has its
own deadline (5 s) and a concurrent-handshake ceiling, so slow-loris handshakes cannot
park unbounded tasks; above it, the existing door limits apply unchanged in kind — body
cap, request deadline, header timeout and caps, in-flight shed
(`crates/kasirmu-api/src/door.rs:59-124`) — with a LAN connection ceiling of 64,
tighter than loopback's 128 because the flood source is now the whole segment. The
accept loop is the door's, extended to terminate TLS; `axum::serve` defaults are not
reintroduced on this mount either.

**D7 — Audit carries peer and surface; security events aggregate, never vanish.**
Write-audit rows gain the peer IP and the mount surface beside the existing `key_id`
(`crates/kasirmu-api/src/api_audit.rs:47`), so "which key, from where, over which
surface" is answerable after the fact — the difference between a stolen key used from
the accounting PC and the same key used from an unknown address is the incident. Reads
are not write-audited (unchanged), but LAN security events are: LAN enabled/disabled,
bind or start failure, certificate generated/rotated, discovery toggled, and
authentication-failure bursts. Failure events are throttled by aggregation — first
failure in a window recorded immediately, the window's remainder folded into a summary
carrying count, peer and first/last timestamps — because an unthrottled per-attempt
audit write is itself a denial-of-service and log-flooding vector, while ADR-84 D8's
rule that security events are never rate-limit *dropped* is honoured by the count: the
record shows how many, never a silent gap.

**D8 — Discovery is opt-in, default off, and near-empty.** A separate toggle,
`local_api.lan_discovery_enabled` (default off, independent of `lan_enabled` so turning
LAN on never silently starts broadcasting), advertises `_kasirmu-api._tcp` via `mdns-sd`
— a new advertiser in the local-api crate, not an extension of the legacy terminal
advertiser (`crates/kasirmu-core/src/sync/lan_discovery.rs:29`) and not its service type.
TXT records carry exactly two facts: protocol version and a fingerprint prefix (enough
for a client that already pinned the full fingerprint to recognise its register, not
enough to learn anything new). No store name, tenant, terminal id, role or key material
is broadcast — the contrast with the legacy TXT payload (`lan_discovery.rs:9-12`) is the
point. Discovery is a convenience for finding the register after a DHCP move; it is not
an authentication input, and a client must still verify TLS against its pinned
fingerprint or exported PEM regardless of what mDNS claims, since any device on the
segment can advertise the same service type.

**D9 — Never merge with the `kasirmu-lan` Noise PSK channel.** The integration surface
and the terminal channel (ADR-85) share a network and a port number space, and nothing
else: different listener (3100 vs 9180), different credential (scoped `kasir_…` key vs
shop PSK), different identity model (named, revocable, audited key vs asserted device
id), different lifecycle (key revocation vs PSK rotation). No integration credential is
derived from, checked against, or exchangeable for PSK material; the integration never
receives the shop PSK; a terminal never receives an API key by virtue of being a
terminal. Either surface can be disabled, rotated or revoked without touching the other.
Any future feature that wants terminal-grade authority over HTTP, or integration-grade
scopes inside the Noise channel, is a new decision record, not a configuration of this
one — ADR-85's open per-terminal-identity question (its Q1) is not answered by smuggling
API keys into the peer channel, and this record's keys-only rule is not weakened by
smuggling the PSK into HTTP.

**D10 — Tier default: LAN read on every paid plan, LAN write Pro and above — commercial
default, owner may veto.** ADR-87 deliberately left tier gating undecided; for LAN
exposure the default recorded here is that enabling LAN mode with read-scoped keys is
available on every paid plan (`plus`, `pro`, `premium`, `enterprise`), while keys whose
scope includes any grantable write key require `pro` or above, and the free plan cannot
enable LAN mode at all. Loopback behaviour and pricing are unchanged by this record.
Enforcement reads entitlement from the verified payload (ADR-81), fail-closed on unknown
or lapsed state, and applies at enable/save time and again per request, so a downgrade
takes effect without waiting for a restart: on downgrade below Pro, write-scoped keys
refuse `403` naming the tier remedy while reads continue; on lapse to free, the LAN
listener refuses and Settings says why. **This is a commercial default, not a security
requirement**: it was presented with the Phase 3 defaults and not objected to, but the
owner may veto or reshape it (all-paid, Pro-only, unmetered) before Slice 6 builds it
into UI copy and any pricing page repeats it. If vetoed, D10 is amended in place and the
enforcement point moves with it; no other decision in this record depends on where the
line is drawn.

## 4. Alternatives rejected

- **Widen the loopback listener** (bind `0.0.0.0` / a LAN address on port 3099 behind a
  flag). One flag would have to flip the bind, Host guard, credential set, admin-router
  presence, spec exposure and rate limiting in lockstep, and every missed flip is a
  silent exposure of exactly the surface loopback's declarations were protecting.
  A separate listener makes each surface's posture independently reviewable and lets
  loopback keep working, unchanged, while LAN is experimented with.
- **Plain HTTP on LAN, TLS optional.** Optional TLS is plain HTTP in practice: the first
  integrator who hits a certificate prompt disables it, and every key thereafter crosses
  the segment in cleartext. ADR-86 D3 already rules plain HTTP a loopback exception, not
  a deployment mode; LAN is not loopback.
- **Accept scoped JWTs on LAN** (only legacy/terminal refused). Scoped tokens are
  short-lived and mintable over HTTP; accepting them reintroduces the mint surface, the
  admin-key factor behind it, and a second credential lifecycle to audit, for no
  integrator benefit over a named key. Keys-only is one credential, one revocation
  story, one audit identity.
- **Reuse the shop PSK or the Noise channel for integrations.** See D9: it would make
  every terminal an integration credential, couple revocation to PSK rotation, and
  import asserted identity into a surface whose whole value is named, scoped identity.
- **Mutual TLS client certificates as the credential.** Strong, and a certificate-
  lifecycle burden (issuance, renewal, revocation, per-client support) that small-shop
  integrators will route around; scoped keys already give naming, least privilege and
  one-click revocation. Revisit only if a real integrator demands it.
- **A public-CA certificate via a kasir.mu subdomain / DNS challenge.** Requires the
  register to hold DNS credentials or a cloud-mediated issuance flow, leaks shop
  existence into certificate-transparency logs, and breaks offline. Fingerprint pairing
  is the honest local answer.
- **Per-IP allowlisting as the v1 control instead of keys.** Addresses on a shop LAN are
  DHCP-assigned and spoofable at L2; an allowlist is defence-in-depth for later, not an
  identity. Keys first.
- **Browser CORS dashboards on LAN.** Rejected in ADR-87 and again here: a browser
  surface needs origins, preflights and a session story, each a new door. Scripts and
  servers are the integration shape.

## 5. Consequences and residuals

- An integration on another machine in the shop becomes a supported shape: named key,
  least-privilege scope, TLS with verifiable identity, audit that names key, peer and
  surface. The register's loopback surface and terminal channel are untouched, and LAN
  mode off (the default) is byte-for-byte today's posture.
- The shop network becomes part of the register's attack surface the moment the toggle
  is on. Rate limits, door limits and keys-only auth bound that surface, but a LAN
  attacker can still consume the bounded resources, observe that a TLS service exists,
  and — if discovery is enabled — learn a fingerprint prefix. Segment hygiene (separate
  customer Wi-Fi) remains worth recommending in the UI copy; it is no longer load-bearing
  for confidentiality.
- Certificate lifecycle is new operational surface: five-year validity, manual rotation,
  fingerprint re-pairing on rotation/restore/bind-change, expiry warnings. Every one of
  those moments breaks integrations until re-paired, by design; the UI must say so
  before the operator confirms, or support will teach people to disable verification.
- Two new dependencies (`rcgen`, direct `tokio-rustls`) enter the desktop build. Both are
  small, single-purpose and `ring`-aligned; the supply-chain cost is recorded here so it
  is a decision, not a surprise in a lockfile diff. `aws-lc-rs` stays out.
- `MountSurface` touches every mount-dependent branch in `kasirmu-api` and both
  embedders. That refactor is the riskiest slice mechanically (cloud and loopback must
  not change behaviour), which is why it lands before any LAN code and is pinned by
  per-surface census tests.
- Residuals, named: no per-IP allowlist in v1; no client-certificate option; IPv6 is
  accepted by validation but recipes/discovery/testing are IPv4-first; `kasirmu.local`
  resolution depends on the client's mDNS stack and the bind-IP SAN is the reliable path;
  an operator who port-forwards 3100 exposes the surface to the internet against this
  record's intent, mitigated only by keys, TLS and rate limits; tier gating (D10) is a
  vetoable commercial default, and until Slice 6 no pricing surface may claim it.
- Webhooks, the other half of ADR-87 Phase 3, are not decided here and gain nothing
  from this record except a precedent: outbound delivery will need its own destination
  policy, signing and retry record.

## 6. Slice sequence

Estimates are from the 2026-12-29 Phase 3 investigation, rounded; total roughly
38–54 h. Each slice is test-first (red before green, refusal paths asserted, not just
happy paths), ends verified and committed, and leaves LAN mode still default-off and
unreachable until Slice 4 — no slice ships a half-open listener.

1. **This ADR.** Record, supersession notes (§7), decisions-README row. Test strategy:
   every file:line citation re-verified against the tree the ADR lands on; frontmatter
   and index generation checked the way ADR-87's were. 2–3 h.
2. **`MountSurface` refactor.** Replace `multi_tenant` with the enum (D4) across
   `kasirmu-api`, local-api and cloud embedders; per-surface route census. Test
   strategy: existing loopback/cloud suites green unchanged (behaviour-preservation is
   the assertion), new census pins each surface's route table including `SCOPE_LOCAL`
   presence/absence, mutation-check that flipping a match arm fails a test. 6–8 h.
3. **TLS identity.** `rcgen` + `tokio-rustls` promotion, `ring` provider pinned,
   generate/seal/store keypair under the new `AtRestFamily`, deny-list + non-exportable
   registration, fingerprint + PEM export, rotation, restore-wipe. Test strategy:
   sealed-at-rest and export-exclusion pins in the style of `local_api.secret`'s,
   SAN/validity assertions on the generated certificate, restore-transplant test
   (restored copy presents a different fingerprint), lockfile assertion that no
   `aws-lc-rs` entered. 7–9 h.
4. **LAN listener.** Settings (`lan_enabled`/`lan_bind`/`lan_port`) with fail-closed
   save/start validation (D2), TLS accept loop under door limits, keys-only auth branch
   (D1), admin/mint absent, `lan_spec` key-gated, CORS empty, Host allowlist (D5).
   Test strategy: real-socket end-to-end over TLS with verification against the exported
   PEM (never verification-disabled, even in tests); refusal matrix — legacy/scoped/
   terminal JWTs refused pre-validation, admin/mint/health paths 404, wrong Host
   refused, invalid/public/loopback bind refused at save, DHCP-moved bind fails closed
   at start; loopback listener proven unaffected with LAN on and off. 7–10 h.
5. **Rate limiting and audit.** Per-peer pre-auth and failure buckets ignoring
   forwarding headers, handshake deadline/ceiling, connection ceiling 64 (D6);
   peer/surface on write-audit rows, aggregated security events (D7). Test strategy:
   `X-Forwarded-For` rotation proven not to mint buckets, failure bucket throttles
   probing while successes pass, slow-handshake shed under deadline, audit rows assert
   key/peer/surface, failure-burst aggregation asserts count preservation. 5–7 h.
6. **Settings UI.** LAN panel: toggle, bind prefill-from-suggestion with explicit
   confirm, port, plain-language exposure copy, fingerprint display, PEM copy/download,
   rotation with re-pairing warning, expiry warnings, tier gating per D10 (as amended
   if vetoed), en/id parity. Test strategy: component tests for validation/refusal
   copy, shown-fingerprint matches served certificate, downgrade/lapse states render
   the named remedy; visual check before calling it done. 5–7 h.
7. **Discovery (optional, separable).** `lan_discovery_enabled` toggle, `_kasirmu-api._tcp`
   advertiser, version + fingerprint-prefix TXT only (D8). Test strategy: TXT payload
   asserted field-by-field (nothing else broadcast), toggle independence from
   `lan_enabled`, advertiser stops on disable/shutdown. May slip a release without
   blocking Slices 1–6/8. 2–4 h. **Landed 2026-12-30** (see the status note above;
   documented in EXTENDING §7.8).
8. **Verification and docs.** Full end-to-end verification in the ADR-87 style (real
   mount, real store, accounting read + scoped write over LAN TLS, refusal taxonomy,
   revocation/rotation/downgrade), EXTENDING recipes for curl/Python/Node with proper
   verification, wiki Local-API pages, release-note wording. Test strategy: recipes run
   verbatim against the LAN mount; docs claim-checked against the shipped surface;
   coverage floors re-measured, not lowered. 4–6 h.

## 7. Supersession and amendment notes

- **ADR-86 D4** gains the narrow exception recorded in D3 above: self-signed server
  certificate with fingerprint/PEM pairing, on the LAN listener only, creating no
  accept-invalid path in client code. ADR-86's client-side policy is otherwise
  unchanged; its Q1 (pinning for licence/sync origins) remains open and is not answered
  by this record.
- **ADR-87 Phase 3** is split: this record decides LAN exposure; signed webhooks remain
  undecided and need their own record. ADR-87's "tier gating is undecided" residual is
  narrowed by D10 for the LAN surface only, subject to the owner's veto; loopback tier
  behaviour is untouched. ADR-87 D9's legacy sunset is unaffected — LAN never accepted
  legacy credentials, so no stage of the sunset has a LAN consequence.
- **ADR-85** is unchanged and explicitly not extended: the PSK boundary, asserted
  identity and rotation-as-revocation remain the terminal channel's model (D9), and its
  Q1 (per-terminal identity) stays open.
- **ADR-75** is unchanged: legacy full access remains loopback-only, and D1 makes LAN
  stricter still by refusing the credential class at authentication rather than at the
  write gate.
- **ADR-84** gains a boundary when Slice 4 lands: the LAN integration surface, held by
  keys-only auth, TLS with paired identity, subtract-by-construction routing, per-peer
  rate limits and peer/surface audit. Its actor list already names the LAN attacker and
  the PSK holder; §2 above is the specialisation, and ADR-84 should be amended to point
  here in the same change that enables the listener.

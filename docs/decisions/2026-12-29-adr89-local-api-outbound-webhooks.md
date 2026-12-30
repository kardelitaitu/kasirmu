---
num: 89
area: api
title: "ADR-89: Local API outbound webhooks — consented push from the desktop, captured in the mutation transaction"
status: ACCEPTED (2026-12-29) — the owner queued Phase 3 (LAN exposure and webhooks) after ADR-87 Phase 1+2 landed, and the defaults in this record were presented without objection; implemented 2026-12-29/30 — registry schema (`webhook_endpoints_local`, global-DB authoritative), sealed `whsec_` secret family, credential stripping, destination shape validation, door service and the D9 tier cap (Pro 5, Premium/Enterprise 20 active endpoints per store, fail-closed) have landed; capture schema (`webhook_events`/`webhook_deliveries`) and originator capture seats landed 2026-12-30; sender and delivery engine landed 2026-12-30 (per-send destination resolve/classify/pin, `t=,v1=` signing, fan-out/leases/backoff/dead-letter/requeue, real service-layer ping, cloud classifier shared from foundation) and the EXTENDING §7.7 receiver contract is documented; desktop daemon spawn, the real IPC ping door and the delivery-log/requeue doors landed 2026-12-30 (backend `8ec6e4341`/`23453d29b`/`56b1673b5`) — `setup_local_api::configure` spawns the delivery daemon unconditionally, it drains on boot and then polls every 15 s (poll-only latency: capture has no notify seam into the shell), so a stock install delivers captured events; the Settings webhook panel with delivery log landed 2026-12-30 (UI `a585b1f36`/`4382aed02`); the tier default in D9 remains a commercial default the owner may veto
---

# ADR-89: Local API outbound webhooks

**Status:** ACCEPTED (2026-12-29) — the owner queued Phase 3 on 2026-12-29, after ADR-87
Phase 1+2 (scoped read/write integration surface) landed and was verified the same day.
The defaults below were presented as the Phase 3 webhook plan and taken without objection;
this record is that decision. Implementation landed 2026-12-29/30: the registry, sealed-secret
family, destination validation, door service and tier cap landed 2026-12-29/30; capture
schema and originator seats landed 2026-12-30; sender and delivery engine landed
2026-12-30 (per-send SSRF vetting, timestamped signing, fan-out with leases,
backoff, dead-letter and requeue, real service-layer ping) and the receiver
contract is documented in EXTENDING section 7.7. Desktop daemon spawn, the
real IPC ping door and the delivery-log/requeue doors landed 2026-12-30
(backend `8ec6e4341`, `23453d29b`, `56b1673b5`), as did the Settings webhook
panel with delivery log (UI `a585b1f36`, `4382aed02`).
`setup_local_api::configure` spawns the delivery daemon unconditionally —
independent of both local-API listener toggles — it drains on boot, then
polls every 15 seconds; capture has no notify seam into the shell, so
delivery latency after a sale is poll-bound, and a stock install delivers
captured events.
v1.1 stock/product events (`stock.changed`, `stock.low`, `product.updated`,
`product.deleted`, section 9) have landed, with the end-to-end delivery pair
in `crates/kasirmu-local-api/src/e2e_adr89_tests.rs`; the disabled-interval
ledger is stripped from database copies with the rest of the registry.
Capture runs inside the money mutation's transaction, so a capture failure other than
the exactly-once conflict rolls the sale/void/refund back with it. The one default that is commercial
rather than technical — tier gating and endpoint caps in D9 — remains flagged as vetoable
by the owner; vetoing it changes D9 only.
Final verification (2026-12-30, clean external worktree at `bdf1c2511`):
`kasirmu-api` nextest 826 passed / 5 skipped, `kasirmu-local-api` nextest
218 passed / 0 skipped (including the ADR-89 end-to-end fan-out suite),
desktop `local_api`/`webhook` scoped nextest 89/89 (clean-HEAD desktop
test compilation is blocked by unrelated daemon-sweep test references;
the scoped run used that one uncommitted file plus a `ui/dist` link), UI
`LocalApiSection` + `LocalApiWebhooksPanel` 57/57. Per-crate coverage,
twice each: `kasirmu-api` 93.55% / 93.68% lines against floor 92.6;
`kasirmu-local-api` 86.52% twice identical against floor 93.3, 90.33%
with the desktop suite included — floor not met on these measures, not
lowered, canonical workspace pair owed. Residuals at final verification, since closed: disable-window
backfill (closed 2026-12-30 by the disabled-interval ledger,
`7c45f174b`/`cbf4248d0` — fan-out classifies by `occurred_at` against the
global-DB `webhook_disabled_intervals` windows the registry seam records for
every disable, operator and `410` alike, licence pause recording none, so
disable/capture/re-enable inside one poll window backfills nothing and
pre-disable events park pending however late the tick) and terminal-row
retention (closed 2026-12-30, `5e3287ad0` — delivered, dead-letter, and
cancelled rows all prune after 30 days, delivered from delivery and
dead-letter/cancelled from the transition that parked them, which bounds
the dead-letter requeue window; pending/delivering rows never prune, and
an event referenced by a pending row or an in-window dead letter is kept
however old it is) and the credential-strip arm for the interval ledger
(closed 2026-12-30 — `wipe_credentials` strips
`webhook_disabled_intervals` with the registry/events/deliveries in every
database-copy arm, transplant-pinned to zero rows and no interval bytes;
the local-api coverage floor residual also closed 2026-12-30 at 97.41%
per-crate, twice identical, against floor 93.3). Remaining:
the envelope `store_id` can read `"default"` when neither the sale row nor
a primary location names a store (receiver-distinguishable binding closed by
the `X-OZ-Store-Id` amendment below; the body stamp itself is unchanged);
delete-cancel can leave a stale
delivery row until the next drain sweep; delivery latency is poll-bound at
15 s; daemon boot drain is not live-verified in a stock install; the
Settings webhook panel is visually unverified.
**Date:** 2026-12-29
**Owner:** the owner (ruling); API/local-api and desktop-shell lanes own enforcement
**Related:** ADR-87 (scoped integration surface; Phase 3 was explicitly left undecided
there, and its D1 sales/refunds cursors are this record's reconciliation contract),
ADR-86 (TLS and transport policy; D3's plain-http loopback exception is extended, narrowly
and explicitly, in D5 below), ADR-85 (LAN trust model), ADR-43 D7 (cloud transactional
outbox), ADR-81 (licence entitlement is the verified payload),
`apps/cloud-server/src/outbound_webhooks.rs`, `apps/cloud-server/src/outbox.rs`,
`crates/kasirmu-core/src/db/offline/enqueue.rs`, `crates/kasirmu-local-api/src/api_keys.rs`,
`docs/guides/developer/EXTENDING.md` section 7.4
**Tags:** api, local-api, webhooks, ssrf, outbox, integrations, signing

---

## 1. Context

ADR-87 made the desktop local API a scoped integration surface — named keys, write scopes,
sales/refunds cursor lists — and deliberately left two Phase 3 items undecided: LAN
exposure and webhooks. This record decides webhooks. (LAN exposure is the companion
Phase 3 record; the numbering here assumes it takes ADR-88.)

Today the desktop does not push. That is a stated decision, not an omission, and it is
written in three places: the cloud module header ("The desktop local API deliberately does
NOT embed this module: a loopback POS must not gain unsolicited outbound network paths.
Scripts against the desktop surface poll", `apps/cloud-server/src/outbound_webhooks.rs:11-14`),
the registry migration comment ("cloud surface only; the desktop local API does not deliver
webhooks", `crates/kasirmu-core/migrations/20260903_webhook_endpoints.sql`), and the
developer guide ("The desktop local API does not deliver webhooks (a loopback POS gains no
unsolicited outbound path); scripts against section 2.2 poll instead",
`docs/guides/developer/EXTENDING.md` section 7.4). Section 7 of this record supersedes
that decision explicitly; until the implementation slices land, those three texts remain
true and must not be edited early.

Polling works — ADR-87 D1 gave integrators keyset cursors over sales and refunds — but it
is the wrong shape for the integrations Phase 1+2 enabled: an accounting or e-commerce
script must poll on a timer, hold a key with `sales:view`, and still learns about a sale
minutes late, while a receiver on the same LAN (a kitchen display bridge, a local
accounting agent, a label printer service) cannot be reached by the cloud surface at all
and may not want a cloud account in the loop. The cloud webhook surface does not cover
this: it fires when terminals sync (`fanout_from_outcomes` on the sync-push path), so an
offline-first register's events arrive at cloud receivers only after a sync, and
LAN-local receivers are unreachable from it by construction — its destination policy
refuses every non-public address.

Investigation on 2026-12-29 (planning at `9a78eddb6`, citations re-verified against HEAD
`b00e8d716`) found the following evidence, which shapes every decision below.

**The cloud surface is a reference, not a component to reuse.** Its registry
(`webhook_endpoints`, migration `20260903`) is tenant-scoped with the signing secret in a
plaintext `secret TEXT` column; its event vocabulary is the sync queue-action list
(`complete_sale`, `void_sale`, `refund_sale`, `product.created`, `stock.adjusted`,
`stock.movement`, `outbound_webhooks.rs:36-43`); and its delivery payload is
self-contained — fan-out embeds `url` **and `secret`** into the outbox queue payload
(`outbound_webhooks.rs:606-617`), which the sender parses back out
(`outbound_webhooks.rs:673`). Two consequences are documented in the module itself:
endpoint deletion "stops NEW events, never in-flight retries"
(`outbound_webhooks.rs:1044-1046`), because the queue row no longer needs the registry;
and the secret sits in every queued row, in whatever backup, export, or log captures the
outbox table. Its signature is body-only — `sha256=<hex HMAC-SHA256(secret, body)>`, no
timestamp (`outbound_webhooks.rs:626-633`) — so a captured delivery verifies forever.
What the cloud surface gets right, and this record adopts, is destination vetting:
`validate_destination` (`outbound_webhooks.rs:907`) resolves the host, refuses the send
when **any** answer is non-public (mixed answers are how a rebind hides), classifies
parsed addresses rather than host strings (including IPv4-mapped IPv6 and the
6to4/NAT64/Teredo/IPv4-compatible transition prefixes judged by their embedded target),
pins the vetted addresses into a per-request client, and that client follows no
redirects, uses no proxy, and times out at 10 s (`send_pinned`,
`outbound_webhooks.rs:967-976`); the response body is read up to a 64 KiB cap and
discarded, never logged or stored.

**The capture seats already exist, in-transaction, for sync.** The four
`enqueue_*_outbox_in_tx` writers (`crates/kasirmu-core/src/db/offline/enqueue.rs:497`
sale, `:562` refund, `:617` void, `:656` payment) write the sync row inside the mutation
transaction, at seats chosen so a later failure in the same transaction rolls the queue
row back with the mutation — the refund seat is deliberately before the stock credit so
the rollback property is testable (`crates/kasirmu-core/src/db/refunds.rs:564`). The sale
seats are the main checkout door (`crates/kasirmu-core/src/db/sales_checkout.rs:903`,
which inserts the sale as `status = 'pending'` at settlement) and the shortfall-retry
door (`crates/kasirmu-core/src/db/sales_lifecycle.rs:845`, which inserts directly as
`completed`). The void seat is `void_sale`'s compare-and-set transaction
(`sales_lifecycle.rs:1299`). Two gaps matter: `void_pending_sale`
(`sales_lifecycle.rs:978`) — the register-UI failure path and the stale-pending reaper —
writes audit and KDS cancellation in its transaction but **no** sync outbox row, so a
pending void is invisible to every downstream consumer today; and API-originated sales
(`POST /api/v1/sales`, `crates/kasirmu-api/src/routes/sales.rs:280`) go through
`create_sale_for_tenant` (`crates/kasirmu-core/src/db/sales_crud.rs:439`), the legacy
door whose own comment records that it is deliberately unwired for sync because the
legacy register flow completes a sale across three transactions
(`sales_crud.rs:403-422`). A webhook capture design that only mirrors the sync seats
would silently miss pending voids and every API-booked sale — exactly the sales an
e-commerce integration creates.

**Sync-applied writes mostly bypass the originator doors, with one shared exception.**
The pull appliers write their own arms (`platform/sync/src/queue/appliers_refund.rs:405`
inserts the refund row directly; `appliers_sale.rs:487` voids by compare-and-set), so
capture placed only at originator seats does not echo. The exception is
`finalize_sale_in_tx` (`sales_lifecycle.rs:238`), shared between the local finalize door
and the sync applier (`appliers_sale.rs:452-456`) — capture must not live in shared
helpers like it, or every terminal would re-announce every other terminal's sales.

**The registry and door precedents are ADR-87's.** Named API keys established the shape:
a global-DB-authoritative table created by the shared migration registry in every
database file but authoritative only in the global one
(`crates/kasirmu-core/migrations/20261229_api_keys.sql`), store binding checked
fail-closed, IPC-only create/list/revoke behind `settings:edit`/`settings:read` plus a
branch-scope check against the bound store
(`apps/desktop-tauri/src/commands/local_api.rs`, `authorize_store_target` and the key
doors), audit into the bound store's `audit_log` with creation failing closed on audit
failure and revocation never blocked by it, plaintext shown exactly once, and no travel
in exports or restores (backup snapshots stripped, restore staging wiped, the kasirpkg
package has no arm — `crates/kasirmu-local-api/src/api_keys.rs` module doc). Webhook
secrets differ from API keys in one load-bearing way: the desktop must *use* the secret
on every send, so it cannot be stored as a hash. The at-rest precedent for usable secrets
is the per-family sealed envelope in `kasirmu-crypto` (AES-256-GCM, domain-separated
families such as `encrypt_local_api_secret`, `encrypt_lan_psk`,
`encrypt_sync_terminal_secret`, `crates/kasirmu-crypto/src/lib.rs:1149-1301`), with
confidential-write refusal when no per-install key is available.

**The daemon harness exists, with one documented trap.** The desktop shell runs detached
background daemons via `spawn_daemon` with missed-tick-skip intervals
(`apps/desktop-tauri/src/setup_daemons.rs`); the email report scheduler is the closest
analogue — a 60 s poll loop in `kasirmu-notification` that releases the database lock
before rendering and sending, recording each delivery in a ledger immediately after it
succeeds (`crates/kasirmu-notification/src/email_scheduler.rs`). The trap is in the same
file's KDS daemon comment: a daemon that cycles only over the global DB is a silent
no-op for per-store tables. Webhook events live in per-store databases, so the delivery
daemon must iterate registered stores, not the global DB. The cloud outbox drainer
(`apps/cloud-server/src/outbox.rs`) contributes the claim discipline: `pending →
delivering` with a lease deadline, stale claims reclaimed as a counted attempt
(OUTBOX-01), exponential backoff, dead-letter — but its budget (5 attempts,
`120 * 2^attempt` seconds capped at 3600 s, `outbox.rs:48-69`) is a cloud budget, sized
for a server that is always on, not for a register that closes at night.

**Signing has an in-tree template.** The Stripe receiver verifies
`t=<timestamp>,v1=<hex HMAC-SHA256(secret, "<timestamp>.<raw body>")>` with a ±300 s
freshness window and constant-time comparison against the raw bytes
(`apps/cloud-server/src/webhooks/signatures.rs:23`). That is the shape receivers already
know how to verify; the cloud outbound `sha256=` body-only scheme is the outlier.

**Plain http has exactly one sanctioned shape today.** ADR-86 D3: plain http is a
loopback exception, not a deployment mode; licence and sync origins refuse http to
non-loopback hosts (`crates/kasirmu-license/src/server_origin.rs:145`,
`is_loopback_host` at `:185` recognises `localhost`, `*.localhost`, and loopback
literals, deliberately not shorthand spellings). The licence-server's `env_url.go` is
more permissive for its sync service — http to a loopback/private/**link-local** literal
— and that allowance must explicitly **not** be inherited here: link-local is where cloud
metadata lives (`169.254.169.254`), and a desktop on a cloud VM or a shop network with a
metadata-style service must never be POSTed sale data because a URL said so.

## 2. Threat analysis

The principal that defines this feature's risk is not an internet attacker. It is whoever
can plant a destination: a `settings:edit` holder acting outside their authority, a
compromised operator session, a restored backup carrying someone else's endpoints, or —
if registry rows ever synced, which D4 forbids — a peer terminal. That principal gains,
by design, a machine inside the shop network that will POST signed JSON to an address of
their choosing, repeatedly, for days. Every control below exists to bound what that
machine can be made to do.

- **SSRF into the shop LAN.** The desktop sits next to router admin pages, NAS boxes,
  printers, other terminals, and its own loopback services — including the local API
  itself on `127.0.0.1:3099`, whose public mint door must never receive a webhook POST as
  a confused deputy. Destination classes (D5) are therefore opt-in per endpoint, private
  reachability is never the default, metadata/link-local/multicast/CGNAT/documentation/
  transition space is blocked in **both** classes, and the desktop's own listener ports
  are refused as loopback destinations.
- **DNS rebinding and redirect bounce.** A public name that resolves public at
  registration and private at send time, a mixed answer set, or a 302 from a public host
  onto an internal one. Countered by re-resolving, re-classifying, and pinning on every
  attempt, refusing mixed answers, following no redirects, and using no proxy (a proxy
  would resolve outside the pin) — the cloud surface's `validate_destination` /
  `send_pinned` discipline, adopted whole.
- **Payload exfiltration to a planted endpoint.** Even a perfectly vetted public HTTPS
  endpoint receives whatever the payload carries. The v1 payload is therefore a
  minimised summary (D2): no customer identity, no line-level detail, no tender
  references. The consent copy at endpoint creation names the data classes that will
  leave the machine, and creation is audited with the destination host — the audit trail
  is what makes a planted endpoint discoverable after the fact.
- **Secret theft.** The signing secret is usable material, unlike an API-key hash. It is
  sealed under a new at-rest family (D4), shown exactly once, never embedded in queued
  payloads (the cloud flaw), never in audit details, logs, `Debug` output, exports, or
  restores. A stolen database file or backup yields ciphertext and no endpoints.
- **Replay.** A captured delivery must not verify indefinitely. Timestamped signing with
  a ±300 s window (D6), a stable event id, and a documented `(type, entity_id)` dedupe
  key bound the value of a capture to minutes and one application.
- **Receiver as oracle or resource sink.** Response bodies are capped and discarded;
  stored errors carry stable codes, never resolved addresses or response content (the
  cloud `BlockedDestination` discipline). A slow or dead receiver costs one serial slot
  per endpoint and a 10 s timeout, never the register: the daemon never holds a database
  lock across a send (the email scheduler's O-H23 lesson), backoff is bounded, and the
  7-day age cap (D7) ends every delivery's claim on the machine.
- **Clock skew.** Signing timestamps come from the desktop clock; a badly skewed till
  produces deliveries receivers reject as stale. That failure is visible in the delivery
  log as a receiver 4xx, and `occurred_at` inside the signed body remains the event's own
  time, distinct from the signature's `t`.

What this record does **not** try to defend: a `settings:edit` holder is an operator,
and an operator who deliberately registers their own accounting server is the feature
working. The controls make planting loud, scoped, revocable, and useless for reaching
addresses the operator did not explicitly opt into — they do not make it impossible for
an authorised operator to exfiltrate summaries they could already read through the API.

## 3. Decision

**D1 — Supersession: default-off, per-endpoint consent.** The desktop-no-outbound
decision quoted in section 1 is superseded. In its place: the desktop gains an outbound
path that is **off by default, per endpoint, and consent-shaped**. No endpoint exists
until an operator creates one through the IPC doors in D8; creating one is the consent
act, and the creation copy states the destination, the destination class (D5), the event
types, and the data classes that will be sent. There is no global "enable webhooks"
switch that arms pre-existing rows, no endpoint is created by sync, import, restore, or
migration, and disabling or deleting an endpoint stops its sends including in-flight
retries (D4) — the opposite of the cloud surface's self-contained-payload behaviour.
Polling (ADR-87 D1) remains fully supported; webhooks are a push complement, never a
replacement, and section 7.4 of the developer guide is rewritten in the implementation
slices, not before.

**D2 — Event vocabulary: three events plus ping in v1; stock/product in v1.1.** The v1
types are `sale.completed`, `sale.voided`, and `refund.created`, plus `ping` for
endpoint testing. Names are dotted domain names, not the cloud queue-action strings
(`complete_sale` and friends): the local surface is a new contract and does not alias the
sync vocabulary. `stock.*` and `product.*` events are **v1.1**, deliberately: their
capture census spans product create/update, stock adjustment, movement, recipe
deduction, API writes, and sync appliers, and stock events additionally need a
coalescing rule before they are safe to emit per mutation. Shipping them in v1 would
either delay the money events or ship an uncensused capture surface.

The envelope is `{id, type, occurred_at, store_id, entity_id, data}`. `id` is stable
across every retry of the event; `entity_id` is the sale or refund id; `data` is a
minimised summary snapshot taken at capture time — for a sale: id, stored status at
capture, `total_minor`, currency, line count, `created_at`; for a refund: id, `sale_id`,
`total_minor`, currency, `created_at`; for a void: sale id and the status it voided
from. No customer identity, no lines, no tender or gateway references: a receiver that
needs detail reads it back through the scoped API (ADR-87), which is also the
reconciliation path in D6. The canonical body bytes are stored with the event row at
capture and are byte-identical on every attempt; only the signature timestamp changes
(D6). `ping` carries the endpoint id as `entity_id`, is created only by an explicit
operator action (never automatically at registration), and is exempt from the
`(type, entity_id)` uniqueness in D3 because testing an endpoint twice is legitimate.

**D3 — Capture is transactional, originator-only, and exactly-once per entity.** Events
are captured into a `webhook_events` table **in the store database**, inserted inside the
same transaction as the mutation they describe, at the same seats the sync outbox
already occupies, plus the two seats sync never wired:

| Event | Capture seat |
|---|---|
| `sale.completed` | Main checkout settlement insert (`sales_checkout.rs`, beside `enqueue_sale_outbox_in_tx` at `:903`); shortfall-retry settlement insert (`sales_lifecycle.rs:845` seat); API-originated sale insert (`create_sale_for_tenant`, `sales_crud.rs:439`, reached from `POST /api/v1/sales`) |
| `sale.voided` | `void_sale` compare-and-set transaction (`sales_lifecycle.rs:1299` seat); `void_pending_sale` transaction (`sales_lifecycle.rs:978`), including stale-pending reaper voids |
| `refund.created` | `create_refund` transaction, beside `enqueue_refund_outbox_in_tx` (`refunds.rs:564`), before the stock credit so rollback is provable |

Three semantics are contractual and must be documented to integrators, not discovered:

- **`sale.completed` fires at settlement insert, and the sale may still be `pending`.**
  The main checkout door inserts the sale as `pending` and finalizes after payment
  capture; capture at that insert means the event's `data.status` can read `pending`,
  and a `sale.voided` for the same sale can legitimately follow (payment failure,
  operator void, stale-pending reap). Finalize does **not** re-fire the event. The name
  is the domain's historical one — the audit log's `sale.completed` has the same
  settlement-seat semantics — and the contract states plainly: this event means "a sale
  was settled into the ledger", not "this sale's final status is completed". Receivers
  that need finality reconcile through the sales cursor (D6) or wait for a possible
  void. Capturing at finalize instead was rejected: finalize is a shared helper
  (`finalize_sale_in_tx`) also driven by the sync applier, the shortfall door never
  passes through it, and API sales never finalize at all — a finalize seat would miss
  two of three doors and echo the third.
- **Origin suppression is by seat, not by flag.** Capture code lives only in the
  originator doors above. Sync appliers, imports (`create_sale_in_tx` and the kasirpkg
  arms), and shared helpers (`finalize_sale_in_tx`, `update_sale_status`) capture
  nothing, so a sale synced from another terminal is announced by that terminal's
  desktop or not at all — never re-announced by every terminal that applies it.
  `create_sale_for_tenant` gains an explicit origin parameter so the API door captures
  while import and legacy callers are classified one by one in the slice-1 census;
  there is no default that captures. A census test enumerates sale/refund/void writers
  and fails the build on an unclassified one, mirroring ADR-87's `WRITE_KEY_MAP`
  discipline.
- **Exactly-once capture per `(type, entity_id)`.** A unique index on
  `webhook_events(type, entity_id)` (ping exempt) makes duplicate capture attempts —
  settlement plus a later door naming the same sale — a no-op rather than a second
  event, and gives receivers their dedupe key (D6). A capture failure fails the
  mutation transaction: an event that cannot be recorded must not become a sale that
  silently never announces, which is the crash window the in-transaction outbox seats
  were built to close. Capture itself never touches the network and never reads the
  endpoint registry — the registry lives in the global DB (D4) and cannot join the
  store transaction — so a till with no endpoints pays one indexed insert per money
  mutation, and fan-out is the daemon's job (D7).

Events are retained in the store DB for delivery and inspection, then pruned on the same
retention discipline as other delivery ledgers; pruning never removes an event with a
pending or dead-lettered delivery still inside its requeue window (D7).

**D4 — Registry in the global DB, secret sealed, lifecycle reaches in-flight deliveries.**
Endpoints live in a new global-DB-authoritative registry table (working name
`webhook_endpoints_local`; the cloud `webhook_endpoints` table is not reused — section
4), created by the shared migration registry in every database file and authoritative
only in the global one, exactly as `api_keys` is. Each row binds one `store_id`, checked
fail-closed against the store whose events it would receive; switching the served store
never re-points an endpoint. Events and deliveries live in the **store** DB
(`webhook_events`, `webhook_deliveries`), because capture must join the store
transaction (D3) and delivery state belongs with the data it describes. The Postgres
twin of every new table regenerates empty and unused, DDL presence only; the cloud
mount gains no local-webhook surface and must not deliver from these tables.

The signing secret is `whsec_` plus 64 hex characters from 32 CSPRNG bytes (the cloud
surface's 32-hex-from-UUID secret is not copied), generated at creation, shown exactly
once, and stored only as ciphertext under a **new at-rest family** in `kasirmu-crypto`
(working name `encrypt_webhook_secret` / `decrypt_webhook_secret`, domain-separated from
every existing family, envelope v2, confidential-write refusal when no per-install key
is available — creation fails rather than sealing under the legacy derivation). Lists
return metadata and a short prefix handle only. The secret never appears in a queued
payload, delivery row, audit detail, log line, or `Debug` output; the delivery daemon
decrypts it at send time from the registry, which is precisely what makes lifecycle
operations reach in-flight work:

- **Disable** parks the endpoint: pending deliveries are not sent, new events are not
  fanned out to it, and events captured while disabled are **not** backfilled on
  re-enable (the operator reconciles via cursors, D6): fan-out classifies by
  `occurred_at` against the `webhook_disabled_intervals` ledger, so an event
  captured inside a disabled window materialises cancelled even when
  disable/capture/re-enable land inside one poll window, while an event
  captured before the disable still delivers. Parked deliveries resume on
  re-enable if still inside their age window.
- **Delete** cancels the endpoint's pending and parked deliveries outright. Event rows
  remain for other endpoints; nothing already queued can send after deletion. This is a
  deliberate divergence from the cloud surface, where deletion cannot recall queued
  payloads.
- **Rotate** replaces the secret immediately; the next attempt of every in-flight
  delivery is signed with the new secret (attempts are re-signed anyway, D6), and the
  old secret verifies nothing from that moment. There is no dual-secret grace window in
  v1 — the rotation copy says the receiver must be updated before the next delivery
  succeeds, and a receiver still holding the old secret answers 401 until it is.
- **URL or event-type edits** apply to deliveries not yet sent; an edit is a new consent
  act with the same copy and audit as creation. Changing the destination class (D5)
  requires the same explicit opt-in as creating with that class.

Endpoints, secrets, events, and deliveries **never travel in exports or restores**:
export arms exclude the registry, restore staging wipes it, backup snapshots are
stripped, and the kasirpkg package has no arm — the ADR-87 D5 treatment, extended to
pending deliveries, because a restored endpoint is a planted destination (section 2)
and a restored secret is a credential transplant. Registry rows never sync to peer
terminals or the cloud.

**D5 — Two destination classes; private reachability is explicit opt-in.** Every
endpoint is created in exactly one class, recorded on the row and shown in the UI:

- **Public HTTPS** (the default): `https` only; every resolved address must be public
  unicast under the cloud classifier's rules. Any port is allowed — merchant receivers
  legitimately listen on non-default ports, and the address check, not the port, is the
  boundary.
- **Private / LAN** (explicit per-endpoint opt-in, with consent copy naming what it
  permits): destinations may resolve to RFC 1918 / ULA private space, loopback, or
  `.local` (mDNS) names. `https` is allowed; plain `http` is allowed **only** when the
  host is a private or loopback IP literal, `localhost` (or a `*.localhost` name), or a
  `.local` name. A public hostname over http is refused even if it currently resolves
  privately — resolution is not trusted to stay private, the licence `env_url.go`
  reasoning adopted for this clause and no further.

In **both** classes, always blocked, with no opt-in that admits them: link-local
(including the cloud metadata address `169.254.169.254` and its IPv6 counterparts),
multicast, CGNAT shared space (`100.64.0.0/10` — provider space, not the shop's),
documentation and benchmark ranges, reserved space, the unspecified address,
`0.0.0.0/8`, and `192.0.0.0/24` (IETF protocol assignments). IPv4-mapped, 6to4
(`2002::/16`) and NAT64 (`64:ff9b::/96`) addresses are judged by the IPv4 they embed;
local-use NAT64 (`64:ff9b:1::/48`), Teredo (`2001::/32`) and the deprecated
IPv4-compatible `::/96` range are blocked whole, even with public-looking tails. The
classifier lives in `foundation::webhook_destination`, shared by the local
sender and the cloud sender (`apps/cloud-server/src/outbound_webhooks.rs`
delegates to it), so both judge addresses by one verdict table. Mixed DNS answers — any answer
outside the endpoint's class — refuse the send. Userinfo in the URL is refused;
fragments are refused; URL length is capped; query strings are permitted (receivers
with tokenised paths exist) but never logged or audited.

This class system is an **explicit, bounded exception to ADR-86 D3**, recorded here
rather than smuggled: ADR-86's plain-http allowance is loopback-only, and D5 extends it
to private-literal and `.local` destinations under per-endpoint operator opt-in, because
a LAN receiver without a publicly trusted certificate is the normal case for the
integrations this feature serves, and ADR-86 D4 forbids the alternative of bypassing
certificate validation. Everything else in ADR-86 stands: no accept-invalid-certificates
switch, platform trust roots, downgrade is a security event. An `https` private endpoint
whose certificate does not validate fails delivery loudly; the remedy is a real
certificate or the http private class, never a bypass toggle.

Enforcement is per send, every attempt: resolve fresh, classify every answer against
the endpoint's class, pin the vetted addresses into a per-request client, follow no
redirects (a 3xx is a delivery failure), use no proxy, 10 s send timeout, response body
capped at 64 KiB and discarded. Registration performs the shape and class checks that
are decidable without DNS (scheme, literal classification, http-host shape) so typos
fail at creation, but registration success is not a promise — DNS can change, and the
per-send check is the authority (amended 2026-12-31: DNS resolution is separately
bounded at 5 s before the 10 s send timeout — it previously ran unbounded, outside
the client timeout; expiry classifies as `unresolvable` and retries like any
resolution failure), with refusals stored as stable codes that carry no
resolved address. Loopback destinations on the desktop's own listener ports (the local
API port at minimum; the slice-3 census enumerates the shell's listeners) are refused in
both classes. The classifier itself is extracted to a shared home with a parity corpus
against the cloud table, rather than copied — two SSRF classifiers that drift are one
classifier too many (slice 3).

**D6 — Timestamped signing, stable identity, cursor reconciliation.** Each attempt sends
`POST` with headers `X-OZ-Event` (type), `X-OZ-Event-Id` (stable across attempts),
`X-OZ-Delivery-Id` (per endpoint), `X-OZ-Store-Id` (the endpoint's bound store id,
stable across attempts — amendment below), and
`X-OZ-Signature: t=<unix seconds>,v1=<hex HMAC-SHA256(secret, "<t>.<raw body>")>` — the
Stripe template the tree already verifies as a receiver
(`apps/cloud-server/src/webhooks/signatures.rs:23`). The body is the stored canonical
bytes (D2), byte-identical across attempts; the signature is recomputed per attempt with
a fresh `t`, so a retry days later is not a stale replay. Receivers are documented to
verify in constant time over the raw body, reject `t` outside ±300 s, and dedupe on
`(type, entity_id)` from the body (with `X-OZ-Event-Id` as the transport-level twin).
Delivery is **at-least-once**: a crash between a receiver's 2xx and the outcome write
redelivers, and the dedupe key is what makes that safe.

Webhooks are a notification, not a ledger. The reconciliation contract is ADR-87 D1:
receivers that miss events — endpoint created late, disabled period, dead-letter,
desktop closed past the age cap — re-read `GET /api/v1/sales` and `GET /api/v1/refunds`
with the keyset cursors, overlapping their watermark and upserting by `id`, exactly as
polling integrators already do. The developer guide's receiver recipe shows both halves:
verify-and-dedupe on push, cursor catch-up on boot and on any gap. An endpoint receives
only events captured while it exists and is enabled (D4); there is no historical replay
on creation, because the cursor feed is the replay mechanism and a second one would
disagree with it.

**D7 — Delivery: serial per endpoint, 7-day horizon, dead-letter with manual requeue.**
A delivery daemon in the desktop shell (the `setup_daemons` harness, missed ticks
skipped, first tick immediate so a reopened till drains promptly) iterates registered
store databases — never the global DB alone — materialises delivery rows by fanning
captured events out to enabled endpoints bound to that store, and sends due deliveries.
Fan-out is idempotent (`webhook_deliveries` unique on `(endpoint_id, event_id)`), and an
endpoint's fan-out watermark starts at its creation, so materialisation never backfills
(D6). Delivery rows carry status (`pending` / `delivering` / `delivered` /
`dead_letter` / `cancelled`), attempt count, next-attempt time, and a stable-code last
error; the claim discipline is the cloud outbox's — `delivering` with a lease deadline,
stale claims reclaimed as a counted attempt — because a desktop that is closed, asleep,
or killed mid-send is the normal case, not an edge case. Outcome recording is
compare-and-set on `delivering`: a late outcome from a worker whose lease was
reclaimed — or whose endpoint was deleted in flight — cannot resurrect or
overwrite a row that already reached `delivered`/`dead_letter`/`cancelled`, and
fires no endpoint side effects (no success/failure stamp, dead-letter bump, or
410 disable); the sweep's cancel/age-cap/reclaim writes are status-guarded the
same way and count only rows actually transitioned. This fences terminal
verdicts, not claim generations: a row re-claimed and `delivering` again can
still take the earlier worker's outcome.

- **Serial per endpoint, not strictly ordered.** At most one in-flight send per
  endpoint; different endpoints send concurrently. Due deliveries are picked
  oldest-due first, but a delivery in backoff does not block newer due deliveries to
  the same endpoint, so arrival order is best-effort and receivers must not assume
  `sale.completed` precedes its `sale.voided`. The dedupe and reconciliation contracts
  (D6) are what make that safe.
- **Retry to a 7-day max age.** Backoff from first failure: 1 m, 5 m, 15 m, 1 h, then
  every 6 h, with deterministic per-delivery jitter so a fleet of endpoints recovering
  together does not thunder. A delivery dead-letters when its event's age exceeds 7
  days of wall-clock time, whatever the attempt count — the clock runs while the app is
  closed, because a week-old sale notification delivered as if fresh is worse than a
  dead letter the operator can see. A `410 Gone` response disables the endpoint
  immediately (audited; the receiver has said the subscription is over); `429` honours
  `Retry-After` up to a 1 h cap; other non-2xx, timeouts, and destination refusals retry
  on the schedule. Dead letters are listed in the UI with their stable-code error and
  can be **manually requeued** by an operator, which resets the attempt count and opens
  a fresh 7-day window from the requeue, audited as its own act.
- **App-closed pause.** Nothing sends while the desktop app is closed; the queue is
  durable in the store DB and drains on boot. There is no OS service, tray-resident
  sender, or cloud relay in v1 — the register being off means webhooks pause, and the
  guide says so in those words so integrators design their reconciliation accordingly.
- **Lock discipline.** The daemon never holds a database lock across a network send, and
  records each outcome immediately after its send, per the email scheduler precedent.
  A poisoned or unopenable store DB skips that store for the cycle with a log line; it
  never blocks other stores or the shell.

**D8 — IPC-only management, branch-scoped, audited, host-only.** Endpoint create, list,
edit, enable/disable, rotate, delete, ping, delivery-log read, and dead-letter requeue
are IPC commands on the desktop host only — no HTTP door on the local API, the LAN
surface, or the cloud mount, so a script holding an API key or the install secret cannot
create a persistent outbound path (the ADR-87 D4 reasoning, one surface over). Mutations
require `settings:edit`, reads `settings:read`, each additionally branch-scoped against
the endpoint's bound store through the same `authorize_store_target` discipline as the
API-key doors; permission refusal precedes existence answers so a branch-scoped caller
cannot probe other branches' endpoints. The tablet/mobile shell exposes no webhook
management and runs no delivery daemon in v1: endpoints belong to the desktop host that
serves the store, and a second sender would double-deliver. Every lifecycle act writes
an audit row into the bound store's `audit_log` (actions in the `local_api.webhook.*`
family) carrying endpoint id, store, destination **host**, class, and event types —
never the secret, never the URL query. Creation and destination edits fail closed on
audit failure, as key creation does; disable, delete, and rotate are never blocked by
an audit failure, because stopping or re-keying a compromised endpoint must not wait on
a broken audit home — the failure is logged, as revocation is.

**D9 — Licence and rotation lifecycle; tier default flagged for owner veto.** On licence
lapse or downgrade, endpoints are **paused, never deleted**: capture continues (event
rows are cheap and the ledger should not develop holes), delivery pauses, and on
re-upgrade delivery resumes for whatever is still inside its 7-day window. Delivery
continues through the offline grace period and pauses only when the verified licence
verdict (ADR-81) has lapsed past grace into the read-only state — the same boundary at
which the register stops selling. Rotating the install secret does **not** rotate
webhook secrets, pause endpoints, or cancel deliveries: webhook secrets are an
independent credential family with their own rotation door (D4), and coupling them to
install-secret rotation would break every receiver on an unrelated operator act. The
rotation UI copy states this explicitly, in contrast to API keys, which rotation
revokes (ADR-87 D5) — the difference is deliberate and must not read as an oversight.

Tier gating is the one commercial default in this record, taken from the Phase 3 plan
and **flagged for the owner to veto at implementation time**: creating or enabling
endpoints requires **Pro or above**; active-endpoint caps per store are **Pro 5**,
**Premium and Enterprise 20**. A downgrade that leaves a store over cap keeps the
earliest-created endpoints up to the cap active and pauses the rest (paused, not
deleted, operator can swap which are active); a drop to Free pauses all. If the owner
vetoes tier gating, D9's pause-on-lapse and rotation rules stand and only the gate and
caps fall away.

## 4. Alternatives rejected

- **Tailing the audit log.** The audit log already records `sale.completed` and
  `sale.void` in-transaction at some seats, which makes it tempting as a ready-made
  event source. It is disqualified on inspection: `details` is a free-form JSON blob
  whose shape varies by door (the settlement doors stamp the real actor, the legacy door
  stamps an empty one, `void_pending_sale` records a `reversal` marker with actor
  `system`); the table is immutable by trigger, so per-endpoint delivery state cannot
  live on its rows; the retention sweep deletes expired rows, so a slow receiver's
  backlog can be swept from under it; `finalize_sale_in_tx` writes `sale.completed`
  audit rows on the sync-applier path, so a tail would echo other terminals' sales; and
  refund capture would still need a new seat, at which point the tail is a second,
  worse outbox. Audit remains the record of operator acts (D8); it is not a queue.
- **Riding the sync offline queue.** Enqueueing webhook work as `offline_queue` rows
  beside `complete_sale` / `refund_sale` / `void_sale` reuses the capture seats for
  free and is wrong for the same reason: those rows are replication payloads with
  origin-terminal semantics, pushed to the cloud and acked away, shaped for appliers,
  and consumed by the cloud fan-out — a local receiver and a cloud receiver would race
  for the same row, and a row the cloud already fanned out would double-deliver. The
  queue also has no row at all for `void_pending_sale` or API-originated sales (section
  1), so the two gaps this record exists to close would stay open. Webhook events get
  their own store-DB tables (D3/D4) and share only the seats.
- **Publishing on the kernel event bus.** The bus (`platform/kernel/src/event_bus.rs`)
  is synchronous, in-process, and fire-and-forget by contract: handler errors are logged
  and swallowed, panics are caught, and nothing is durable. A webhook handler on the bus
  would reintroduce exactly the commit-then-publish crash window the in-transaction
  outbox seats were built to close — a sale committed, the process killed before the
  handler ran, the event gone with no trace. The bus remains for in-process decoupling;
  durable delivery starts in the mutation transaction.
- **Reusing the cloud `webhook_endpoints` table and router.** The table is
  tenant-scoped, stores the secret in plaintext, and already exists in every database
  file via the shared registry — which is precisely why reusing it is dangerous: rows
  written by the desktop would be indistinguishable from cloud registry rows, the cloud
  admin router's semantics (admin-key gated, tenant from claim) do not match IPC-only
  branch-scoped management, and its delivery contract (secret embedded in the queue
  payload, deletion cannot recall in-flight retries, body-only signature) is the set of
  flaws D4 and D6 exist to avoid. A new registry table with a distinct name keeps the
  two surfaces from ever reading each other's rows.
- **Cloud signing compatibility (`sha256=` body-only).** Matching the cloud header
  would let one receiver verify both surfaces with one code path, at the cost of
  importing its replay flaw: no timestamp means a captured delivery verifies forever,
  and retries days later are indistinguishable from replays. The Stripe-shaped
  `t=,v1=` scheme (D6) is the one receivers already implement for other providers and
  the one this tree already verifies. The guide documents both schemes side by side so
  a receiver serving cloud and local endpoints implements each deliberately; the
  surfaces are distinguished by header shape, never by guessing.
- **Cloud relay instead of desktop send.** Routing local events through the cloud
  surface (sync, then cloud fan-out) needs no new desktop network path, but it makes
  webhooks depend on a cloud account and a successful sync, cannot reach LAN receivers
  at all, adds sync latency to every event, and sends sale summaries off the premises
  for integrations that are entirely local. It is also already available today for
  merchants who want it; this record is for the ones it cannot serve.
- **Polling only (status quo).** ADR-87 D1 polling remains supported and is the
  reconciliation contract (D6), but as the only mechanism it forces every integrator to
  hold a `sales:view` key, poll on a timer against a till, and accept minutes of
  latency — and it cannot wake a LAN receiver that has no reason to poll. Push with
  consent (D1) plus polling for catch-up is strictly more capable than either alone.

## 5. Consequences

- The desktop gains its first operator-configured outbound path. That is a real posture
  change, taken deliberately in D1: default-off, per-endpoint consent, destination
  classes, and audit are the compensating controls, and the three texts that state the
  old decision are rewritten only as the implementation lands (section 7).
- Integrators get near-real-time money events from the register itself, including
  offline-originated sales the moment they settle locally, API-booked sales, and pending
  voids — the last two are invisible to every downstream consumer today, so this record
  also closes a sync-visibility gap for webhook consumers without changing sync itself.
- `sale.completed` can carry `status: pending` and can be followed by `sale.voided`
  (D3). This will surprise receivers that assume the name means finality; the guide,
  the consent copy, and the payload's explicit status field carry the contract, and
  reconciliation through the D1 cursors is the documented remedy.
- A merchant who registers both cloud and local endpoints for the same store receives
  each event twice, once per surface, under different type names (`complete_sale` vs
  `sale.completed`) and different event ids. The `(type, entity_id)` dedupe key does
  not span surfaces because the types differ; the guide recommends one surface per
  receiver and shows entity-id dedupe for those who run both.
- Delivery pauses while the app is closed and the 7-day age clock keeps running (D7).
  A till closed for a holiday week dead-letters its backlog; manual requeue and cursor
  reconciliation are the recovery paths, and both are operator-visible rather than
  silent.
- Endpoint secrets are a new sealed-credential family to keep inside every existing
  discipline: secret-debug gate, settings deny-lists, export/restore stripping, audit
  redaction. Slice 2 carries the census tests; a future export arm that forgets the
  registry would transplant planted destinations, which is why D4 states the stripping
  rule as part of this decision rather than as implementation detail.
- Residuals accepted by this record: no dual-secret rotation grace (D4); no stock or
  product events until v1.1 (D2); no tablet/mobile sender or management (D8); no
  historical replay on endpoint creation (D6); receiver clock skew surfaces as 4xx
  failures rather than a sender-side correction (section 2); the tier gate and caps in
  D9 are a commercial default awaiting the owner's confirmation or veto. The companion
  LAN-exposure record may add a second network surface beside this one; nothing here
  depends on it, and webhook management must not become reachable through it (D8).

## 6. Slice sequence

Test-first throughout, each slice ending verified and committed with a pathspec commit
in the shared checkout, nothing pushed without the owner's explicit order. Estimates
from the 2026-12-29 Phase 3 investigation; v1 totals roughly **38–55 h** across six
slices, v1.1 a further **15–23 h**.

1. **This ADR, schema, and capture seats.** `webhook_events` / `webhook_deliveries`
   store-DB tables with the `(type, entity_id)` unique index; capture at the D3 seats
   including `void_pending_sale` and the API door's origin parameter; writer census
   test classifying every sale/refund/void door as capturing or suppressed. Red-first
   proofs: a failure after the capture seat rolls the event back with the mutation;
   sync-applier and import writes capture nothing; settlement-plus-finalize captures
   exactly once. 8–11 h.
2. **Registry, secret family, IPC doors.** Global-DB registry table; `whsec_` secret
   generation and the new `kasirmu-crypto` at-rest family with confidential-write
   refusal; create/list/edit/enable/disable/rotate/delete/ping doors behind
   `settings:edit`/`settings:read` plus branch scope, audit fail-closed on create and
   destination edit, never blocking disable/delete/rotate; tier gate and caps (D9,
   pending owner confirmation); export/restore/backup stripping with a transplant test
   (a restored registry delivers nothing and contains no usable secret); secret-absence
   scans over payloads, audit details, logs, and `Debug`. 7–10 h.
3. **Destination policy and sender.** Classifier extracted to a shared home with a
   parity corpus against the cloud table (every non-public range, transition prefixes,
   mapped forms, mixed answers); two-class validation (D5) with a fake-resolver seam;
   per-attempt resolve-classify-pin, no redirects, no proxy, 10 s timeout, capped
   discarded response; own-listener loopback refusal census; `t=,v1=` signing with
   per-attempt re-signing and a receiver-side verifier mirroring the Stripe template's
   ±300 s window. Mutation checks: dropping the any-answer rule, the pin, or the
   timestamp must each fail a named test. 7–10 h.
4. **Delivery daemon.** Store-iterating fan-out with creation watermarks and idempotent
   materialisation; claim/lease/reclaim; per-endpoint serial sending with oldest-due
   selection; backoff schedule with jitter, 7-day dead-letter, `410` disable, `429`
   `Retry-After` cap; disable/delete/rotate effects on in-flight rows; licence-lapse
   pause and resume; drain-on-boot; manual requeue. Clock-injected tests for age,
   backoff, and lease expiry; a killed-mid-send test proving redelivery with the same
   event id. 8–11 h.
5. **UI.** Settings panel beside the API-keys panel: endpoint list with class and
   status, create/edit with consent copy naming destination class and data classes,
   shown-once secret with the same dismiss-clears discipline as keys, rotate warning
   (receiver must update; no grace), delivery log with stable-code errors, dead-letter
   requeue, ping button, tier-cap and paused states. en/id parity. 5–8 h.
6. **Docs and end-to-end verification.** EXTENDING section 7.4 rewritten for the local
   surface (envelope, signing verification recipe, dedupe, cursor reconciliation,
   app-closed pause, cloud-vs-local double delivery); the three superseded texts in
   section 7 updated in the same slice the behaviour becomes true; a committed E2E test
   driving a real desktop store DB and a loopback receiver through create → sale →
   signed delivery → void → refund → disable-mid-retry → dead-letter → requeue,
   mirroring the ADR-87 final-verification shape; coverage floors for the new modules
   set from measured values, not lowered to fit. 3–5 h.

**v1.1 — stock and product events (15–23 h, three slices).** Capture census for product
create/update and every stock mutation door (adjustment, movement, recipe deduction,
API writes, sync appliers classified as suppressed); event types and payload minimisation
for `product.created` / `product.updated` / `stock.adjusted`; a coalescing rule for
stock bursts (per-SKU debounce window with a latest-state payload, so a checkout of
fifty lines is not fifty deliveries); receiver documentation and the same E2E treatment.
Funded separately; nothing in v1 blocks on it, and the D2 vocabulary reserves the names.

## 7. Supersession notes

- The desktop-no-outbound decision is superseded by D1. Its three textual homes —
  `apps/cloud-server/src/outbound_webhooks.rs:11-14`, the `20260903_webhook_endpoints`
  migration comment, and `docs/guides/developer/EXTENDING.md` section 7.4 — are updated
  in slice 6, when the behaviour they describe stops being true. The cloud module header
  keeps its cloud-surface scope statement; only the desktop exclusion sentence changes,
  to point at this record.
- ADR-86 D3 is extended, not superseded: the plain-http allowance grows from
  loopback-only to the D5 private class under per-endpoint opt-in, for webhook delivery
  only. Sync, licence, and image-push origins keep the loopback-only rule. ADR-86's
  record should gain a pointer to D5 when slice 3 lands.
- ADR-87 is completed, not amended: its Phase 3 deferral ("LAN mode and webhooks are
  Phase 3, after scopes") is discharged for webhooks by this record. Its D1 cursors
  become the reconciliation contract (D6), its D4/D5 door and lifecycle discipline is
  the template for D4/D8, and its install-secret rotation rule gains the explicit
  webhook exception in D9.
- ADR-43 D7 (cloud transactional outbox) stands for the cloud surface. The local
  delivery daemon adopts its claim/lease discipline with a desktop-sized budget (D7);
  the two outboxes share no tables, rows, or receivers by default.
- Numbering assumes the companion LAN-exposure record takes ADR-88. If it lands under a
  different number, this record renumbers and the cross-references above are updated in
  the same commit; the decision content does not depend on the number.

## 8. Amendment (2026-12-30) — `X-OZ-Store-Id` is the authoritative store binding

Residual (2) from final verification: the envelope `store_id` can read
`"default"`. Investigation confirms there is no clean capture-time fix:
capture runs inside the store database's mutation transaction and, per D3,
never reads the endpoint registry — the registry and its per-endpoint store
binding live in the global DB and cannot join that transaction — and the
store database's own primary location is the baseline `default` row (name
and timezone copied onto it, id kept), so the fallback chain
sale-row store, else primary location, else `default` has no global store
id to stamp. Rewriting the body at fan-out or send time was rejected: D2
makes the canonical bytes immutable and byte-identical across attempts, and
the `(type, entity_id)` dedupe key must not move.

Instead, every attempt now carries **`X-OZ-Store-Id`: the endpoint's bound
store id** from the registry row, populated at the delivery engine's one
send call site and emitted by the sender beside `X-OZ-Event-Id` /
`X-OZ-Delivery-Id`. It is stable across retries of a delivery, present on
`ping` as on money events (same engine), and authoritative for receiver
routing and attribution even when the body's `store_id` reads `"default"`;
when the body stamp is a real store id it names the same store the header
binds, because fan-out only materialises a store's events (plus its
`default`-stamped rows) for endpoints bound to that store. A bound store id
that is empty or not a usable header value — only reachable from a tampered
registry row, since creation identity-validates it — refuses the send with
the stable code `invalid_store_id` before any connection, rather than
panicking the header builder or smuggling a second header. The receiver
contract is documented in EXTENDING section 7.7. What remains of the
residual is cosmetic: the signed body's capture-time stamp can still read
`"default"`, and receivers must route on the header, not the stamp.

## 9. Amendment (2026-12-30) — v1.1 stock and product events

The owner ordered v1.1 started 2026-12-30. Semantics recorded before
implementation, from a writer census of the tree at `15afdb46a`:

- **Vocabulary**: `stock.changed`, `stock.low`, `product.updated`, and
  `product.deleted`. This renames the reserved `stock.adjusted` (the event is
  latest-state, not an adjustment record) and adds `product.deleted` as its
  own type rather than a flag on `product.updated`, following every existing
  vocabulary (`product.deleted` sync, `ProductDeleted` domain, `sale.voided`
  separate from `sale.completed`): updated-subscribers must not receive a
  terminal event, read-back returns 404 after delete so the payload is
  self-contained, and `changed_fields` is meaningless for a delete.
  `product.created` stays unbuilt in this slice; opening stock announces via
  `stock.changed` when initial stock is positive at an originator create.
- **Repeatable types**: money events keep exactly-once `(type, entity_id)`.
  The four v1.1 types repeat per entity, so the partial unique index narrows
  to the money types and receivers dedupe v1.1 types on `X-OZ-Event-Id`,
  applying latest `occurred_at` (payloads are absolute latest state).
- **Coalescing**: capture of a repeatable type updates an existing
  same-`(type, entity_id)` event that has no delivery rows yet (latest body
  and `occurred_at`, same event id — never fanned out, so invisible to
  receivers); otherwise it inserts. This bounds rows with no endpoints,
  collapses a multi-line checkout inside its transaction, and caps delivery
  at one event per entity per poll window. Advancing `occurred_at` is
  latest-state semantics: it can make the event deliverable to a just-created
  endpoint and reclassifies against disabled intervals. Post-fan-out bodies
  are never rewritten. One exception, added 2026-12-30: a coalesced
  product.updated unions changed_fields across captures instead of
  latest-wins for that field (see the product.updated bullet).
- **`stock.changed`**: absolute `qty` per product+location (entity
  `product_id:location_id`), with `sku`, `delta`, `reason`. Capture inside
  the canonical stock writer and its legacy arms, origin-gated: sync
  appliers use explicit suppressed variants, originator doors capture.
  Sale/refund/void-pending/adjustment/transfer/stocktake/purchase seats all
  route through the canonical writer. `void_sale` does not restock and owes
  no event. Import writes no stock; rebuild/seed/derived writes suppressed.
- **`stock.low`**: only when a `stock_thresholds` row is configured
  (location-specific else global, enabled only; no invented default).
  Crossing down (`prev > threshold && new <= threshold`) fires once;
  rising above re-arms. The `<=` boundary matches the report/WhatsApp
  semantics; the synchronous alert writer's `<` divergence is documented,
  not silently changed here.
- **`product.updated`**: `sku`, `id`, `version`, `changed_fields` names only
  (no values; `cost_minor`/`default_supplier_id`/`notes` excluded entirely
  as local-only). Empty diff suppresses the event. One UI save spans three
  transactions (update, tax rates, attributes), so a save can emit two
  events with disjoint `changed_fields`; receivers must not dedupe by
  version. Tax-rate-only changes are uncaptured in v1.1 (residual).
  Category-unlink bulk and variants are suppressed/out of scope; image
  assignment captures `changed_fields:["image_hash"]` on real change.
  Import/snapshot/sync suppressed by seat; legacy sync create/delete reroute
  to suppressed arms.
  Superseding note (2026-12-30, residuals closed): tax-rate assignment
  changes capture `product.updated` with
  `changed_fields:["tax_rate_ids"]` on a real set change (reordering or
  duplicating the same ids captures nothing; the create door rides the
  same seat, so an opening assignment announces like opening stock),
  closing the tax residual (`022845ab7`). Pre-fan-out coalescing unions
  `changed_fields` (first-seen order, deduped) instead of
  latest-body-wins for that field, so one UI save normally yields one
  event naming every touched field; two events still occur when
  fan-out lands between the save's transactions, and receivers must
  still not dedupe by version (`bb12b3416`). Category-unlink bulk
  captures `changed_fields:["category_id"]` per unlinked product and
  variant create/update/delete capture `changed_fields:["variants"]`
  on the stored parent (a same-value variant update is an empty diff
  and captures nothing), closing the suppression residual
  (`acd023e5c`); a product capture-seat census pins every direct and
  field seat by file and count, with suppressed writers exactly the
  files absent from its table. The dead `modules/inventory` stock
  handler — never registered, writing `inventory`/`stock_summary`
  directly around the canonical stock writer and its capture — was
  removed rather than rerouted, and the census now fails if any
  module writes stock outside the canonical writer (`c8cc4b736`).
- **Downgrade**: an older binary reading an endpoint subscribed to v1.1
  types fails closed (`CorruptRow`) per existing registry validation.

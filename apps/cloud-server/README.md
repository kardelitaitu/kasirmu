# cloud-server

The headless cloud sync server: an Axum HTTP binary with no Tauri, no WebView and
no GUI. It serves the REST API and the sync push/pull endpoints on one port.

- **Package:** `kasirmu-cloud` · **Binary:** `kasirmu-cloud` · **Tier:** `apps/` · **Source of truth:** `src/main.rs` module doc
- **Depends on:** `foundation`, `kasirmu-api`, `kasirmu-core`, `kasirmu-logging`, `kasirmu-payment`, `platform-sync`

## Purpose

Terminals must reach their cloud copy. This process owns the HTTP surface,
conflict resolution, plan gating, rate limits and database access for that.

Run it in production behind a reverse proxy (or inside the unified image — see
[`apps/unified/README.md`](../unified/README.md)).

## Run

```bash
OZ_DB_PATH=/data/kasir.db OZ_API_PORT=3099 kasirmu-cloud
```

| Variable | Default | Meaning |
|---|---|---|
| `OZ_DB_PATH` | `var/kasir.db` | SQLite file. Unset or blank opens the default file (never a temporary database); surrounding whitespace is trimmed. Ignored when a PostgreSQL URL is set. |
| `OZ_DB_POOL_SIZE` | `8` | PostgreSQL pool size, 1–1024; unset/blank → 8, any other unusable value refuses the boot. Ignored for SQLite. |
| `OZ_LOG_FORMAT` | `plain` | Log format: unset/blank → plain; `json`/`plain` trimmed and case-insensitive; anything else refuses the boot. |
| `OZ_API_PORT` | `3099` | HTTP listen port. |
| `OZ_ADMIN_KEY` | — | Gates `POST /api/v1/tokens`. Unset = open (dev only). Fails **closed** under `OZ_PRODUCTION=1`. |
| `OZ_ENFORCE_PLANS` | — | `1`/`true`/`on` rejects free-plan sync with `403 plan_required`. Unset = gating **off**. |
| `OZ_REDIRECT_ONLY` | — | Serve only the migration redirect; no DB, prune, metrics or API. |
| `OZ_SYNC_REDIRECT_URL` | — | New server URL. `/api/sync/*` returns HTTP 421 `server_migrated`. |
| `OZ_WORKER_THREADS` | `2` | Tokio worker threads (`0` = logical CPU count). |
| `RUST_LOG` | `info` | Log filter. |
| `OZ_SMTP_HOST` | — | Quota-alert SMTP host. Unset = no quota-alert email. |
| `OZ_SMTP_PORT` | `587` | Quota-alert SMTP port. |
| `OZ_SMTP_USER` / `OZ_SMTP_PASSWORD` | — | Quota-alert SMTP credentials; either half present makes the relay TLS (below). |
| `OZ_SMTP_FROM` | `no-reply@kasir.mu` | Quota-alert From address. |

`config.rs` is the only place that reads the environment; every module receives
a `CloudServerConfig`.

## Layout

| Area | Files |
|---|---|
| Config and startup | `config.rs`, `shutdown.rs` |
| Sync | `sync_api.rs`, `conflict_resolution.rs`, `outbox.rs` |
| Storage | `db.rs`, `redis_backend.rs`, `prune.rs` |
| Auth and limits | `rate_limit.rs`, `quota_detector.rs` |
| Payments | `payment_api.rs`, `webhooks.rs` (+ `webhooks/refund_gate.rs`, `webhooks/midtrans.rs`), `midtrans_ledger.rs`, `outbound_webhooks.rs` |
| Ops | `metrics.rs`, `image_gc.rs`, `redirect.rs`, `openapi.rs` |
| Migration tool | `src/bin/migrate_sqlite_to_pg` |

## Invariants

- **Ledger sync is a receiver only; no terminal producer enqueues it yet.** The push materializer accepts `ledger.account.upsert`, `ledger.mapping.upsert`, `ledger.period.upsert`, and `ledger.journal.upsert` into `ledger_accounts`, `ledger_account_mappings`, `ledger_periods`, `ledger_journals`, and `ledger_lines`, tenant stamped from the authenticated tenant, never the payload. Journal replays validate balance, direction, currency, and that every line account exists same-tenant, same-currency, and active; an existing journal id is a silent no-op only when header and every line match; altered replay lines refuse. Account upserts validate type against the six-value allowlist and require any parent to exist same-tenant, same-currency; mapping upserts require the target account same-tenant, same-currency, and active; period upserts require parseable `starts_on` on/before `ends_on` — on SQLite and PostgreSQL alike, currency upper-cased. Ledger identities are global, not per-tenant: an account, journal, line, mapping, or period id already owned by another tenant refuses, as do a same-tenant account code or journal `(source_type, source_id)` already bound to a different id, duplicate line ids within one journal, a self-parented account or any parent chain that cycles back to the account, a same-tenant mapping `(currency, purpose, method)` key already bound to a different mapping id (method trimmed/lowercased, currency upper-cased, an inactive mapping still blocks), and a same-tenant period `(currency, starts_on)` window already bound to a different period id. Mapping purpose must be one of the ten posting purposes, `tender` exactly when a method is present, and the method is stored trimmed and lowercased (any non-blank tender method is accepted — no known-method whitelist). A period may close anonymously (`closed_at` with no `closed_by`); an open period naming a closer, a blank closer, or a non-RFC-3339 `closed_at` refuses. A period upsert updates only `ends_on`/`closed_at`/`closed_by` — `starts_on` and currency are immutable per id. Known gaps: no terminal producer yet. On PostgreSQL the account and mapping materializers bind `active` as the `BIGINT` 0/1 the column stores (and probe `active = 1`), so valid account/mapping upserts land on PostgreSQL as they do on SQLite; a journal replay whose lines arrive in a different order still reads as the same journal. PostgreSQL materializer refusals abort the push transaction with a generic `invalid ledger materializer input` error (journal payload mismatch keeps its specific message), so the refusal reason is not distinguishable from the error text alone — do not read this as ledger sync working end to end. The SQLite receiver — parsing, tenant-guarded upserts, balanced-journal materialization, replay, and refusals — is covered in `sync_store/materialize_tests.rs`; the PostgreSQL arms have only the opt-in `pg-tests` integration test in `sync_store_tests.rs`.

- **Outbound webhook fan-out is per-endpoint independent.** One failed enqueue does not starve later endpoints; failures aggregate into one error after the loop. A blank stored URL, signing secret, or event is refused at delivery planning — never signed with an empty key. Debug never prints the endpoint URL (public shape or internal row; the row secret likewise) or the metrics admin key (presence `Some(<redacted>)`/`None` only); serialization is unchanged and the admin listing still returns the URL to the key holder who registered it. The OpenAPI document stamps ADR-87 auth extensions on cloud-only operations too, and spec generation panics naming any unclassified cloud route.
- **QRIS charge amount refusals are 400, gateway failures are 502.** `POST /api/payment/midtrans/qris` with `amount_minor` outside `1..=1_000_000_000_000` (`MAX_MINOR_UNITS`, inclusive) is refused locally as `InvalidAmount` before any gateway call and answers `400` — permanent on retry, like the sibling body validations. Every other processor error answers `502`. The 400 body is plain text, not a structured error code; classify on the status.
- **QRIS idempotency keys are tenant-scoped; misuse refuses before the gateway.** A supplied `idempotency_key` (trimmed; blank counts as absent) and the derived tenant+sale key are both scoped to the JWT tenant with a length-prefixed tenant segment, so the same key string under two tenants — or hyphen-shifted tenant/sale pairs — never derive one gateway `order_id`. Before any gateway call, the ledger row under the predicted `order_id` is checked: a key already bound to a different sale or amount refuses `409` (`idempotency_key is already bound to a different charge; use a fresh key for a different sale or amount`, plain text, no structured code), and a ledger read failure refuses `500` with no charge attempted. An exact replay (same tenant, sale, amount) falls through to the gateway and returns the original order.
- **Stripe/Square webhook freshness refusals never panic on extreme timestamps.** Both verifiers refuse outside a ±300 s window (Stripe `t=` header, parsed before the HMAC check; Square signed `created_at`), compared with `abs_diff`: an extreme attacker-supplied Stripe `t=` (e.g. `i64::MIN`/`i64::MAX`) is an ordinary stale refusal answering `401`, never an arithmetic panic in the handler. Square's base64 signature must be canonical — trailing-only padding and zero discarded bits — so a non-canonical spelling of the correct HMAC refuses like a wrong signature.
- **Stripe secret rotation accepts any `v1`.** During rotation Stripe sends one `v1` per active secret; verification succeeds when any `v1` matches the configured secret, and a malformed sibling `v1` is skipped rather than vetoing a genuine delivery. A missing `t=`, a duplicate `t=` (exactly one timestamp — rotation duplicates `v1`, never `t`; a second `t=` refuses even when the copies agree), no `v1`, a stale timestamp, or no matching `v1` still refuses with `401` `invalid webhook signature`.
- **Concurrent customer conflicts fail closed on unreadable bodies.** Field-wise auto-merge requires both payloads to be JSON objects with disjoint fields; a missing or non-object payload flags for review (Medium) instead of merging and dropping a side. The conflict key is the first identity-shaped string of `entity_id` then `id` (non-empty, no whitespace or control characters); an empty, non-string, or padded `entity_id` falls through to `id`, and with neither usable the queue item id keys the conflict.
- **Validation is eager.** An invalid port or a missing production variable fails
  at startup with a clear message, not with a panic later.
- **TLS is required for PostgreSQL when `OZ_PRODUCTION=1`.** A `database_url`
  without `sslmode=require` fails rather than silently falling back to plaintext.
- **Credentialed alert SMTP is always TLS.** `alert_smtp_config` derives `use_tls` as port 465 (implicit TLS) **or any credential half present** — credentialed submission on 587 (or any non-465 port) is required STARTTLS, never plaintext; a half credential pair derives TLS and is refused by name at send time rather than downgraded. Only an unauthenticated relay on a non-465 port stays plaintext (the local-relay shape). This differs from the license server's sender, where the port alone chooses and every non-465 port requires STARTTLS.
- **No secrets in code.** Configuration comes from the environment (AGENTS.md §4).
- **No production `unsafe`.** The only `unsafe` is test-only `std::env::set_var`
  in `db_tests.rs`.
- Logging stays on stdout by design: the container already collects it.
- **A Midtrans settlement after refund/partial_refund/chargeback/
  partial_chargeback/void never finalizes.** The ledger terminal set is
  eight statuses — `settlement`, `capture`, `amount_mismatch`, `refund`,
  `partial_refund`, `chargeback`, `partial_chargeback`, `void` — held
  identically in `mark_status`'s SQL guard and the webhook's
  `is_terminal_ledger_status`; an out-of-order settlement notification
  after a recorded money-back status is logged and does not enqueue
  `finalize_sale` at the full gross (the net-kept rule the Stripe/Square
  refund gates apply). A money-back status is only recorded from a
  notification whose signed `status_code` is `200`, so a flipped pending
  notification cannot mint it. `expire`, `cancel` and `pending` stay
  non-terminal (a later signed settlement is late-paid).
- **Refunded Stripe/Square money never finalizes the full sale.** Paid
  Stripe (`charge.captured`/`payment_intent.succeeded`) and Square
  (`payment.created`/`payment.updated`, COMPLETED) events are compared net of refunds —
  collected amount minus `amount_refunded` / `refunded_money.amount` —
  against the issued payment row, so a charge captured then refunded (fully
  or partly) before delivery, or a post-refund Square update still reading
  COMPLETED at gross, is acknowledged `ignored`/`amount_currency_mismatch`
  and enqueues no `finalize_sale`. Unreadable refund state (`refunded=true`
  with no positive integer amount, a negative/non-integer amount, or a
  Square refund in another currency) fails closed the same way — including Square `refund_ids` naming
  refunds with no positive `refunded_money`, or a non-array
  `refund_ids`. Refund evidence is **terminal per payment**: a Stripe
  `charge.refunded`, a Square `refund.created`/`refund.updated`
  (payment named in `object.refund.payment_id`; explicitly
  `FAILED`/`REJECTED` refunds record nothing, partial refunds count),
  or a paid/completed event blocked by the net gate while carrying a
  positive or unreadable refund state records a
  `stripe-refunded-payment:<id>` / `square-refunded-payment:<id>`
  marker in `processed_webhooks`, never cleared. A later
  paid/completed delivery for that payment — e.g. a delayed gross
  event created before the refund — is acknowledged `ignored` with
  `reason:"refunded"` before sale lookup and enqueues no
  `finalize_sale`; the first evidence-bearing delivery still answers
  `amount_currency_mismatch`. An explicit zero refund with no
  `refund_ids` and no marker finalizes normally
  (`src/webhooks/refund_gate.rs`). Formal dispute evidence is terminal
  the same way, reusing those markers: a Stripe
  `charge.dispute.created`/`updated`/`closed` in a formal-dispute
  status (`needs_response`, `under_review`, `appeal_needs_response`,
  `appeal_under_review`, `lost`),
  `charge.dispute.funds_withdrawn`, a `charge.captured` carrying
  `disputed: true`, or a Square `dispute.created`/
  `dispute.state.updated`/`dispute.state.changed` in
  `EVIDENCE_REQUIRED`/`PROCESSING`/`LOST`/
  `ACCEPTED` (payment in `object.dispute.disputed_payment.payment_id`)
  blocks a delayed gross paid/completed delivery from finalizing.
  Inquiry states (`warning_*`, `INQUIRY_*`) and won/prevented disputes
  withdraw no money and record nothing.
- **A gateway reference naming more than one sale never finalizes.**
  `gateway_reference` has no uniqueness constraint, so the Stripe/Square sale
  lookup takes `DISTINCT (sale, tenant, amount, currency)` rows: no match is a
  404, a read failure is a 500, and more than one distinct match is a
  retryable 500 that finalizes neither sale and records no processed event —
  removing the duplicate payment row lets a provider redelivery finalize the
  real sale. Duplicate rows for the same sale and amount (sync replay of one
  tender) collapse and stay unambiguous.
- **`finalize_sale` is enqueued once per sale, not once per event.** Distinct
  paid events for one payment (Stripe `charge.captured` +
  `payment_intent.succeeded`, Square `payment.created` + `payment.updated`, a
  Midtrans settlement after a Stripe capture) each carry their own event id,
  so an existing `finalize_sale` queue row for the same tenant and sale
  payload (rows are retained 90 days) makes a later enqueue a no-op success.
  Fully concurrent Postgres deliveries can both pass the check; the SQLite
  arm is atomic under the connection lock.
- **Stale Stripe subscription events never move the plan.** Plan-changing
  events carry an applied-event watermark per tenant (the event `created`
  second); an older redelivery is accepted as `stale_event` with the plan
  unchanged, a same-second grant loses to a downgrade, and an unreadable
  watermark fails closed with a 500 so Stripe retries. A subscription-lifecycle event (`customer.subscription.*`, `checkout.session.completed`, `invoice.paid`) with no `created`, a non-positive `created`, or a `created` more than 300 s in the future is refused `400` (`missing event created timestamp` / `invalid event created timestamp`) before tenant resolution, so it can neither bypass the watermark nor freeze it past genuine events; old stamps stay legitimate (failed deliveries retry for days) and are ordered by the stale check, and payment events, which do not use `created`, are unaffected. Plan-changing events claim the watermark atomically — one conditional upsert before any customer-mapping or plan write — so concurrent deliveries (including across cloud instances sharing Postgres) cannot both pass and regress plan or watermark in opposite orders; the loser is acknowledged `stale_event` with nothing written. A retry of the identical stamp re-claims, so a claim followed by a mapping/plan failure still recovers on Stripe's retry. After writing its plan, a handler reconciles against the watermark (bounded at 16 passes, then 500 for retry) so the settled plan is always the newest claimed event's. A watermark whose plan half is not `pro`/`free` is corrupt and fails closed with 500, like an unreadable stamp. The Stripe customer→tenant mapping is ordered the same way across tenants: a per-customer watermark (`stripe-customer-mapping-watermark:{customer}` in `processed_webhooks`, `"<created>:<tenant>"`) is claimed by one conditional upsert before the mapping write, so an older event — or a same-second event naming a different tenant, where the first claim wins — leaves the mapping untouched while its own tenant's plan handling proceeds; an identical-stamp retry re-claims, a corrupt mapping watermark fails closed with 500, and the settled mapping reconciles to the newest claimed event (bounded at 16 passes, then 500 for retry).
- **A stale outbox outcome never overwrites a newer claim.** Both drainers (`record_delivery_outcome_sqlite` and `drain_pg` in `apps/cloud-server/src/outbox.rs`, `8bbf6ddd6`) record a delivery outcome only while the row is still `delivering` at the `attempts` count that claim read. If the 600 s lease expired mid-delivery and a newer claim has reclaimed the row (counting the interrupted attempt), the late outcome is discarded whether or not that claim has recorded its own outcome yet with a `stale outbox delivery outcome discarded` warning: a stale failure cannot resurrect a delivered row for another send, and a stale success cannot erase a dead-letter. This guards the recorded outcome only — the duplicate delivery itself can still have happened, so receivers must stay idempotent (dedupe on event `id`).
- **Outbound webhook DNS resolution is bounded at 5 s** (`DNS_RESOLVE_TIMEOUT`) during destination validation, before the 10 s HTTP client timeout applies, so a hanging resolver cannot stall the sequential outbox drainer until lease expiry. A lookup exceeding the bound fails as `Unresolvable` (`unresolvable_host`) — the same classification and retry/backoff as any other resolution failure; literal-IP destinations skip DNS, and the bound stops delivery waiting without cancelling the underlying `getaddrinfo`.
- **Unattempted outbox claims are released on outcome failure.** When recording a delivery outcome fails in either drainer, claimed-but-unattempted rows return to `pending` due immediately, guarded on `delivering` plus the claim `attempts` count and consuming no attempt; the attempted row stays under its lease. Release is best-effort (warn-only, the lease is the fallback) and the original outcome error is still returned.

## How to test

```bash
cargo test -p kasirmu-cloud
cargo check -p kasirmu-cloud
cargo run -p kasirmu-cloud --bin migrate_sqlite_to_pg -- --help   # the migration tool
```

## Related

- [`docs/operations/runbook.md`](../../docs/operations/runbook.md) — deployment and configuration.
- [`docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md`](../../docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md) — why the cloud is the single drain.
- [`platform/sync/README.md`](../../platform/sync/README.md) — the client half.

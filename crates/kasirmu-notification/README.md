# kasirmu-notification

Notification client for kasir.mu, with a WhatsApp Cloud API driver and a mock
driver for tests.

- **Package:** `kasirmu-notification` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Wiring status: INERT.** No shipped binary sends a notification today.

## Purpose

A small abstraction over "send this message to this number", so the domain code
does not know which provider is used.

**Why nothing sends today:** `platform/startup` wires the event-bus handlers
behind the `whatsapp-notifications` feature, that crate's `default = []`, and
neither Tauri shell enables it. Every handler is also opt-in per configured phone
number: an unset recipient skips its handler rather than messaging a placeholder.

## Public surface

| Item | What it does |
|---|---|
| `NotificationClient` | The trait: `send_template(...)`. |
| `WhatsAppClient` | The production driver, against the WhatsApp Cloud API. |
| `MockNotificationClient` | The test driver, with `sent_count()`. |
| `handlers` | Event-bus handlers; inert unless the feature is on. |
| `email_scheduler` | Email scheduling surface. |
| `NotificationError` | Error type. |

## Invariants

- **Credential-bearing clients refuse redirects and proxies.** WhatsApp sends do not follow redirects or honour environment/system proxies.
- **Local validation refuses before any network call.** Recipients must be strict E.164 (`+`, non-zero country code, 7-15 digits); template text parameters and currency fallback text must be non-blank and contain no control characters (newline, tab, carriage return, ESC, DEL, …) — refused locally before any network call; currency parameters need an uppercase ISO-4217 code, a non-negative `amount_1000`, and non-blank fallback text; text bodies cap at 4096 characters (not bytes). `TemplateParameter::currency` canonicalises a parseable code's spelling (`idr` stores and renders as `IDR`, so its own output passes the send path's uppercase check); an unparseable code is retained verbatim — never silently relabelled USD — and the send path refuses it. Pinned by `currency_constructor_canonicalises_code_spelling`.
- **No recipient, no message.** A handler with an unset phone number skips.
- **Dedupe claims release unless the provider accepted.** A handler panic, cancellation, or dropped send task releases its dedupe claim, so a retry is not suppressed by a send that never landed; only provider acceptance keeps the claim. The suppression window is 600 s and **restarts at provider acceptance**, not at claim time, so queueing/backoff before acceptance cannot eat the window and let a redelivery duplicate an accepted message; the restart is token-scoped and never resurrects a released or evicted claim; the refreshed claim also becomes the most recent entry, so capacity eviction cannot drop a just-accepted claim ahead of older ones. A WhatsApp 2xx body whose `messages[0].id` is missing or whitespace-only carries no acceptance signal and is an `Api` error, never an accepted send. Order-confirmation and payment-receipt dedupe keys canonicalise the sale currency's spelling, so a redelivery respelled in transit (`idr`/`Idr` for `IDR`) claims the same key and does not message the customer twice; an unparseable code (padded, wrong length, non-alpha) stays verbatim in the key — never trimmed into acceptance and never collapsed onto another code — and the send path refuses it and releases the claim. Pinned by `respelled_currency_redelivery_dedupes_for_order_and_receipt` and `dedupe_currency_canonicalises_only_parseable_spellings`.
- **WhatsApp `Retry-After` HTTP-dates need a four-digit year.** A date with any other year shape is malformed and the caller default applies, rather than an unbounded year being parsed.
- **WhatsApp send-response bodies cap at 64 KiB.** `handle_send_response` (shared by `send_template` and `send_text`) streams the body under `MAX_RESPONSE_BYTES` (65,536): a body of exactly the cap still parses, but the first chunk crossing it stops the read and the whole body is discarded, so an oversized provider error can no longer be buffered or logged whole. An over-cap 2xx is an `Api` error ("exceeds 65536 byte cap"), never an accepted send — acceptance is unknown, not disproven. An over-cap error response classifies by status and headers alone: 429 stays `RateLimited` with its `Retry-After` (or the 60 s default), and any other status is a generic `Api` error naming only the HTTP status, since the provider code/message — including the template-not-found code — was in the discarded body. A mid-body read failure parses the partial bytes as-is; an unparseable partial collapses exactly as a failed JSON read did.
- **A rejected scheduled-report recipient does not starve later recipients.** In `deliver_recipients`, an SMTP send failure is per-recipient: later recipients are still attempted and recorded in the delivery ledger immediately after their own send, and the first send failure (named by recipient position, never address) is returned only after the list is exhausted, so the period stays open and the next poll retries only recipients with no ledger row. A ledger-record failure still aborts the remaining list, since continuing would deliver reports the ledger cannot prove were delivered.
- **A panicking scheduler poll does not kill the loop.** Each 60-second email-report poll runs in its own task; a panic inside one poll (e.g. a render/transport unwrap on poisoned report data) is logged (`Email report scheduler poll panicked, continuing`) and the next poll retries on cadence, with the per-recipient delivery ledger ensuring the retry sends only to recipients still missing the report. Pinned by `scheduler_loop_survives_a_panicking_poll`.
- **The webhook is HMAC-verified** (`whatsapp.rs`) before a payload is trusted.
- **A mock driver exists for every capability** (AGENTS.md §6.4).
- `#![deny(unsafe_code)]`; the only `unsafe` is the test-only
  `std::env::set_var` in `whatsapp_tests.rs`, which carries its own file-level
  allow and runs under `serial_test`.
- `clippy::double_must_use` is allowed crate-wide because `async_trait` generates
  `#[must_use]` on methods that already return `Result`.

## How to test

```bash
cargo test -p kasirmu-notification
```

Turn the feature on to exercise the handlers end to end:

```bash
cargo check -p platform-startup --features whatsapp-notifications
```

## Related

- [`platform/startup/README.md`](../../platform/startup/README.md) — where the handlers are wired.
- [`docs/architecture/codebase-map.md`](../../docs/architecture/codebase-map.md) — the dependency edges.

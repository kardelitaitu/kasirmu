<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) ·
     Re-audit against the tracked tree at branch `0.0.42`. The previous stamp's own words are the
     finding: it recorded "EMV terminal still absent, as the page says" and passed, because the
     sentence was true — of THIS crate. A reader takes it as "no card-present support anywhere",
     and that stopped being the right reading at `ad908e96`, when the EDC device class moved to
     `kasirmu-hal` (`kasirmu_hal::EdcTerminal`, `kasirmu_hal::drivers::edc`) and the shells began
     resolving terminals from the HAL registry and failing closed. MAJOR because the omission
     runs in the dangerous direction for a payment crate: it hides that a card sale now REFUSES
     rather than silently approving on an armed mock, which is the fix a reader most needs to
     know about. Added both missing facts to §Status, including the one the module doc states and
     this page never carried — nothing in `apps/*-tauri` constructs a `PaymentRequest` today, so
     a defect here is latent, not a live money-path outage.
     · MINOR: the test count. The previous pass replaced a rotted constant (136) with another
     constant (187) and a promise to re-derive; measured 2026-12-09 it reads **192** (138
     `#[test]` + 54 `#[tokio::test]`, 12 `*_tests.rs` files). The number is now two dated
     readings beside the command, not a current-value claim.
     · VERIFIED AND LEFT ALONE: `PaymentProcessor` and its authorize→capture→refund→void
     lifecycle; the mock's counters and one-shot decline; the four adapters present under
     `drivers/` (stripe, square, qris, paddle); `webhook.rs` still a PLANNED stub whose
     `UnverifiedWebhookGuard` fails closed.
     · NOT re-measured: any live processor round-trip, and every webhook signature verifier
     (none exists to run). -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Re-audit; the 2026-08-29 body is merged at the bottom as original evidence. MINOR, and it is the one number this file carries: it said "136 unit tests pass". Re-measured with the same basis the 2026-08-29 pass used (test functions under src/, drivers/ included) — **187** at HEAD (135 `#[test]` + 52 `#[tokio::test]`, 12 `*_tests.rs` files). Rather than set a new constant that rots the same way, the count now stands beside its own re-derive command, which is the convention this campaign applies to every moving figure. VERIFIED AND LEFT ALONE: the PaymentProcessor trait and its authorize→capture→refund→void lifecycle plus the sale() default (processor.rs:43); MockPaymentProcessor and its counters/one-shot decline-timeout; the four real adapters (stripe, square, qris, paddle) all present under drivers/; EMV terminal still absent, as the page says. NOT re-measured: any live processor round-trip and the webhook signature verification (webhook.rs is a planned stub). · Superseded 2026-08-29 body follows as plain quoted text:

Audit stamp: 2026-08-29 · docs-auditor · status: ACCURATE (2 findings repaired) · F1: "35 unit tests pass" -> 136 in src/ (incl. drivers/) · F2: "Next: real adapters (Stripe, Square, EMV terminal)" -> Stripe, Square, QRIS, Paddle already exist; EMV terminal not present · verified accurate: PaymentProcessor trait in processor.rs:37 with authorize/capture/refund/void/sale lifecycle + receipt/device_info; MockPaymentProcessor in drivers/mock.rs -->

# kasirmu-payment

Payment processor abstraction for kasir.mu.

## Status

`webhook.rs` is a planned stub: `UnverifiedWebhookGuard` fails closed (`Unsupported`, terminal — never retryable) on every delivery, signed-shaped or replayed; the `WebhookVerifier` contract requires any future verifier to return `Ok` only for a signature verified against the raw body bytes, with replay deduplication left to the caller.

✅ `PaymentProcessor` trait defined with the full lifecycle:
`authorize → capture → refund → void`. Includes a `sale()`
default implementation (authorize + capture in one call).

✅ `MockPaymentProcessor` — programmable test double with call
counters, one-shot decline/timeout simulation; built with the unsupported
flag, every method (authorize/capture/sale/refund/void/receipt) refuses
`Unsupported`, never a success.

Real adapters: Stripe (`drivers/stripe.rs`), Square (`drivers/square.rs`),
QRIS (`drivers/qris.rs`), Paddle (`drivers/paddle.rs`). The three live gateway drivers (Stripe, Square, Midtrans QRIS) send through one hardened HTTP client: no environment/system proxy, redirects never followed, 10s connect / 30s total. If that client cannot be built, calls refuse with a network error instead of falling back to a plain client. Gateway responses that name no transaction are refused, never reported as success: Square (`verify_payment`) and Stripe (`verify_intent`) reject a blank payment/intent id as `PaymentError::InvalidResponse` on authorize, capture, void and receipt; QRIS capture rejects a blank transaction id and a status body whose echoed order/transaction ids both differ from the requested one, QRIS void honours the cancel body's own verdict (non-`200` is an error, not a silent unconfirmed success) and rejects a blank cancel id, and QRIS receipt rejects a blank transaction id and accepts either echoed id, including the transaction id capture returns; a status body whose order and transaction ids both differ from the requested one is refused. QRIS linkage must be proven by an echoed id on every door: a duplicate-charge status body, a refund lookup, a refund response, or a cancel (void) response whose echoed order and transaction ids both differ from the requested one — including an empty `order_id` — is refused (`InvalidResponse`, or the duplicate error on the duplicate door), never resolved or booked `Confirmed` on amount or a foreign id alone. A duplicate QRIS `authorize` resolves through capture only when the landed transaction's amount and currency exactly match the request; a same-order-id charge for a different amount (key reuse/collision), or a failed resolve, returns the original `Duplicate` error — never success booked at the landed amount. QRIS capture likewise refuses a settlement body stating a non-IDR currency (`InvalidResponse`) instead of booking its bare minor units as rupiah; an absent currency stays acceptable for older bodies — the same stated-currency rule refund and receipt already apply. QRIS doors likewise refuse a gateway body stating a non-QRIS `payment_type` (`InvalidResponse` — a settled `credit_card` transaction on the same merchant account, via order-id reuse or a foreign transaction id, never books as a Confirmed QRIS capture, receipt, or refund); an absent `payment_type` stays acceptable for older bodies, as with currency. The check runs on charge verify, on the status fetch behind receipt/refund/duplicate-resolve, and in the capture poll, where it refuses immediately instead of polling a body that will never become this QR's settlement. The one asymmetry is a fresh charge: a blank `transaction_id` with the echoed order id, matching amount and pending state still issues (`Issued`, handle = derived order id), since refusing would strand a live QR; capture still refuses a settled body whose transaction id stays blank. A gateway refund is `Confirmed` only when the money is actually returning: Stripe reports `success: true` with phase `Confirmed` solely for a `succeeded` refund, and `pending`/`failed`/`canceled`/`requires_action` refunds report `success: false` with phase `Issued` and the raw status in `message` — the same rule Square applies (only `COMPLETED`/`APPROVED` confirm) — so a phase-checking caller never books money the gateway may still fail to return. The same phase rule covers authorize, capture, and void on both drivers: `Confirmed` only on success, a non-success result is `success: false` with phase `Issued`. A refund additionally refuses locally, before submitting, unless the original actually captured: Stripe proceeds only from `succeeded` (`canceled` refuses `Declined`; `requires_capture` and the other pre-capture/processing/unknown states refuse `InvalidResponse`), Square only from `COMPLETED` (`CANCELED`/`FAILED` refuse `Declined`; `APPROVED`/`PENDING`/unknown refuse `InvalidResponse`). Amounts are bounded at both doors: a stated charge, sale, or refund amount outside `1..=MAX_MINOR_UNITS` (1,000,000,000,000 minor units, boundary inclusive) is refused locally with `PaymentError::InvalidAmount` before any gateway call — Stripe, Square, QRIS, the mock, and the default `sale()` alike — and a gateway-echoed amount outside that range (Square authorize/capture/void/receipt and refund figures; QRIS capture/receipt `gross_amount` and refund figures) is refused as `PaymentError::InvalidResponse` rather than booked. A QRIS refund is additionally capped at the original charge: the original `gross_amount` is validated in `1..=MAX_MINOR_UNITS` on every refund shape (`InvalidResponse`), a stated refund above the original refuses locally as `InvalidAmount` before submission, and a full-refund gateway echo above the original refuses as `InvalidResponse` rather than booking money the gateway never took. A Stripe refund is capped the same way: both shapes fetch the original intent first, the ceiling is the captured amount (`amount_received` when non-zero, else the authorized `amount`; no captured amount on a `succeeded` intent refuses `InvalidAmount` before submission), a stated refund above the ceiling or in another currency refuses locally, and a refund echo above the ceiling or in another currency — or outside `1..=MAX_MINOR_UNITS` — refuses as `InvalidResponse`; a stated amount must still echo exactly. A Square refund is capped at the refundable remainder, not the gross: the lookup's `refunded_money` is subtracted from `amount_money`, a full refund (`None`) submits only that remainder, and a stated amount above it refuses locally as `InvalidAmount` before submission, as does a payment with no balance remaining. A `refunded_money` in another currency or outside `0..=` the gross, or `refund_ids` naming prior refunds without a positive refunded figure, refuses as `InvalidResponse` — the remainder is unreadable and is never guessed as the gross (`drivers/square.rs:654`). The Paddle driver remains a stub returning `Unsupported`. QRIS charge/action Debug redacts the `qr_code_url`/`qr_string` payload (presence only) and action URLs (the action name stays); transaction/order/amount/status remain visible and gateway payload handling is unchanged. QRIS capture polling treats `deny`, `cancel`, and `failure` as terminal `PaymentError::Declined` on first sight — a definitively failed transaction never polls out the budget into a transient `Timeout` that would invite a fallback retry; `expire` surfaces as `Expired`, and only still-pending statuses poll to `Timeout`. Every gateway transaction/order id interpolated into a request path travels as one percent-encoded segment (`gateway_id_segment`, `drivers/mod.rs`) — four id sites in each live driver (capture/void/refund/receipt and QRIS status polling) — so a `/`, `?`, or `#` in a caller-supplied id cannot re-aim the credentialed request at a different endpoint or transaction, `.`/`..` encode to `%2E` forms instead of traversing, clean gateway ids pass through byte-identical, and a blank id refuses `InvalidResponse` locally instead of addressing the collection endpoint.

QRIS `order_id` derivation honours the caller's dedup promise: only an absent or blank `idempotency_key` mints a fresh order id. Any non-blank key — including one that sanitises to nothing, such as `"!!!"` — derives a deterministic `QRIS-…` id from the full raw key, so a resilience-layer retry reuses the same Midtrans transaction instead of minting a second charge; distinct junk-only keys still derive distinct ids.

`ResilientProcessor`/`CircuitBreaker` (`src/resilience.rs`) wrap a processor with bounded full-jitter retries on transient errors and a Closed/Open/HalfOpen breaker admitting exactly one HalfOpen probe. `allow_request` returns a `BreakerAdmission` that must be held for the call's duration and presented when recording the outcome: if the probe caller is cancelled before an outcome is recorded, dropping the admission releases the probe slot so the next caller becomes the probe instead of every later payment failing fast for the life of the process, and a completion admitted in an earlier breaker era is stale evidence that can neither close an Open breaker early nor settle it under its live probe.

**This crate is the layer above the devices, and two things follow from that** — both stated
in [`src/lib.rs`](src/lib.rs)'s module doc, neither visible from this page until 2026-12-09:

- **Card-present terminals are not here.** An EDC/EMV terminal is a device, so its trait and
  drivers live in `kasirmu-hal` — `kasirmu_hal::EdcTerminal`, `kasirmu_hal::drivers::edc`, and
  a registry category to hold them. Since `ad908e96` the shells resolve a terminal from that
  registry and **fail closed** when none is configured, instead of the old armed mock that
  could report an approval with no terminal present. Those drivers are still stubs: every
  operation returns `HalError::Unsupported`. So "no EMV support" was the right reading in
  2026-08 and the wrong one now — the device class exists and refuses.
- **Nothing calls `authorize` today.** No `apps/*-tauri` code constructs a `PaymentRequest` or
  invokes the trait; the live till settles tenders locally. A latent defect in this crate is
  therefore not a live money-path outage, and the module doc says so in as many words because
  an earlier version of it claimed the cashier's flow used the trait.

**Test count (re-derive, do not quote a fixed number):**
`grep -rE '#\[(tokio::)?test\]' crates/kasirmu-payment/src | wc -l`
The page pinned **187** (135 + 52, across 12 `*_tests.rs` files) on 2026-10-11 and it read
**192** (138 + 54) on 2026-12-09 — two readings, eight weeks, no stale constant left behind.

> last audited 29-12-26 by docs-auditor

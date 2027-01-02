# foundation

The bottom tier of the kasir.mu workspace. It holds the value types, contracts
and error types that every other crate shares. It has no database, no network,
no filesystem and no platform service.

- **Package:** `foundation` · **Tier:** `foundation/` · **Depends on:** nothing in the workspace
- **Source of truth for this page:** `src/lib.rs` module doc, `Cargo.toml`

## Purpose

Everything below `kasirmu-core` lives here, so a dependency taken here is taken
on by every crate. The rule in `src/lib.rs` is: **pure computation, value types
and thin facades are welcome; a database driver, an async runtime, network or
filesystem IO, or a platform service is not.**

Two exceptions are recorded rather than hidden: `tracing` (a facade that does
nothing without a subscriber) and `chrono` (used by sales constructors that
stamp `created_at`). Both arrived on 2026-09-28 with moved domain types, and the
reasoning is in `docs/decisions/2026-09-28-adr61-architecture-boundary-rule-tiers.md`.

## Public surface

| Module | Contents |
|---|---|
| `assignments` | Role-assignment scope types and fail-closed scope evaluation (`ScopeMode`, `ScopeType`, `AssignmentSpec`, `Assignment`); persistence stays in `kasirmu-core`, which re-exports these names. Moved from core 2026-12-30. |
| `money` | `Money` (i64 minor units) and `Currency`. Never `f32`/`f64`. |
| `sku` | `Sku`, `LineId`. |
| `cart` | `Cart`, `CartLine`, `CartId`, `CartError`. |
| `percentage` | Percentage arithmetic used by tax and discounts. |
| `contracts` | `Module`, `Service`, `EventHandler` traits. |
| `enums` | Shared enums such as `SaleStatus`, `PaymentMethod`. |
| `errors` | Shared error types. |
| `dto`, `contact`, `customer`, `inventory`, `loyalty`, `sales`, `tax`, `terminal` | DTOs and value types for those domains. |
| `barcode`, `validation`, `constants`, `events` | Parsing, range checks, shared constants, event payloads. |
| `identity` | Identity normalisation/classification seam (`trimmed_identity`, strict-control variant, `classify_identity`, `validate_identity`, `validate_identity_exact`, `identity_bearing_core` — edge whitespace/control-stripped core for bearing comparisons only, never to normalise a stored identity into the spelling it almost names (interior characters stay) — plus the optional-reference forms `validate_optional_identity_exact` / `first_noncanonical_reference` — absent is legitimate, present must be blank/padded/control-free) and the CRDT tenant gate. |
| `updater` | Android update manifest/DTO shapes and the pure `decide_update` decision (URL trust injected by the shell). |
| `ledger_stamp` | Ledger-stamp parsing and candidate choice for the licence anti-rollback floor (`parse_ledger_stamp`, `ledger_window_threshold`, `choose_ledger_max`). Only canonical-width `YYYY-MM-DD` field dates parse — a single-digit spelling (`2026-9-05 …`) is garbage, surfaces raw, and callers fail closed; the winning instant renders exactly (millisecond shape when aligned, wider fraction below a millisecond), never truncated under the floor. |
| `timestamp` | Sync timestamp seam: RFC 3339 parse with no trim or guessing, canonical UTC-millisecond `Z` rendering, 2000-01-01 floor and future-skew bounds (`bounded_stamp`/`bounded_stamps`), and half-open window parsing, plus stored-deadline verdicts for TEXT deadline columns (`stored_deadline_live`/`expired_stored_deadline_ids`): judged as instants through the time-verdict seam, absent means live, and an unparseable stored deadline fails closed as expired. |
| `webhook_destination` | Webhook destination address classification (ADR-89 D5): `classify_ip`/`is_public_unicast` split addresses into Public, PrivateOrLoopback (RFC 1918/ULA/loopback, private class only) and AlwaysBlocked (link-local/metadata, multicast, CGNAT, documentation/benchmark, reserved, unspecified, `0.0.0.0/8`, `192.88.99.2/32`, and every IPv6 address outside the `2000::/3` global-unicast allocation); mapped/6to4/NAT64 judged by the embedded IPv4. Shared by the local and cloud senders. |
| `time_verdict` | Deadline/window/freshness verdicts with the boundary named (`deadline_verdict`/`window_verdict`/`freshness_verdict`, `Boundary::Exclusive/Inclusive`); hand-rolled expiry comparisons outside the seam are censused by `verify-time-verdicts.py`. |

Production tests live in sibling `*_tests.rs` files (`money.rs` → `money_tests.rs`),
wired at the bottom of each production file. Property tests are the
`*_proptests.rs` files.

## Invariants

- **Money is `i64` minor units.** The arithmetic in `money.rs` and `percentage.rs`
  is overflow-checked (`checked_*`), currency mismatch returns `None`, and
  `format_minor` is safe for `i64::MIN`.
- **Money wire shape is a named map, currency canonical-or-refuse.** `Money`
  serialises as `{"minor_units": <i64>, "currency": "<CODE>"}` and
  deserialises from that map only — the positional seq form (`[5,"USD"]`)
  refuses; unknown fields are tolerated, duplicate or missing
  `minor_units`/`currency` refuse. `Currency` bytes are public, so
  serialisation re-parses them: a minted lowercase code emits canonical
  uppercase (`usd` → `USD`), and bytes that are not a three-letter
  alphabetic code refuse at serialise time rather than writing money that
  reads back as a different currency or not at all. `Currency` as a JSON map key canonicalises, so two spellings of one code in one object collapse last-wins; do not key a map by `Currency` over untrusted JSON.
- **Loyalty/lifetime-spend reversals never over-reverse.** Both reversal deltas are cumulative-target based and floored at zero; a negative prior cumulative refund or prior reversal (corrupt rows) reads as zero already reversed — including the lifetime-spend legacy branch for a non-positive sale total, where the delta is `max(cumulative - max(prior, 0), 0)` and never exceeds the cumulative refund itself.
- **Contact values are header/terminal-safe.** `Email` refuses whitespace or control characters anywhere after end-trimming; `Phone` refuses control characters (spaces and punctuation stay valid). Both refusals apply on deserialize too, so a stored or wire value carrying CR/LF/ESC/NUL never reads back as a validated contact.
- **Product identity values are printer/terminal-safe.** `Barcode` and `Sku` trim padding, then refuse any remaining control character (ESC, newline, NUL, DEL): `Barcode::new` returns a `ValidationError` on `barcode`, `Sku::try_new` returns `None`, `Sku::new` panics, and deserialisation shares both doors, so a stored or wire value carrying one never reads back as a validated code — a stored barcode degrades to absent instead.
- **Range validation fails closed on unordered values.** `validate_range` refuses a NaN value or NaN bound (and infinities outside the range) instead of admitting it; inclusive bounds are unchanged. Its only production caller today is the integer `validate_money_range`, so this is a library-surface guarantee for float callers, not a changed discount door.
- **Gift-card numbers never print, and new ledger notes never carry one.** `GiftCard` and `IssueGiftCardInput` carry hand-written `Debug` impls that render `card_number` as `<redacted>`, `GiftCardTransaction` renders its whole `notes` field as `<redacted>`, and `GiftCardFilter` renders its `search` term as `<redacted>` (presence only), since search matches `card_number` and can carry the full number verbatim — pre-2026-12-31 issue/top-up notes embedded the full number, so stored legacy rows still do. The wrappers nesting these types (`GiftCardWithTransactions`, `RedeemGiftCardResult`) inherit the redaction through their derived `Debug`. Since 2026-12-31 the issue/top-up note constructors take no card number at all (`Issued gift card with …`, `Top-up of …`; the row's `gift_card_id` is the handle), so new stored notes are clean; legacy notes are not scrubbed. The number is the sole bearer credential for the balance since the PIN was removed. Serialisation is unchanged; only `{:?}` output and new note text are affected.
- **Gift-card issue refuses an unaccountable or unredeemable card.** `validate_issue_input` refuses a blank `created_by` (`Validation` on `created_by`) and a present `expiry_date` that is not an exact RFC 3339 timestamp — no trimming, so padded or date-only spellings refuse — or that has already passed (`Validation` on `expiry_date`, same inclusive boundary and clock as the redeem/top-up doors). An unparseable stored expiry reads as expired at redemption, so accepting one would mint active stored value that can never be released. The card number itself refuses blank/invisible-only/control-only spellings and any control or invisible format character in the trimmed spelling (`Validation` on `card_number`). These checks run after amount, ceiling, card number, and currency.
- **Cart totals conserve.** `subtotal == total + discount_amount`; a persisted
  negative fixed discount reads as no fixed discount in both `total` and
  `discount_amount`, and the fixed-discount cap is floored at zero so it can
  never raise a payable. A persisted line with `qty <= 0` or a negative unit or
  overridden price (reachable only by deserializing past the doors; zero is a
  legitimate comped line) fails closed: `CartLine::total`, `Cart::total`, and
  `discount_amount` all return `None` rather than computing a negative payable
  or discount.
- **No IO in this tier.** A change that adds a driver, a runtime or a platform
  call breaks the boundary the whole workspace depends on.
- `#![deny(unsafe_code)]` at the crate root.
- `clippy::pedantic` is enabled here at the crate root, not in `Cargo.toml`:
  the workspace `[lints]` table and a local `[lints.clippy]` table cannot be
  combined.

## How to test

```bash
cargo test -p foundation
cargo test -p foundation money::      # one module
```

## Related

- [`ARCHITECTURE.md`](../ARCHITECTURE.md) — how the tiers fit together.
- [`docs/architecture/codebase-map.md`](../docs/architecture/codebase-map.md) — every component and its edges.
- [`crates/kasirmu-core/README.md`](../crates/kasirmu-core/README.md) — the next tier up.

**Topology (2026-12-25, policy E):** `topology` (semantic validation of the topology graph + vendored `topologySemantics.json` contract, moved from kasirmu-core; core re-exports) and `workspace_type` (workspace type keys) now live here. `serde_json` is a third recorded exception beside tracing/chrono (pure data-format, per Cargo.toml).

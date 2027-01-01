<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit; the 2026-10-08 body is merged below as original evidence. RE-DERIVED at HEAD: all twelve public symbols the two examples use exist in src/ (QrisPayload, QrisBuilder, from_image, from_bytes, to_qr_png, to_qr_svg, to_qr_png_with_logo, into_dynamic, and the nmid/merchant_name/merchant_city/merchant_category_code accessors); the three feature flags match `crates/qris-core/Cargo.toml`'s [features] block exactly (decode -> rqrr+image, render -> qrcode+image, serde -> serde, all default-off); and the MSRV 1.88 matches `rust-version` in the root Cargo.toml:39. The crate is deliberately not `kasirmu-*`-prefixed and remains a standalone codec. NOT re-measured: a real QRIS scan or an EMVCo-conformance check against a live payload. · Superseded 2026-10-08 body follows as plain quoted text:

Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · First audit stamp this file has carried — it was the only README of the 31 under modules/, crates/, platform/, ops/ and ui/ without one. Repaired: §MSRV said "Rust 1.88 or newer (matches the workspace MSRV of the oz-pos project)" — the project was renamed, and the MSRV now reads from the root Cargo.toml, so it cites that instead. Everything else was verified rather than assumed: the three feature flags (`decode`, `render`, `serde`) match crates/qris-core/Cargo.toml's [features] block exactly, MSRV 1.88 matches rust-version in the root manifest, and every public symbol the two code examples use exists in crates/qris-core/src (QrisPayload, QrisBuilder, from_image, from_bytes, to_qr_png/_svg/_with_logo, into_dynamic, and the merchant fields). The crate is deliberately NOT named kasirmu-* — it is a standalone QRIS codec, which is why the crate-name prefix checks allow it. · Repaired against branch 0.0.41. -->

# qris-core

[![License: Proprietary](https://img.shields.io/badge/license-Proprietary-red.svg)](../../LICENSE)

Parse, build, decode, and render **QRIS** (Quick Response Code Indonesian Standard)
QR payment payloads in Rust.

QRIS is Indonesia's national QR payment standard, built on the
[EMVCo Merchant-Presented Mode (MPM)](https://www.emvco.com) TLV specification.

## Features

- **Parse** any QRIS string — extracts NMID, merchant details, amount, tip/fee block
- **Tip/fee** — fixed, percentage, or consumer-prompted (`QrisBuilder::tip_prompted`, tag 55=`"01"`), with tip/fee pairing enforced and NMID/postal validation on build; the API percent grammar (`is_valid_percent_str`/`calculate_percentage_fee`) trims surrounding whitespace, accepts `.5`/`1.` and at most 4 fractional digits, and refuses a bare `"."` as `InvalidAmount` rather than pricing it at 0% — the wire tag-57 form is stricter and refuses `.5`/`1.` too
- **Build** a QRIS payload from NMID + merchant details, with optional amount and convenience fees
- **Validate** — `validate_all` refuses a transaction amount that does not parse (including past `u64::MAX`) or is zero, matching the parser — and the same `u64::MAX` bound applies to a fixed convenience fee (tag 56) at parse, build, and validate, so a fee that would re-parse to an error downstream refuses as `InvalidAmount` instead of emitting — and any `extra` tag that is known, duplicated, or past 99 (unemittable in the two-digit wire format), including known nested sub-tags in merchant-account and additional-data slots; `QrisBuilder::build` refuses the same, and unknown slot-0 sub-tags survive a `from_payload` round-trip. `from_payload` preserves the primary merchant-account slot tag (51 = QRIS aggregator, 26–45 = dedicated acquirers) instead of renumbering it to 26; a fresh builder defaults to 26, a primary tag outside 26–51 refuses, and extra merchant accounts take a unique tag in 26–51 distinct from the primary. Three refusal families apply consistently at parse, build, validate, and serialize: any field value past 99 **bytes** (typed or extra — 25 four-byte characters already overflow), a nested container (merchant-account slot or tag 62) whose encoded sub-tags sum past 99, and display-control characters in text (C0/C1/DEL, bidi embeddings/overrides/isolates/marks, invisible format characters; ZWNJ/ZWJ stay allowed for scripts that need them). Parse also refuses an empty or whitespace-only known field — provider GUID, merchant PAN/criteria, postal code, and the known additional-data labels — as `InvalidTagValue`, the same empty-or-whitespace-only rule validate and the builder apply; unknown sub-tags are opaque and unaffected. An empty additional-data template itself — wire `6200` at parse, or a present-but-empty `AdditionalData` (no known labels and no unknown sub-tags) in `validate_all` — likewise refuses as `InvalidTagValue` ("additional data template must not be empty when present"), since the serialiser would silently drop it; a template carrying only an unknown sub-tag is not empty. The serializer is a money-field door too: `to_qris_string` (and therefore the PNG/SVG renderers) refuses a static payload carrying an amount (`InvalidTagValue`, tag 54), a dynamic payload with none (`MissingTag`), a transaction amount that is zero, signed, spaced, fractioned past `.00`, or past `u64::MAX`, a fixed tip that is not wire-form or past `u64::MAX`, and a percentage tip outside the wire percent grammar or past 100 — all `InvalidAmount` — so a hand-built or serde-constructed payload cannot mint a CRC-valid QR this crate itself would not parse back. A zero fixed tip remains emittable. The serializer is a tag-identity door too: `to_qris_string` refuses a known top-level tag (00, 01, or 26–63) or a repeated unknown tag in `extra`, a duplicated merchant slot or a slot tag outside 26–51 (`InvalidTagValue`), and a known nested sub-tag (slot 00–03, tag-62 01–08) smuggled through an `extra` vec — all `DuplicateTag` unless noted — matching parse, `validate()`, and the builder, so a hand-built or serde-constructed payload cannot mint a CRC-valid duplicate amount or NMID. Repeated *unknown* nested sub-tags stay legitimate and round-trip verbatim. The serializer is a typed-field door too: `to_qris_string` refuses a missing merchant account, malformed NMID, blank GUID/PAN/criteria or additional-data label, and malformed MCC/currency/country/name/city/postal code, matching parse. Total size is capped at every door: a payload whose wire form (CRC included) exceeds `MAX_QRIS_PAYLOAD_BYTES` (4096; exactly 4096 is legitimate) refuses as `TooLong` at parse, `validate_all`, `QrisBuilder::build`, `into_dynamic`, and `to_qris_string`.
- **Decode** a QR code image and parse the QRIS string (`decode` feature)
- **Render** a QRIS payload to PNG or SVG (`render` feature), with optional logo overlay
- **CRC-16/CCITT** verified on parse and recalculated on every serialisation
- **NMID parsing** — splits into country code, acquirer code, merchant number
- **Notification parsing** — `parse_notification` accepts only exact, case-sensitive known bank/e-wallet package names (case-variant and prefix spoofs are refused) and refuses wallet top-up phrasing (`top up`/`top-up`/`topup`, `isi saldo`), outgoing direction/spend/subject phrasing (including owner-as-payer you/your and `pembayaran anda/kamu/mu` forms with no destination, mirrored in the Android twin, including debt repayment `pembayaran pinjaman/kredit/utang/hutang` and expense/balance-decrease phrasing `pengeluaran`/`pengeluaranmu`/`pengeluarannya`/`berkurang`), and abbreviated (`Rp50rb`) or space/separator-grouped (`Rp 50 000`, `Rp 50-000`) amounts whose captured digits are not the amount, so the account holder funding their own wallet or paying out cannot auto-confirm a sale; keyword matching scans two normalisations first — spaced (NBSP/zero-width separators become spaces, so joined phrases refuse as their ASCII spelling) and stripped (zero-width characters removed, so a split word such as `mem` + ZWSP + `bayar` rejoins and refuses) — in both the Rust parser and the Android twin; both parsers additionally scan a refusal-only third reading with exotic whitespace and format characters removed outright (a reject word split by NBSP still refuses, a payment keyword split the same way does not auto-confirm, and ASCII whitespace is never joined across). Balance/fee-labelled figures are set aside as non-payment figures, and punctuation does not sever the label — the dot in `Saldo Rp. 50.000` is currency spelling and a comma/semicolon/line break between label and figure (or before a trailing label) is apposition, while a label in its own earlier sentence and the payment phrase `saldo masuk` do not taint the figure. Refused notifications fall back to manual confirmation. Full refusal contract: the api-reference QRIS listener paragraph
- **MCC lookup** — human-readable descriptions for 100+ Merchant Category Codes

## Quick start

```toml
[dependencies]
qris-core = { workspace = true }

# Enable QR image decoding and rendering:
# qris-core = { workspace = true, features = ["decode", "render"] }
```

### Flow 1 — Read a QR sticker, extract the NMID and merchant details

```rust,no_run
use qris_core::QrisPayload;

// From an image file (requires `decode` feature)
let payload = QrisPayload::from_image("merchant_sticker.png")?;
println!("NMID:     {}", payload.nmid());
println!("Merchant: {}", payload.merchant_name);
println!("City:     {}", payload.merchant_city);

// Or from a raw QRIS string
let payload = QrisPayload::parse("000201010211...")?;
```

### Flow 2 — Build a dynamic QR from NMID and render to PNG

```rust,no_run
use qris_core::QrisBuilder;

let png = QrisBuilder::new()
    .nmid("ID1020001234567")
    .merchant_name("Warung Sayur Bu Sugeng")
    .merchant_city("Kab. Demak")
    .merchant_category_code("5812")
    .amount("50000")       // IDR 50,000 — makes it a dynamic QR
    .build()?
    .to_qr_png(300)?;     // requires `render` feature

std::fs::write("dynamic.png", png)?;
```

### Static → Dynamic conversion (common POS pattern)

```rust,no_run
let static_payload = QrisPayload::from_image("sticker.png")?;

// For each transaction:
let dynamic_png = static_payload
    .clone()
    .into_dynamic("75000")?
    .to_qr_png(300)?;
```

## Feature flags

| Feature  | Default | Adds              | Enables |
|----------|---------|-------------------|---------|
| `decode` | off     | `rqrr`, `image`   | `QrisPayload::from_image`, `from_bytes` |
| `render` | off     | `qrcode`, `image` | `QrisPayload::to_qr_png`, `to_qr_svg`, `to_qr_png_with_logo` |
| `serde`  | off     | `serde`           | `Serialize` / `Deserialize` on all data types |

## MSRV

Rust **1.88** or newer (matches the workspace MSRV — `rust-version = "1.88"` in the root `Cargo.toml`).

## License

**Proprietary and Confidential — Copyright (c) 2024-2026 kasir.mu Contributors / All Rights Reserved.**

Part of the proprietary kasir.mu workspace: this crate is not published and is not open
source. See the repository [LICENSE](../../LICENSE) for terms and restrictions.

> last audited 11-10-26 by docs-auditor

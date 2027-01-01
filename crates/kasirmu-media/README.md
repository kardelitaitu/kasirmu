# kasirmu-media

Image processing for product photos, category icons and store logos.

- **Package:** `kasirmu-media` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Wiring status: wired.** `kasirmu-bridge` depends on this crate for the `webp` ingest pipeline behind its product-image and avatar doors (extracted 2026-12-27). The thumbnail/compress/crop transforms and storage remain unwired.

## Purpose

Turn an uploaded image into the sizes and formats the POS needs: thumbnails,
compressed copies, auto-cropped squares. The transforms are implemented and
audited. Storage and persistence are not.

This is the only image pipeline in the tree. It was kept unwired under
decision D13's rule — *redundant-and-inert is deleted; unwired-but-implemented
is kept and labelled honestly* — until the bridge size ceiling made the
extraction of the pure WebP pipeline the honest move.

## Public surface

| Item | Status |
|---|---|
| `webp` | Implemented and wired. Sniff, 512 px resize, adaptive-quality lossy WebP, 16-hex content hash (spec 0046b). |
| `thumbnail` | Implemented. Aspect-ratio preserving, preset sizes. |
| `compress` | Implemented. JPEG quality, WebP pass-through, PNG. |
| `crop` | Implemented. Border trim, centre crop, smart bias. |
| `MediaPipeline`, `MediaVariant`, `MediaLimits` | Pipeline orchestrator with limits. `MediaPipeline::process` persistence returns `NotImplemented`. |
| `storage` (`LocalStorage`, `ObjectStorage`) | **PLANNED stubs.** Return `NotImplemented`. |
| `MEDIA_METRICS`, `MediaMetrics` | Counters and snapshots. |

## Invariants

- **Caller-supplied dimensions are validated before decoding.** A degenerate crop target (centre/smart modes) or a degenerate/over-cap thumbnail box (positive, at most 8192 px per side) refuses as `InvalidDimensions` without touching the untrusted bytes, so that refusal takes precedence over a decode failure.
- **Decompression bombs are capped before decode, at every byte-level door.**
  The pipeline enforces its configured `MediaLimits`; `compress`, `auto_crop`
  and `generate_thumbnail` enforce `MediaLimits::default()` (20 MiB input,
  8192 px max side, 40 MP) via a header-only probe before any decode
  allocation, refusing excess as `InvalidDimensions`. The one exception is
  `compress` to WebP, a byte pass-through that decodes nothing and applies no
  limit. Zero-size sources are rejected.
- **Truncated JPEGs refuse at the decode door.** `decode_within_limits` checks JPEG completeness after the input-byte limit and before the dimension probe: a JPEG whose last non-whitespace bytes are not the EOI marker (`FF D9`) — truncated, or carrying trailing non-whitespace payload — refuses as `InvalidImage` instead of being grey-filled by the decoder and re-encoded as silent corruption (truncated PNG/WebP already refuse in their decoders). Trailing ASCII whitespace after the marker is accepted. This covers `transform`/`process`, `auto_crop`, `generate_thumbnail`, and `compress` to JPEG/PNG; `compress` to WebP remains a byte pass-through that decodes nothing and returns the input verbatim. A forged EOI appended to a cut scan is not detected and still grey-fills.
- **EXIF orientation is applied at decode.** Every decoding door rotates/flips the frame per the EXIF orientation tag before any stage re-encodes (which strips the metadata), so reported dimensions are displayed, not stored, dimensions. A corrupt orientation value is ignored, never a refusal. The WebP pass-through decodes nothing and is exempt.
- **Crop math is saturating**, with a solid-colour trim guard.
- **Border trim is alpha-aware.** A pixel is border only when it equals the
  corner pixel exactly, alpha included, or when both are fully transparent
  (invisible pixels have no colour). An opaque edge sharing a transparent
  corner's RGB is content, and a solid/fully-transparent image returns with
  its alpha intact rather than as an opaque conversion.
- **One decode per pipeline run** (finding M-2).
- `#![deny(unsafe_code)]` at the crate root.
- `clippy::double_must_use` is allowed crate-wide because `async_trait` generates
  `#[must_use]` on methods that already return `Result`.

## How to test

```bash
cargo test -p kasirmu-media
```

A caller-visible change must state whether it needs the storage half. If it does,
that half has to be built first.

## Related

- [`crates/kasirmu-bridge/README.md`](../kasirmu-bridge/README.md) — `products_images` ingests photos through this crate's `webp` pipeline.
- [`docs/architecture/codebase-map.md`](../../docs/architecture/codebase-map.md) — where this crate sits in the tier list.

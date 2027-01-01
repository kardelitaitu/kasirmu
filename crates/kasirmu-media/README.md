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
| `compress` | Implemented. JPEG quality, lossless WebP, PNG. |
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
  allocation, refusing excess as `InvalidDimensions`. This covers every
  target format, WebP included: `compress` always decodes and re-encodes,
  so undecodable or oversized input never returns mislabelled as the
  requested format. Zero-size sources are rejected.
- **Trailing payload refuses at the decode door for every format.** `decode_within_limits` walks the structure — JPEG marker segments, PNG chunks to IEND, WebP RIFF size — after the dimension limits and before decode: bytes that do not end where the image ends (trailing non-whitespace payload, a polyglot tail) or a truncated/malformed structure refuse as `InvalidImage` instead of being grey-filled or silently stripped and re-encoded as silent corruption. Trailing ASCII whitespace stays accepted, and an EXIF thumbnail's EOI is not mistaken for the end. This covers `transform`/`process`, `auto_crop`, `generate_thumbnail`, and `compress` to every target format, WebP included. A forged terminator spliced into a cut scan is not detected and still grey-fills.
- **EXIF orientation is applied at decode.** Every decoding door rotates/flips the frame per the EXIF orientation tag before any stage re-encodes (which strips the metadata), so reported dimensions are displayed, not stored, dimensions. A corrupt orientation value is ignored, never a refusal. WebP output is a re-encode of the oriented frame, like every other target.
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

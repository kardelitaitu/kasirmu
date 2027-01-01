//! Media pipeline — transform composition + content hash tests.
//!
//! The transform stages are implemented; storage persistence is PLANNED.

use std::io::Cursor;

use image::RgbImage;

use super::{MediaLimits, MediaPipeline, content_hash};
use crate::compress::Quality;
use crate::crop::CropMode;
use crate::storage::LocalStorage;
use crate::thumbnail::ThumbnailPreset;
use crate::{ImageDimensions, ImageFormat, MediaError};

/// Build a 400×300 RGB source image.
fn source_image() -> Vec<u8> {
    let img = RgbImage::from_pixel(400, 300, image::Rgb([200u8, 30, 30]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn transform_produces_original_plus_thumbnails() {
    let storage = LocalStorage::new("/fixtures/media");
    let pipeline = MediaPipeline::new(storage);
    let src = source_image();

    let variants = pipeline
        .transform(
            "photo.png",
            &src,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[ThumbnailPreset::Small, ThumbnailPreset::Large],
        )
        .unwrap();

    // original + 2 presets.
    assert_eq!(variants.len(), 3);
    assert_eq!(variants[0].key, "photo.png");
    assert_eq!(variants[1].key, "photo.png_small");
    assert_eq!(variants[2].key, "photo.png_large");

    // Thumbnail dims respect their presets (400×300 → 128×96, 512×384).
    assert_eq!(variants[1].dimensions, ImageDimensions::new(128, 96));
    assert_eq!(variants[2].dimensions, ImageDimensions::new(512, 384));
}

#[test]
fn process_applies_transforms_without_persisting() {
    // process() is a stub for persistence but must apply the real
    // transforms and return the same variants as transform().
    let storage = LocalStorage::new("/fixtures/media");
    let pipeline = MediaPipeline::new(storage);
    let src = source_image();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let variants = rt
        .block_on(pipeline.process(
            "products/abc",
            "photo.png",
            &src,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Low,
            &[ThumbnailPreset::Icon],
        ))
        .unwrap();

    assert_eq!(variants.len(), 2);
    assert_eq!(variants[1].dimensions, ImageDimensions::new(64, 48));
}

#[test]
fn transform_rejects_oversized_input() {
    let storage = LocalStorage::new("/fixtures/media");
    let pipeline = MediaPipeline::new(storage);
    let big = vec![0u8; 21 * 1024 * 1024]; // > 20 MiB default limit.
    let result = pipeline.transform(
        "big.bin",
        &big,
        CropMode::TrimBorders,
        None,
        ImageFormat::Jpeg,
        Quality::Low,
        &[],
    );
    assert!(result.is_err(), "oversized input must be rejected");
}

#[test]
fn content_hash_is_stable_sha256() {
    let h1 = content_hash(b"hello world");
    let h2 = content_hash(b"hello world");
    assert_eq!(h1, h2);
    assert_eq!(h1.len(), 64);
    assert_eq!(
        h1,
        "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
    );
}

#[test]
fn content_hash_differs_for_diff_inputs() {
    assert_ne!(content_hash(b"a"), content_hash(b"b"));
}

// ── MED-A/MED-B: crop modes reachable, degenerate target refused ────

/// MED-A: CenterCrop and Smart must work through the pipeline.
///
/// `transform` hard-coded `None` as the crop target, so both target-based
/// modes returned InvalidDimensions and only TrimBorders could ever run.
#[test]
fn transform_supports_target_based_crop_modes() {
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let src = source_image();
    let target = ImageDimensions::new(100, 100);

    for mode in [CropMode::CenterCrop, CropMode::Smart] {
        let variants = pipeline
            .transform(
                "photo.png",
                &src,
                mode,
                Some(target),
                ImageFormat::Jpeg,
                Quality::Medium,
                &[],
            )
            .unwrap_or_else(|e| panic!("{mode:?} must work through the pipeline: {e}"));
        assert_eq!(variants.len(), 1);
    }
}

/// A target-based mode without a target is still a clean error.
#[test]
fn transform_requires_a_target_for_target_based_modes() {
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let err = pipeline
        .transform(
            "photo.png",
            &source_image(),
            CropMode::CenterCrop,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("require a target"),
        "unexpected error: {err}"
    );
}

/// MED-B: a degenerate target must be refused, not produce a 0xN image.
///
/// The doc promised InvalidDimensions for a degenerate target but only the
/// source was checked, so `Some(ImageDimensions::new(0, 100))` returned Ok
/// with a zero-width frame.
#[test]
fn degenerate_crop_target_is_refused() {
    let src = source_image();
    let img = image::load_from_memory(&src).unwrap();
    for target in [
        ImageDimensions::new(0, 100),
        ImageDimensions::new(100, 0),
        ImageDimensions::new(0, 0),
    ] {
        let result = crate::crop::auto_crop_img(img.clone(), CropMode::CenterCrop, Some(target));
        assert!(
            result.is_err(),
            "a degenerate target must be refused: {target:?}"
        );
    }
}

// ── M-1: decompression-bomb dimension guards ──────────────────────

#[test]
fn transform_rejects_dimensions_over_max_side() {
    let storage = LocalStorage::new("/fixtures/media");
    // 400x300 source vs a tiny max_side: the header probe must reject
    // before any decode allocates a pixel buffer.
    let limits = MediaLimits {
        max_side: 100,
        ..MediaLimits::default()
    };
    let pipeline = MediaPipeline::with_limits(storage, limits);
    let err = pipeline
        .transform(
            "bomb.png",
            &source_image(),
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("max_side"),
        "unexpected error: {err}"
    );
}

#[test]
fn transform_rejects_pixel_count_over_max_pixels() {
    let storage = LocalStorage::new("/fixtures/media");
    // 400x300 = 120_000 pixels vs a 50_000 cap: sides are fine, the total
    // pixel budget is not.
    let limits = MediaLimits {
        max_pixels: 50_000,
        ..MediaLimits::default()
    };
    let pipeline = MediaPipeline::with_limits(storage, limits);
    let err = pipeline
        .transform(
            "bomb.png",
            &source_image(),
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("max_pixels"),
        "unexpected error: {err}"
    );
}

// ── M2: preset coverage, format arms, limit boundaries ─────────────

#[test]
fn transform_all_presets_suffixes_and_dimensions() {
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let variants = pipeline
        .transform(
            "photo.png",
            &source_image(),
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[
                ThumbnailPreset::Icon,
                ThumbnailPreset::Small,
                ThumbnailPreset::Medium,
                ThumbnailPreset::Large,
            ],
        )
        .unwrap();

    // Solid 400x300 source trims to itself; each preset then fits
    // the 4:3 frame into its square box.
    let expected = [
        ("photo.png", ImageDimensions::new(400, 300)),
        ("photo.png_icon", ImageDimensions::new(64, 48)),
        ("photo.png_small", ImageDimensions::new(128, 96)),
        ("photo.png_medium", ImageDimensions::new(256, 192)),
        ("photo.png_large", ImageDimensions::new(512, 384)),
    ];
    assert_eq!(variants.len(), expected.len());
    for (variant, (key, dims)) in variants.iter().zip(expected) {
        assert_eq!(variant.key, key);
        assert_eq!(variant.dimensions, dims, "{key}");
        assert_eq!(variant.format, ImageFormat::Jpeg, "{key}");
    }
}

#[test]
fn transform_webp_and_png_target_formats() {
    // WebP through the pipeline exercises the real WebP encoder arm.
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    for format in [ImageFormat::WebP, ImageFormat::Png] {
        let variants = pipeline
            .transform(
                "photo",
                &source_image(),
                CropMode::TrimBorders,
                None,
                format,
                Quality::High,
                &[ThumbnailPreset::Icon],
            )
            .unwrap();
        assert_eq!(variants.len(), 2, "{format:?}");
        assert_eq!(variants[0].dimensions, ImageDimensions::new(400, 300));
        assert_eq!(variants[1].dimensions, ImageDimensions::new(64, 48));
        assert!(variants.iter().all(|v| v.format == format), "{format:?}");
    }
}

#[test]
fn transform_refuses_empty_and_corrupt_input() {
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    for input in [&b""[..], &b"not-an-image"[..]] {
        let result = pipeline.transform(
            "photo.png",
            input,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        );
        assert!(
            matches!(result, Err(MediaError::InvalidImage(_))),
            "{} input bytes must be refused as InvalidImage",
            input.len()
        );
    }
}

#[test]
fn transform_refuses_truncated_png() {
    // Signature + IHDR + a stub of the next chunk: the header probe
    // can read dimensions, but the full decode must still refuse.
    let src = source_image();
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let result = pipeline.transform(
        "photo.png",
        &src[..50],
        CropMode::TrimBorders,
        None,
        ImageFormat::Jpeg,
        Quality::Medium,
        &[],
    );
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn transform_limit_boundaries_are_inclusive() {
    // Exactly at each limit is accepted; one unit past it is refused
    // as InvalidDimensions. Source is 400x300 = 120_000 pixels.
    let src = source_image();
    let at_limits = MediaLimits {
        max_pixels: 120_000,
        max_input_bytes: src.len() as u64,
        max_side: 400,
    };
    let pipeline = MediaPipeline::with_limits(LocalStorage::new("/fixtures/media"), at_limits);
    let variants = pipeline
        .transform(
            "photo.png",
            &src,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        )
        .unwrap();
    assert_eq!(variants.len(), 1);
    assert_eq!(variants[0].dimensions, ImageDimensions::new(400, 300));

    for limits in [
        MediaLimits {
            max_pixels: 119_999,
            ..at_limits
        },
        MediaLimits {
            max_input_bytes: src.len() as u64 - 1,
            ..at_limits
        },
        MediaLimits {
            max_side: 399,
            ..at_limits
        },
        MediaLimits {
            max_side: 0,
            ..at_limits
        },
        MediaLimits {
            max_pixels: 0,
            ..at_limits
        },
        MediaLimits {
            max_input_bytes: 0,
            ..at_limits
        },
    ] {
        let pipeline = MediaPipeline::with_limits(LocalStorage::new("/fixtures/media"), limits);
        let result = pipeline.transform(
            "photo.png",
            &src,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        );
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "limits {limits:?} must refuse the 400x300 source"
        );
    }
}

#[test]
fn pipeline_reports_configured_and_default_limits() {
    let custom = MediaLimits {
        max_pixels: 1_000,
        max_input_bytes: 2_000,
        max_side: 300,
    };
    let pipeline = MediaPipeline::with_limits(LocalStorage::new("/fixtures/media"), custom);
    assert_eq!(pipeline.limits().max_pixels, 1_000);
    assert_eq!(pipeline.limits().max_input_bytes, 2_000);
    assert_eq!(pipeline.limits().max_side, 300);

    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    assert_eq!(pipeline.limits().max_pixels, 40_000_000);
    assert_eq!(pipeline.limits().max_input_bytes, 20 * 1024 * 1024);
    assert_eq!(pipeline.limits().max_side, 8192);
}

#[test]
fn transform_degenerate_crop_target_refused() {
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    for (mode, target) in [
        (CropMode::CenterCrop, ImageDimensions::new(0, 100)),
        (CropMode::Smart, ImageDimensions::new(100, 0)),
    ] {
        let result = pipeline.transform(
            "photo.png",
            &source_image(),
            mode,
            Some(target),
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        );
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "{mode:?} target {target:?} must be refused"
        );
    }
}

#[test]
fn content_hash_empty_input_is_the_sha256_empty_vector() {
    assert_eq!(
        content_hash(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn transform_max_side_binds_the_height_side_too() {
    // Mutation survivor: dropping the height half of the max_side
    // check passed because every boundary fixture was wider than tall
    // (the width check fired first). A tall source at the bound is
    // accepted; one pixel of bound less refuses it.
    let tall = RgbImage::from_pixel(300, 400, image::Rgb([200u8, 30, 30]));
    let mut src = Vec::new();
    tall.write_to(&mut Cursor::new(&mut src), image::ImageFormat::Png)
        .unwrap();

    for (max_side, accepted) in [(400, true), (399, false)] {
        let limits = MediaLimits {
            max_side,
            ..MediaLimits::default()
        };
        let pipeline = MediaPipeline::with_limits(LocalStorage::new("/fixtures/media"), limits);
        let result = pipeline.transform(
            "tall.png",
            &src,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        );
        if accepted {
            let variants = result.unwrap();
            assert_eq!(variants[0].dimensions, ImageDimensions::new(300, 400));
        } else {
            assert!(
                matches!(result, Err(MediaError::InvalidDimensions(_))),
                "max_side {max_side} must refuse a 300x400 source"
            );
        }
    }
}

#[test]
fn transform_thumbnails_come_from_the_cropped_frame() {
    // Mutation survivor: thumbnailing the ORIGINAL frame instead of
    // the cropped one passed — the TrimBorders fixtures are solid
    // (crop is a no-op) and the target-mode fixtures pin no preset
    // dims. Crop runs before thumbnail (module contract), so a
    // square centre-crop of the 400x300 source thumbnails to a
    // square 128x128, not the source-ratio 128x96.
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let variants = pipeline
        .transform(
            "photo.png",
            &source_image(),
            CropMode::CenterCrop,
            Some(ImageDimensions::new(1, 1)),
            ImageFormat::Jpeg,
            Quality::Medium,
            &[ThumbnailPreset::Small],
        )
        .unwrap();
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[0].dimensions, ImageDimensions::new(300, 300));
    assert_eq!(variants[1].key, "photo.png_small");
    assert_eq!(variants[1].dimensions, ImageDimensions::new(128, 128));
}

#[test]
fn process_forwards_file_name_crop_target_and_format() {
    // Mutation survivors: process() passing the owner key as the file
    // name, or dropping the crop target, both passed because the only
    // process fixture used TrimBorders with no target and asserted
    // just the variant count and thumbnail dims. The square centre
    // crop of the 400x300 source proves the target is forwarded, the
    // keys prove the file name (not the owner key) names the variants,
    // and the format must be the caller's, on every variant.
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let variants = rt
        .block_on(pipeline.process(
            "products/abc",
            "photo.png",
            &source_image(),
            CropMode::CenterCrop,
            Some(ImageDimensions::new(1, 1)),
            ImageFormat::Png,
            Quality::Medium,
            &[ThumbnailPreset::Small],
        ))
        .unwrap();
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[0].key, "photo.png");
    assert_eq!(variants[0].dimensions, ImageDimensions::new(300, 300));
    assert_eq!(variants[1].key, "photo.png_small");
    assert_eq!(variants[1].dimensions, ImageDimensions::new(128, 128));
    assert!(variants.iter().all(|v| v.format == ImageFormat::Png));

    // A target-based mode without a target refuses through process()
    // too, exactly as through transform().
    let result = rt.block_on(pipeline.process(
        "products/abc",
        "photo.png",
        &source_image(),
        CropMode::Smart,
        None,
        ImageFormat::Png,
        Quality::Medium,
        &[],
    ));
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

// ── Mutation round: limit refusal order, preset sequence ───────────

#[test]
fn transform_limit_refusals_precede_decode() {
    // The ingest guardrails refuse before any decode allocates:
    // oversized garbage is InvalidDimensions (not a decode error),
    // and a truncated frame whose header already exceeds max_side
    // or max_pixels is refused from the header probe alone.
    let pipeline = MediaPipeline::with_limits(
        LocalStorage::new("/fixtures/media"),
        MediaLimits {
            max_input_bytes: 8,
            ..MediaLimits::default()
        },
    );
    let result = pipeline.transform(
        "garbage.bin",
        b"not-an-image-at-all",
        CropMode::TrimBorders,
        None,
        ImageFormat::Jpeg,
        Quality::Low,
        &[],
    );
    assert!(
        matches!(result, Err(MediaError::InvalidDimensions(_))),
        "oversized garbage must refuse on size, before decode"
    );

    // Header intact, body truncated: dimensions readable, decode refuses.
    let src = source_image();
    let truncated = &src[..50];
    for limits in [
        MediaLimits {
            max_side: 100,
            ..MediaLimits::default()
        },
        MediaLimits {
            max_pixels: 1_000,
            ..MediaLimits::default()
        },
    ] {
        let pipeline = MediaPipeline::with_limits(LocalStorage::new("/fixtures/media"), limits);
        let result = pipeline.transform(
            "bomb.png",
            truncated,
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Low,
            &[],
        );
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "limits {limits:?} must refuse the 400x300 header before decode"
        );
    }
}

#[test]
fn transform_preserves_preset_order_and_duplicates() {
    // One variant per requested preset, in request order: a caller
    // asking for Large, Icon, Large gets exactly that sequence,
    // duplicates included, after the original.
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let variants = pipeline
        .transform(
            "photo.png",
            &source_image(),
            CropMode::TrimBorders,
            None,
            ImageFormat::Jpeg,
            Quality::Medium,
            &[
                ThumbnailPreset::Large,
                ThumbnailPreset::Icon,
                ThumbnailPreset::Large,
            ],
        )
        .unwrap();
    let keys: Vec<&str> = variants.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "photo.png",
            "photo.png_large",
            "photo.png_icon",
            "photo.png_large"
        ]
    );
    assert_eq!(variants[1].dimensions, ImageDimensions::new(512, 384));
    assert_eq!(variants[2].dimensions, ImageDimensions::new(64, 48));
    assert_eq!(variants[3].dimensions, variants[1].dimensions);
}

#[test]
fn transform_surfaces_original_variant_encode_failure() {
    // Mutation survivor: ignoring the original variant's encode
    // result passed, because no fixture could make encoding a valid
    // cropped frame fail. WebP cannot encode a side past 16383px, so
    // a caller who raises the ingest limits past that must still see
    // the stage error instead of a variant whose bytes never encoded.
    let img = RgbImage::from_pixel(20_000, 1, image::Rgb([1, 2, 3]));
    let mut src = Vec::new();
    img.write_to(&mut Cursor::new(&mut src), image::ImageFormat::Png)
        .unwrap();
    let pipeline = MediaPipeline::with_limits(
        LocalStorage::new("/fixtures/media"),
        MediaLimits {
            max_pixels: 1_000_000,
            max_side: 30_000,
            ..MediaLimits::default()
        },
    );
    let result = pipeline.transform(
        "wide.png",
        &src,
        CropMode::TrimBorders,
        None,
        ImageFormat::WebP,
        Quality::Medium,
        &[],
    );
    assert!(
        matches!(result, Err(MediaError::InvalidImage(_))),
        "encode failure must surface, got {result:?}"
    );
}

#[test]
fn byte_entry_points_enforce_default_ingestion_limits() {
    // Mutation survivors: one byte-level entry passing
    // max_input_bytes = u64::MAX, and another passing
    // max_pixels = u64::MAX, both passed — only max_side was pinned
    // at the byte entries. The decode door promises every public
    // entry applies MediaLimits::default() whole, so each entry must
    // refuse oversized garbage on size before decode, and a header
    // claiming 8192x8192 (side at the cap, 67.1M pixels over the 40M
    // cap) from the probe alone.
    let oversized = vec![0u8; 20 * 1024 * 1024 + 1];
    // PNG signature + IHDR (8192x8192, 8-bit RGB, correct CRCs) with
    // empty IDAT/IEND stubs: dimensions are probe-readable, but no
    // pixel data follows, so only the limits check can refuse it as
    // InvalidDimensions rather than a decode error.
    let header_only: [u8; 57] = [
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        0x20, 0, 0, 0, 0x20, 0, 8, 2, 0, 0, 0, 0xFD, 0xC8, 0x5D, 0x0E, 0, 0, 0, 0, b'I', b'D',
        b'A', b'T', 0x35, 0xAF, 0x06, 0x1E, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60,
        0x82,
    ];
    for input in [&oversized[..], &header_only[..]] {
        let result = crate::compress::compress(input, ImageFormat::Jpeg, Quality::Medium);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "compress must refuse {} input bytes on limits",
            input.len()
        );
        let result = crate::thumbnail::generate_thumbnail(input, ImageDimensions::new(64, 64));
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "thumbnail must refuse {} input bytes on limits",
            input.len()
        );
        let result = crate::crop::auto_crop(input, CropMode::TrimBorders, None);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "crop must refuse {} input bytes on limits",
            input.len()
        );
    }

    // WebP is not exempt: it decodes and re-encodes like every other
    // target, so the same limits refuse it before any allocation.
    for input in [&oversized[..], &header_only[..]] {
        let result = crate::compress::compress(input, ImageFormat::WebP, Quality::Low);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "webp compress must refuse {} input bytes on limits",
            input.len()
        );
    }
}

/// A 40x20 JPEG (top half red, bottom half blue) carrying an EXIF
/// orientation tag in an APP1 segment spliced after the SOI marker,
/// the shape a phone camera writes for a portrait shot stored
/// landscape.
fn jpeg_with_exif_orientation(orientation: u16) -> Vec<u8> {
    let mut img = RgbImage::new(40, 20);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let _ = x;
        *pixel = if y < 10 {
            image::Rgb([220, 30, 30])
        } else {
            image::Rgb([30, 30, 220])
        };
    }
    let mut jpeg = Vec::new();
    img.write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "JPEG must start with SOI");

    // APP1 payload: "Exif\0\0" + little-endian TIFF whose IFD0 holds
    // the single Orientation tag (0x0112, SHORT, count 1).
    let mut payload = Vec::new();
    payload.extend_from_slice(b"Exif\0\0");
    payload.extend_from_slice(b"II");
    payload.extend_from_slice(&42u16.to_le_bytes());
    payload.extend_from_slice(&8u32.to_le_bytes());
    payload.extend_from_slice(&1u16.to_le_bytes());
    payload.extend_from_slice(&0x0112u16.to_le_bytes());
    payload.extend_from_slice(&3u16.to_le_bytes());
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.extend_from_slice(&orientation.to_le_bytes());
    payload.extend_from_slice(&0u16.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());

    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    segment.extend_from_slice(&payload);

    let mut out = Vec::with_capacity(jpeg.len() + segment.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&segment);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn decode_applies_exif_orientation_before_metadata_is_stripped() {
    // Orientation 6 (rotate 90 degrees clockwise to display) is what
    // phone cameras write for portrait photos: the frame is stored
    // 40x20 landscape and only the EXIF tag says it displays 20x40.
    // Every stage re-encodes, which strips EXIF, so a decode door
    // that ignores the tag bakes the photo in sideways permanently
    // and reports landscape dimensions for a portrait image.
    let src = jpeg_with_exif_orientation(6);
    let img = super::decode_within_limits(&src, &MediaLimits::default()).unwrap();
    assert_eq!(
        (img.width(), img.height()),
        (20, 40),
        "orientation 6 must swap the stored dimensions"
    );
    // Rotating clockwise moves the stored top (red) to the right
    // side and the stored bottom (blue) to the left.
    let rgb = img.to_rgb8();
    let left = rgb.get_pixel(2, 20).0;
    let right = rgb.get_pixel(17, 20).0;
    assert!(
        left[2] > left[0] + 80,
        "left side must be the stored bottom (blue), got {left:?}"
    );
    assert!(
        right[0] > right[2] + 80,
        "right side must be the stored top (red), got {right:?}"
    );

    // The pipeline reports the displayed (portrait) dimensions, not
    // the stored ones.
    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let variants = pipeline
        .transform(
            "photo.jpg",
            &src,
            CropMode::CenterCrop,
            Some(ImageDimensions::new(20, 40)),
            ImageFormat::Jpeg,
            Quality::Medium,
            &[],
        )
        .unwrap();
    assert_eq!(variants[0].dimensions, ImageDimensions::new(20, 40));
}

#[test]
fn out_of_range_exif_orientation_does_not_refuse_a_valid_jpeg() {
    // A corrupt orientation value (outside 1..=8) is metadata damage,
    // not image damage: the photo must still decode, unrotated,
    // rather than being refused at ingest.
    for orientation in [0u16, 9, u16::MAX] {
        let src = jpeg_with_exif_orientation(orientation);
        let img = super::decode_within_limits(&src, &MediaLimits::default())
            .unwrap_or_else(|e| panic!("orientation {orientation} must not refuse: {e}"));
        assert_eq!(
            (img.width(), img.height()),
            (40, 20),
            "orientation {orientation} must leave the frame unrotated"
        );
    }
}

#[test]
fn truncated_jpeg_is_refused_at_the_decode_door() {
    // Failure injection: the JPEG decoder fills missing scan data with
    // grey instead of erroring, so a half-uploaded photo used to be
    // accepted and re-encoded as a valid image with a grey bottom
    // half — silent corruption, where truncated PNG/WebP refuse. A
    // complete JPEG ends with the EOI marker (FF D9); anything whose
    // last non-whitespace bytes are not EOI is truncated or carries
    // trailing payload, and must refuse as InvalidImage at the single
    // decode door, so every byte-level entry inherits the refusal.
    let img = RgbImage::from_fn(200, 200, |x, y| {
        image::Rgb([(x ^ y) as u8, x as u8, y as u8])
    });
    let mut jpeg = Vec::new();
    img.write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(
        &jpeg[jpeg.len() - 2..],
        &[0xFF, 0xD9],
        "fixture ends in EOI"
    );

    let pipeline = MediaPipeline::new(LocalStorage::new("/fixtures/media"));
    let transform = |input: &[u8]| {
        pipeline.transform(
            "photo.jpg",
            input,
            CropMode::TrimBorders,
            None,
            ImageFormat::Png,
            Quality::Medium,
            &[],
        )
    };
    assert!(transform(&jpeg).is_ok(), "complete JPEG must be accepted");

    // Trailing ASCII whitespace (padding some writers append) is not
    // truncation and stays accepted.
    let mut padded = jpeg.clone();
    padded.extend_from_slice(b"\r\n");
    assert!(
        transform(&padded).is_ok(),
        "whitespace-padded JPEG accepted"
    );

    let half = &jpeg[..jpeg.len() / 2];
    let missing_eoi = &jpeg[..jpeg.len() - 2];
    let mut trailing_payload = jpeg.clone();
    trailing_payload.extend_from_slice(b"PK\x03\x04appended-payload");
    for (label, input) in [
        ("half-truncated", half),
        ("missing EOI", missing_eoi),
        ("trailing payload", &trailing_payload[..]),
    ] {
        assert!(
            matches!(transform(input), Err(MediaError::InvalidImage(_))),
            "transform must refuse {label} JPEG"
        );
        assert!(
            matches!(
                crate::compress::compress(input, ImageFormat::Png, Quality::Medium),
                Err(MediaError::InvalidImage(_))
            ),
            "compress must refuse {label} JPEG"
        );
        assert!(
            matches!(
                crate::thumbnail::generate_thumbnail(input, ImageDimensions::new(64, 64)),
                Err(MediaError::InvalidImage(_))
            ),
            "thumbnail must refuse {label} JPEG"
        );
        assert!(
            matches!(
                crate::crop::auto_crop(input, CropMode::TrimBorders, None),
                Err(MediaError::InvalidImage(_))
            ),
            "crop must refuse {label} JPEG"
        );
    }
}

#[test]
fn trailing_payload_is_refused_for_every_format_at_the_decode_door() {
    // The decode door refuses trailing payload after a JPEG EOI (a
    // polyglot the re-encode would silently strip), but the check
    // only looked at the last two bytes: PNG and WebP payloads were
    // accepted outright, and a JPEG payload ending in a forged EOI
    // marker passed too. The refusal must hold for every format the
    // door decodes, wherever the real image ends.
    let img = RgbImage::from_pixel(20, 10, image::Rgb([9, 9, 9]));
    let encode = |format: image::ImageFormat| {
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), format).unwrap();
        buf
    };
    let limits = MediaLimits::default();
    for (label, clean) in [
        ("png", encode(image::ImageFormat::Png)),
        ("webp", encode(image::ImageFormat::WebP)),
        ("jpeg", encode(image::ImageFormat::Jpeg)),
    ] {
        assert!(
            super::decode_within_limits(&clean, &limits).is_ok(),
            "clean {label} must be accepted"
        );
        let mut padded = clean.clone();
        padded.extend_from_slice(b"\r\n");
        assert!(
            super::decode_within_limits(&padded, &limits).is_ok(),
            "whitespace-padded {label} must be accepted"
        );
        let mut payload = clean.clone();
        payload.extend_from_slice(b"PK\x03\x04appended-payload");
        assert!(
            matches!(
                super::decode_within_limits(&payload, &limits),
                Err(MediaError::InvalidImage(_))
            ),
            "{label} with trailing payload must be refused"
        );
    }

    // A forged terminator at the end of the payload does not make
    // the payload part of the image.
    let jpeg = encode(image::ImageFormat::Jpeg);
    let mut forged = jpeg.clone();
    forged.extend_from_slice(b"PK\x03\x04appended-payload\xff\xd9");
    assert!(
        matches!(
            super::decode_within_limits(&forged, &limits),
            Err(MediaError::InvalidImage(_))
        ),
        "jpeg payload ending in a forged EOI must be refused"
    );
    let png = encode(image::ImageFormat::Png);
    let mut forged = png.clone();
    forged.extend_from_slice(b"PK\x03\x04appended-payload");
    forged.extend_from_slice(&png[png.len() - 12..]);
    assert!(
        matches!(
            super::decode_within_limits(&forged, &limits),
            Err(MediaError::InvalidImage(_))
        ),
        "png payload ending in a forged IEND must be refused"
    );

    // An EOI byte pair inside a length-delimited APP1 segment (the
    // shape of an EXIF thumbnail) is segment data, not the end of
    // the image: the walk must skip the segment, not stop at it.
    let mut with_app1 = Vec::new();
    with_app1.extend_from_slice(&jpeg[..2]);
    with_app1.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x08, 0x45, 0x78, 0xFF, 0xD9, 0x69, 0x66]);
    with_app1.extend_from_slice(&jpeg[2..]);
    assert!(
        super::decode_within_limits(&with_app1, &limits).is_ok(),
        "jpeg with EOI bytes inside APP1 must be accepted"
    );
}

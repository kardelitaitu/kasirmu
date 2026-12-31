//! Thumbnail generation — tests.
//!
//! Generates small in-memory source images and verifies the thumbnail
//! preserves aspect ratio and fits the requested bounding box.

use std::io::Cursor;

use image::RgbImage;

use super::{ThumbnailPreset, generate_thumbnail, thumbnail_img};
use crate::{ImageDimensions, MediaError};

/// Build an 800×600 RGB source image with a known colour.
fn source_image() -> Vec<u8> {
    let img = RgbImage::from_pixel(800, 600, image::Rgb([200u8, 30, 30]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn thumbnail_fits_within_box_and_preserves_ratio() {
    let src = source_image();
    let (out, dims) = generate_thumbnail(&src, ImageDimensions::new(64, 64)).unwrap();

    // 800×600 → 64×48: width saturates the box, height follows ratio.
    assert_eq!(dims.width, 64);
    assert_eq!(dims.height, 48);
    // 64:48 == 4:3 == 800:600.
    assert_eq!(dims.width * 3, dims.height * 4);
    assert_ne!(out, [] as [u8; 0]);
}

#[test]
fn thumbnail_smaller_than_box_is_upscaled_to_fit() {
    // A 32×24 source against a 64×64 box upscales to 64×48.
    let img = RgbImage::from_pixel(32, 24, image::Rgb([10, 200, 60]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();

    let (_out, dims) = generate_thumbnail(&buf, ImageDimensions::new(64, 64)).unwrap();
    assert_eq!(dims.width, 64);
    assert_eq!(dims.height, 48);
}

#[test]
fn portrait_image_fits_by_height() {
    let img = RgbImage::from_pixel(600, 800, image::Rgb([60, 60, 200]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();

    let (_out, dims) = generate_thumbnail(&buf, ImageDimensions::new(64, 64)).unwrap();
    // 600×800 → 48×64: height saturates the box.
    assert_eq!(dims.width, 48);
    assert_eq!(dims.height, 64);
}

#[test]
fn rejects_degenerate_input() {
    let result = generate_thumbnail(b"not-an-image", ImageDimensions::new(64, 64));
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn rejects_zero_max_dimensions() {
    let src = source_image();
    let result = generate_thumbnail(&src, ImageDimensions::new(0, 0));
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn thumbnail_extreme_aspect_ratio_does_not_overflow_or_truncate() {
    // 1x5000 source image
    let img = RgbImage::from_pixel(1, 5000, image::Rgb([10, 20, 30]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();

    let (_out, dims) = generate_thumbnail(&buf, ImageDimensions::new(64, 64)).unwrap();
    assert!(dims.width >= 1);
    assert!(dims.height >= 1);
    assert!(dims.width <= 64);
    assert!(dims.height <= 64);
}

// ── M2: presets, degenerate frames, boundary boxes ─────────────────

/// Encode a solid `w`×`h` frame as PNG bytes.
fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_pixel(w, h, image::Rgb([40, 80, 120]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn presets_map_to_exact_bounding_boxes() {
    assert_eq!(
        ThumbnailPreset::Icon.max_dimensions(),
        ImageDimensions::new(64, 64)
    );
    assert_eq!(
        ThumbnailPreset::Small.max_dimensions(),
        ImageDimensions::new(128, 128)
    );
    assert_eq!(
        ThumbnailPreset::Medium.max_dimensions(),
        ImageDimensions::new(256, 256)
    );
    assert_eq!(
        ThumbnailPreset::Large.max_dimensions(),
        ImageDimensions::new(512, 512)
    );
}

#[test]
fn thumbnail_img_refuses_zero_size_source() {
    for (w, h) in [(0, 0), (0, 10), (10, 0)] {
        let img = image::DynamicImage::ImageRgb8(RgbImage::new(w, h));
        let result = thumbnail_img(&img, ImageDimensions::new(64, 64));
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "a {w}x{h} source must be refused"
        );
    }
}

#[test]
fn rejects_one_sided_zero_max_dimensions() {
    let src = source_image();
    for max in [ImageDimensions::new(0, 64), ImageDimensions::new(64, 0)] {
        let result = generate_thumbnail(&src, max);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "max {max:?} must be refused"
        );
    }
}

#[test]
fn extreme_aspect_ratios_saturate_at_one_pixel() {
    // The short side rounds to 0 in the scale math; it must saturate
    // to 1px, and the reported dims must match the actual frame.
    for (w, h, expected) in [(5000, 1, (64, 1)), (1, 5000, (1, 64))] {
        let (out, dims) =
            generate_thumbnail(&png_bytes(w, h), ImageDimensions::new(64, 64)).unwrap();
        assert_eq!((dims.width, dims.height), expected, "{w}x{h} source");
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), expected);
    }
}

#[test]
fn non_square_box_preserves_aspect_in_both_orientations() {
    // 800x600 into a wide 100x10 box: height binds first, so the
    // frame is 13x10 — one side saturates the box, neither exceeds it.
    let (out, dims) = generate_thumbnail(&source_image(), ImageDimensions::new(100, 10)).unwrap();
    assert_eq!(dims, ImageDimensions::new(13, 10));
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (13, 10));

    // The same source into a tall 10x100 box: width binds at 10x7.
    let (out, dims) = generate_thumbnail(&source_image(), ImageDimensions::new(10, 100)).unwrap();
    assert_eq!(dims, ImageDimensions::new(10, 7));
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (10, 7));
}

#[test]
fn one_pixel_source_upscales_to_the_box() {
    let (out, dims) = generate_thumbnail(&png_bytes(1, 1), ImageDimensions::new(64, 64)).unwrap();
    assert_eq!(dims, ImageDimensions::new(64, 64));
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (64, 64));
}

#[test]
fn thumbnail_refuses_empty_input() {
    let result = generate_thumbnail(b"", ImageDimensions::new(64, 64));
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn max_side_boundary_box_is_accepted() {
    // 8192 is the pipeline's default max_side: a box exactly at the
    // bound is accepted. An 8192x1 source keeps the frame tiny while
    // still exercising the boundary width end to end.
    let img = image::DynamicImage::ImageRgb8(RgbImage::from_pixel(8192, 1, image::Rgb([1, 2, 3])));
    let (thumb, dims) = thumbnail_img(&img, ImageDimensions::new(8192, 8192)).unwrap();
    assert_eq!(dims, ImageDimensions::new(8192, 1));
    assert_eq!((thumb.width(), thumb.height()), (8192, 1));
}

#[test]
fn huge_max_dimensions_are_refused_before_resizing() {
    // One past the 8192 cap, and the u32 extremes: refused as
    // InvalidDimensions instead of attempting a giant upscale.
    let src = png_bytes(10, 10);
    for max in [
        ImageDimensions::new(8193, 64),
        ImageDimensions::new(64, 8193),
        ImageDimensions::new(u32::MAX, 64),
        ImageDimensions::new(64, u32::MAX),
        ImageDimensions::new(u32::MAX, u32::MAX),
    ] {
        let result = generate_thumbnail(&src, max);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "max {max:?} must be refused"
        );
    }
}

#[test]
fn thumbnail_reported_dimensions_match_the_actual_frame() {
    // Mutation survivor (resize vs resize_exact): `resize` re-fits the
    // frame inside the requested box preserving aspect, so a computed
    // size whose ratio is not exact came back smaller than the
    // dimensions reported to the caller — wrong variant metadata in
    // the pipeline. The reported dims must be the frame's dims, fit
    // the box, and saturate one box side (the documented contract).
    for (w, h, box_w, box_h, expected) in [
        (800, 600, 100, 10, (13, 10)),
        (800, 600, 10, 100, (10, 7)),
        (2, 3, 10, 10, (6, 10)),
        (3, 2, 10, 10, (10, 6)),
        (7, 5, 64, 64, (64, 45)),
        (5, 7, 64, 64, (45, 64)),
    ] {
        let img =
            image::DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, image::Rgb([9, 99, 199])));
        let (thumb, dims) = thumbnail_img(&img, ImageDimensions::new(box_w, box_h)).unwrap();
        assert_eq!(
            (dims.width, dims.height),
            expected,
            "{w}x{h} into {box_w}x{box_h}"
        );
        assert_eq!(
            (thumb.width(), thumb.height()),
            expected,
            "actual frame for {w}x{h} into {box_w}x{box_h}"
        );
        assert!(dims.width == box_w || dims.height == box_h);
    }
}

#[test]
fn thumbnail_output_is_jpeg_not_the_source_format() {
    // Mutation survivor: encoding PNG instead of JPEG passed every
    // test (dims and non-empty only). Callers store the bytes as a
    // JPEG thumbnail, so the format itself is the contract.
    let (out, _dims) = generate_thumbnail(&source_image(), ImageDimensions::new(64, 64)).unwrap();
    assert_eq!(&out[0..2], &[0xFF, 0xD8]);
    assert_eq!(image::guess_format(&out).unwrap(), image::ImageFormat::Jpeg);
}

#[test]
fn thumbnail_downscale_averages_instead_of_sampling_nearest() {
    // Mutation survivor: FilterType::Nearest passed on solid sources.
    // A 1px checkerboard downscaled 2x with the documented Triangle
    // filter averages to mid-grey; nearest sampling keeps pure
    // black/white pixels.
    let img = RgbImage::from_fn(64, 64, |x, y| {
        if (x + y) % 2 == 0 {
            image::Rgb([0, 0, 0])
        } else {
            image::Rgb([255, 255, 255])
        }
    });
    let frame = image::DynamicImage::ImageRgb8(img);
    let (thumb, dims) = thumbnail_img(&frame, ImageDimensions::new(32, 32)).unwrap();
    assert_eq!(dims, ImageDimensions::new(32, 32));
    for pixel in thumb.to_rgb8().pixels() {
        for channel in pixel.0 {
            assert!(
                (100..=155).contains(&channel),
                "checkerboard must average to mid-grey, got {pixel:?}"
            );
        }
    }
}

// ── Mutation round: exact filter pin, refusal before decode ────────

#[test]
fn thumbnail_downscale_triangle_filter_exact_grey() {
    // Mutation survivor: FilterType::CatmullRom passed the mid-grey
    // range pin. The documented filter is Triangle; a 1px
    // checkerboard downscaled 2x with it averages to this exact set
    // of greys, which a sharper filter with overshoot does not
    // reproduce.
    let img = RgbImage::from_fn(64, 64, |x, y| {
        if (x + y) % 2 == 0 {
            image::Rgb([0, 0, 0])
        } else {
            image::Rgb([255, 255, 255])
        }
    });
    let frame = image::DynamicImage::ImageRgb8(img);
    let (thumb, dims) = thumbnail_img(&frame, ImageDimensions::new(32, 32)).unwrap();
    assert_eq!(dims, ImageDimensions::new(32, 32));
    let mut values: Vec<u8> = thumb.to_rgb8().pixels().flat_map(|pixel| pixel.0).collect();
    values.sort_unstable();
    values.dedup();
    assert_eq!(values, vec![125, 128, 130]);
}

#[test]
fn generate_thumbnail_refuses_bad_box_before_decoding() {
    // Bounds refusal precedes decode: a zero or over-cap box is
    // InvalidDimensions even when the bytes are not an image, so
    // an absurd box never reaches the decoder. A valid box with
    // garbage bytes stays InvalidImage.
    for max in [
        ImageDimensions::new(0, 64),
        ImageDimensions::new(64, 0),
        ImageDimensions::new(8193, 64),
        ImageDimensions::new(64, u32::MAX),
    ] {
        let result = generate_thumbnail(b"not-an-image", max);
        assert!(
            matches!(result, Err(MediaError::InvalidDimensions(_))),
            "box {max:?} must refuse before decode"
        );
    }
    let result = generate_thumbnail(b"not-an-image", ImageDimensions::new(64, 64));
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn thumbnail_scaled_side_may_exceed_the_other_box_side() {
    // Mutation survivor: clamping the scaled height to the box WIDTH
    // (instead of the box height) passed every pin, because no case
    // had a scaled side larger than the other box side. A tall source
    // in a tall narrow box binds on width and scales to 50x100 — the
    // height legitimately exceeds the 50px box width.
    let img =
        image::DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 200, image::Rgb([10, 20, 30])));
    let (thumb, dims) = thumbnail_img(&img, ImageDimensions::new(50, 200)).unwrap();
    assert_eq!(dims, ImageDimensions::new(50, 100));
    assert_eq!((thumb.width(), thumb.height()), (50, 100));

    // Mirror: a wide source in a wide short box binds on height and
    // scales to 100x50, the width exceeding the 50px box height.
    let img =
        image::DynamicImage::ImageRgb8(RgbImage::from_pixel(200, 100, image::Rgb([10, 20, 30])));
    let (thumb, dims) = thumbnail_img(&img, ImageDimensions::new(200, 50)).unwrap();
    assert_eq!(dims, ImageDimensions::new(100, 50));
    assert_eq!((thumb.width(), thumb.height()), (100, 50));
}

#[test]
fn over_wide_source_refused_before_decode() {
    // 8193x1 is one pixel past the pipeline default max_side (8192).
    // The byte-level entry point must apply the same header-probe
    // decompression-bomb guard as MediaPipeline::transform instead
    // of decoding the frame first.
    let img = RgbImage::from_pixel(8193, 1, image::Rgb([1, 2, 3]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let result = generate_thumbnail(&buf, ImageDimensions::new(64, 64));
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn source_at_max_side_is_accepted() {
    // Boundary twin of the refusal above: exactly 8192 wide is inside
    // the cap, so a >= mutant on the guard fails here.
    let img = RgbImage::from_pixel(8192, 1, image::Rgb([1, 2, 3]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let (_out, dims) = generate_thumbnail(&buf, ImageDimensions::new(64, 64)).unwrap();
    assert_eq!(dims.width, 64);
    assert_eq!(dims.height, 1);
}

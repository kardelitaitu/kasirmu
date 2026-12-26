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
    // 800x600 into a wide 100x10 box: height binds first at 13x9
    // (integer scale math), never exceeding either box side.
    let (_out, dims) = generate_thumbnail(&source_image(), ImageDimensions::new(100, 10)).unwrap();
    assert_eq!(dims, ImageDimensions::new(13, 9));

    // The same source into a tall 10x100 box: width binds at 10x7.
    let (_out, dims) = generate_thumbnail(&source_image(), ImageDimensions::new(10, 100)).unwrap();
    assert_eq!(dims, ImageDimensions::new(10, 7));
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

//! Auto crop — tests.
//!
//! Verifies border trimming and centre/smart cropping.

use std::io::Cursor;

use image::{Rgb, RgbImage};

use super::{CropMode, auto_crop, auto_crop_img};
use crate::{ImageDimensions, MediaError};

/// Build a 100×100 image with a 10px border of colour `border` around a
/// coloured centre.
fn bordered_image(border: Rgb<u8>, centre: Rgb<u8>) -> Vec<u8> {
    let mut img = RgbImage::from_pixel(100, 100, border);
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, centre);
        }
    }
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn trims_uniform_borders() {
    let src = bordered_image(Rgb([255, 255, 255]), Rgb([50, 50, 50]));
    let (out, dims) = auto_crop(&src, CropMode::TrimBorders, None).unwrap();

    // The 10px white border is trimmed: 100→80.
    assert_eq!(dims.width, 80);
    assert_eq!(dims.height, 80);
    assert_ne!(out, [] as [u8; 0]);
}

#[test]
fn centre_crop_to_square_keeps_dimensions() {
    let src = bordered_image(Rgb([0, 0, 0]), Rgb([120, 120, 120]));
    let (out, dims) =
        auto_crop(&src, CropMode::CenterCrop, Some(ImageDimensions::new(1, 1))).unwrap();

    // 100×100 → square crop of 1:1 → still 100×100.
    assert_eq!(dims.width, 100);
    assert_eq!(dims.height, 100);
    assert_ne!(out, [] as [u8; 0]);
}

#[test]
fn centre_crop_wide_to_portrait_ratio() {
    // 100×100 source, target ratio 2:3 (w/h) → source is wider, crop width.
    let src = bordered_image(Rgb([0, 0, 0]), Rgb([90, 90, 90]));
    let (_, dims) =
        auto_crop(&src, CropMode::CenterCrop, Some(ImageDimensions::new(2, 3))).unwrap();

    // Source 100×100, ratio 0.667 → crop height 100, width = 100*0.667 = 67.
    assert_eq!(dims.width, 67);
    assert_eq!(dims.height, 100);
}

#[test]
fn smart_crop_requires_target() {
    let src = bordered_image(Rgb([0, 0, 0]), Rgb([90, 90, 90]));
    let result = auto_crop(&src, CropMode::Smart, None);
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn rejects_invalid_input() {
    let result = auto_crop(b"not-an-image", CropMode::TrimBorders, None);
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn trim_borders_solid_image_returns_original() {
    let img = RgbImage::from_pixel(50, 50, Rgb([100, 100, 100]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let (out, dims) = auto_crop(&buf, CropMode::TrimBorders, None).unwrap();
    assert_eq!(dims.width, 50);
    assert_eq!(dims.height, 50);
    assert_ne!(out, [] as [u8; 0]);
}

#[test]
fn trim_borders_asymmetric_border() {
    let mut img = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
    // Top 5, bottom 15, left 10, right 20 -> centre 70x80
    for x in 10..80 {
        for y in 5..85 {
            img.put_pixel(x, y, Rgb([200, 200, 200]));
        }
    }
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let (_, dims) = auto_crop(&buf, CropMode::TrimBorders, None).unwrap();
    assert_eq!(dims.width, 70);
    assert_eq!(dims.height, 80);
}

// ── M2: mode arms, degenerate frames, extreme aspect ───────────────

/// Encode an RGB frame as PNG bytes.
fn encode_png(img: &RgbImage) -> Vec<u8> {
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

/// A `w`×`h` frame whose red channel is the row index, so a crop
/// window's vertical offset is readable from its top pixel.
fn row_colour_image(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |_x, y| Rgb([y as u8, 0, 0]))
}

#[test]
fn centre_crop_requires_target() {
    let src = bordered_image(Rgb([0, 0, 0]), Rgb([90, 90, 90]));
    let result = auto_crop(&src, CropMode::CenterCrop, None);
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn smart_and_centre_crop_refuse_degenerate_targets() {
    let src = bordered_image(Rgb([0, 0, 0]), Rgb([90, 90, 90]));
    for mode in [CropMode::CenterCrop, CropMode::Smart] {
        for target in [
            ImageDimensions::new(0, 100),
            ImageDimensions::new(100, 0),
            ImageDimensions::new(0, 0),
        ] {
            let result = auto_crop(&src, mode, Some(target));
            assert!(
                matches!(result, Err(MediaError::InvalidDimensions(_))),
                "{mode:?} must refuse target {target:?}"
            );
        }
    }
}

#[test]
fn trim_borders_ignores_a_degenerate_target() {
    // TrimBorders documents `target` as ignored; a degenerate value
    // must not turn an otherwise valid trim into a refusal.
    let src = bordered_image(Rgb([255, 255, 255]), Rgb([50, 50, 50]));
    let (_out, dims) = auto_crop(
        &src,
        CropMode::TrimBorders,
        Some(ImageDimensions::new(0, 0)),
    )
    .unwrap();
    assert_eq!(dims, ImageDimensions::new(80, 80));
}

#[test]
fn auto_crop_img_refuses_zero_size_source() {
    for (w, h) in [(0, 0), (0, 10), (10, 0)] {
        let img = image::DynamicImage::ImageRgb8(RgbImage::new(w, h));
        for mode in [CropMode::TrimBorders, CropMode::CenterCrop, CropMode::Smart] {
            let result = auto_crop_img(img.clone(), mode, Some(ImageDimensions::new(1, 1)));
            assert!(
                matches!(result, Err(MediaError::InvalidDimensions(_))),
                "{mode:?} must refuse a {w}x{h} source"
            );
        }
    }
}

#[test]
fn smart_bias_shifts_the_window_up_from_centre() {
    // 100x200 -> 1:1 window is 100x100 with 100px of vertical slack:
    // centre starts at row 50, smart (0.35 bias) at row 35.
    let img = image::DynamicImage::ImageRgb8(row_colour_image(100, 200));
    let target = Some(ImageDimensions::new(1, 1));

    let centre = auto_crop_img(img.clone(), CropMode::CenterCrop, target).unwrap();
    assert_eq!((centre.width(), centre.height()), (100, 100));
    assert_eq!(centre.to_rgb8().get_pixel(0, 0).0[0], 50);
    assert_eq!(centre.to_rgb8().get_pixel(0, 99).0[0], 149);

    let smart = auto_crop_img(img, CropMode::Smart, target).unwrap();
    assert_eq!((smart.width(), smart.height()), (100, 100));
    assert_eq!(smart.to_rgb8().get_pixel(0, 0).0[0], 35);
    assert_eq!(smart.to_rgb8().get_pixel(0, 99).0[0], 134);
}

#[test]
fn centre_crop_portrait_source_to_wide_ratio() {
    // 100x200 -> 2:1 window is 100x50, centred at row 75.
    let img = image::DynamicImage::ImageRgb8(row_colour_image(100, 200));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(2, 1))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (100, 50));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 75);
    assert_eq!(cropped.to_rgb8().get_pixel(0, 49).0[0], 124);
}

#[test]
fn extreme_aspect_target_clamps_to_one_pixel_not_zero() {
    // A ratio so extreme the rounded window side is 0 must saturate
    // to a 1px sliver, never a zero-size frame (or a panic in crop).
    let img = image::DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 100, Rgb([10, 20, 30])));
    for (target, expected) in [
        (ImageDimensions::new(u32::MAX, 1), (100, 1)),
        (ImageDimensions::new(1, u32::MAX), (1, 100)),
        (ImageDimensions::new(10_000, 1), (100, 1)),
        (ImageDimensions::new(1, 10_000), (1, 100)),
    ] {
        for mode in [CropMode::CenterCrop, CropMode::Smart] {
            let cropped = auto_crop_img(img.clone(), mode, Some(target))
                .unwrap_or_else(|e| panic!("{mode:?} target {target:?}: {e}"));
            assert_eq!(
                (cropped.width(), cropped.height()),
                expected,
                "{mode:?} target {target:?}"
            );
        }
    }
}

#[test]
fn one_pixel_image_survives_every_mode() {
    let src = encode_png(&RgbImage::from_pixel(1, 1, Rgb([200, 100, 50])));
    for (mode, target) in [
        (CropMode::TrimBorders, None),
        (CropMode::CenterCrop, Some(ImageDimensions::new(1, 1))),
        (CropMode::Smart, Some(ImageDimensions::new(16, 9))),
    ] {
        let (out, dims) = auto_crop(&src, mode, target).unwrap();
        assert_eq!(dims, ImageDimensions::new(1, 1), "{mode:?}");
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1, 1));
    }
}

#[test]
fn trim_borders_single_column_and_single_row() {
    // 1x10, corner colour everywhere except the middle pixel: the
    // trim must keep exactly that pixel, in both orientations.
    let column = RgbImage::from_fn(1, 10, |_x, y| {
        if y == 5 {
            Rgb([0, 0, 0])
        } else {
            Rgb([255, 255, 255])
        }
    });
    let (_out, dims) = auto_crop(&encode_png(&column), CropMode::TrimBorders, None).unwrap();
    assert_eq!(dims, ImageDimensions::new(1, 1));

    let row = RgbImage::from_fn(10, 1, |x, _y| {
        if x == 5 {
            Rgb([0, 0, 0])
        } else {
            Rgb([255, 255, 255])
        }
    });
    let (_out, dims) = auto_crop(&encode_png(&row), CropMode::TrimBorders, None).unwrap();
    assert_eq!(dims, ImageDimensions::new(1, 1));
}

#[test]
fn trim_borders_solid_non_square_returns_original() {
    let src = encode_png(&RgbImage::from_pixel(70, 30, Rgb([100, 100, 100])));
    let (out, dims) = auto_crop(&src, CropMode::TrimBorders, None).unwrap();
    assert_eq!(dims, ImageDimensions::new(70, 30));
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (70, 30));
}

#[test]
fn auto_crop_refuses_empty_input() {
    let result = auto_crop(b"", CropMode::TrimBorders, None);
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

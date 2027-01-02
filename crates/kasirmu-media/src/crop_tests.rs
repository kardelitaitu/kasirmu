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

/// A `w`x`h` frame whose red channel is the column index, so a crop
/// window's horizontal offset is readable from its left pixel.
fn col_colour_image(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, _y| Rgb([x as u8, 0, 0]))
}

#[test]
fn centre_crop_centres_horizontally_with_floor_on_odd_slack() {
    // Mutation survivor: x = 0 passed — only vertical offsets were
    // pinned. 200x100 -> 1:1 window starts at column 50; 201 wide has
    // 101px of slack and floors to the same start.
    for w in [200, 201] {
        let img = image::DynamicImage::ImageRgb8(col_colour_image(w, 100));
        let cropped =
            auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(1, 1))).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (100, 100), "{w} wide");
        assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 50, "{w} wide");
        assert_eq!(cropped.to_rgb8().get_pixel(99, 0).0[0], 149, "{w} wide");
    }
}

#[test]
fn centre_crop_rounds_half_pixel_window_sides_up() {
    // Mutation survivor: truncating the height branch passed (every
    // pinned case divided exactly). 101x200 -> 2:1 is 101x50.5, which
    // rounds to 51, not 50; the width branch rounds the same way.
    let img = image::DynamicImage::ImageRgb8(row_colour_image(101, 200));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(2, 1))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (101, 51));

    let img = image::DynamicImage::ImageRgb8(col_colour_image(200, 101));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(1, 2))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (51, 101));
}

#[test]
fn trim_borders_keeps_the_content_pixels_not_just_the_size() {
    // Mutation survivor: cropping at (0,0) with the right size passed
    // — only dimensions were asserted. The trimmed frame's corners
    // must be the content, including a marker at its top-left.
    let mut img = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
    for x in 10..80 {
        for y in 5..85 {
            img.put_pixel(x, y, Rgb([200, 200, 200]));
        }
    }
    img.put_pixel(10, 5, Rgb([0, 255, 0]));
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgb8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (70, 80));
    let rgb = cropped.to_rgb8();
    assert_eq!(rgb.get_pixel(0, 0).0, [0, 255, 0]);
    assert_eq!(rgb.get_pixel(69, 79).0, [200, 200, 200]);
}

#[test]
fn trim_borders_keys_on_the_top_left_corner_colour() {
    // Mutation survivor: keying on the last pixel passed because every
    // fixture's border was uniform all the way round. A lone blue
    // corner pixel makes blue the background colour, so nothing is a
    // uniform blue border and the frame survives whole.
    let mut img = RgbImage::from_pixel(100, 100, Rgb([255, 255, 255]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgb([50, 50, 50]));
        }
    }
    img.put_pixel(0, 0, Rgb([0, 0, 255]));
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgb8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (100, 100));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0, [0, 0, 255]);
}

#[test]
fn auto_crop_output_is_jpeg() {
    // Mutation survivor: encoding PNG instead of JPEG passed (dims
    // and non-empty only), while callers store the bytes as JPEG.
    let src = bordered_image(Rgb([255, 255, 255]), Rgb([50, 50, 50]));
    let (out, _dims) = auto_crop(&src, CropMode::TrimBorders, None).unwrap();
    assert_eq!(&out[0..2], &[0xFF, 0xD8]);
    assert_eq!(image::guess_format(&out).unwrap(), image::ImageFormat::Jpeg);
}

// ── Alpha-aware trim ────────────────────────────────────────────────
// Trim scanned an RGB conversion, so alpha never entered the
// background comparison: a transparent border around opaque content
// of the same RGB read as one solid frame (no trim), an opaque edge
// sharing the transparent corner's RGB was cut away as border, and
// fully-transparent pixels carrying arbitrary RGB blocked trimming.

#[test]
fn trim_borders_trims_transparent_border_around_same_rgb_opaque_content() {
    use image::{Rgba, RgbaImage};

    let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 0]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [0, 0, 0, 255]);
}

#[test]
fn trim_borders_keeps_opaque_edge_sharing_transparent_corner_rgb() {
    use image::{Rgba, RgbaImage};

    // Transparent black border, opaque black product edge, red centre:
    // the visible black edge is content, not border, even though its
    // RGB equals the corner's.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 0]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
    for x in 30..70 {
        for y in 30..70 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    let rgba = cropped.to_rgba8();
    assert_eq!(rgba.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(rgba.get_pixel(40, 40).0, [255, 0, 0, 255]);
}

#[test]
fn trim_borders_treats_fully_transparent_pixels_as_background_whatever_their_rgb() {
    use image::{Rgba, RgbaImage};

    // Invisible pixels have no colour: a transparent border whose
    // stored RGB varies (encoders leave arbitrary values there) is
    // still one uniform background.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 0]));
    for x in 0..100 {
        for y in 0..100 {
            if (10..90).contains(&x) && (10..90).contains(&y) {
                img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            } else if (x + y) % 2 == 0 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            }
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [255, 0, 0, 255]);
}

#[test]
fn trim_borders_keeps_semi_transparent_ring_inside_opaque_border() {
    use image::{Rgba, RgbaImage};

    // Same RGB, different alpha is a different colour: only the
    // opaque white border trims; the semi-transparent white ring is
    // visible content and stays.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 128]));
        }
    }
    for x in 30..70 {
        for y in 30..70 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [255, 255, 255, 128]);
}

#[test]
fn trim_borders_fully_transparent_image_returns_original_with_alpha() {
    use image::{Rgba, RgbaImage};

    // No visible content: the solid-frame guard returns the frame
    // whole, alpha included, instead of an opaque RGB conversion.
    let img = RgbaImage::from_fn(40, 30, |x, y| Rgba([x as u8, y as u8, 0, 0]));
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (40, 30));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0[3], 0);
    assert_eq!(cropped.to_rgba8().get_pixel(39, 29).0[3], 0);
}

#[test]
fn centre_and_smart_crop_round_the_vertical_offset() {
    // Mutation survivors: flooring or ceiling the vertical offset
    // passed because every pinned fixture had even slack. 100x201 ->
    // 1:1 leaves 101px of slack: centre rounds 50.5 up to row 51
    // (floor would start at 50), smart rounds 35.35 down to row 35
    // (ceil would start at 36).
    let img = image::DynamicImage::ImageRgb8(row_colour_image(100, 201));
    let target = Some(ImageDimensions::new(1, 1));

    let centre = auto_crop_img(img.clone(), CropMode::CenterCrop, target).unwrap();
    assert_eq!((centre.width(), centre.height()), (100, 100));
    assert_eq!(centre.to_rgb8().get_pixel(0, 0).0[0], 51);
    assert_eq!(centre.to_rgb8().get_pixel(0, 99).0[0], 150);

    let smart = auto_crop_img(img, CropMode::Smart, target).unwrap();
    assert_eq!((smart.width(), smart.height()), (100, 100));
    assert_eq!(smart.to_rgb8().get_pixel(0, 0).0[0], 35);
    assert_eq!(smart.to_rgb8().get_pixel(0, 99).0[0], 134);
}

// ── Mutation round: alpha background, smart centring, far corners ──

#[test]
fn trim_borders_keeps_transparent_ring_inside_opaque_border() {
    use image::{Rgba, RgbaImage};

    // Mutation survivor: treating every fully transparent pixel as
    // background (dropping the corner-alpha condition) passed,
    // because every transparent fixture had a transparent corner.
    // Here the corner is opaque white, so the transparent ring
    // inside it is a visible boundary against the border colour,
    // not more border: only the opaque frame trims.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 0]));
        }
    }
    for x in 30..70 {
        for y in 30..70 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [255, 255, 255, 0]);
    assert_eq!(cropped.to_rgba8().get_pixel(40, 40).0, [255, 0, 0, 255]);
}

#[test]
fn smart_crop_centres_horizontally_like_centre_crop() {
    // The smart bias is vertical only; horizontally the window is
    // centred exactly as CenterCrop centres it. Every earlier smart
    // fixture was taller than wide (no horizontal slack), so a
    // left-aligned smart window would have passed.
    let img = image::DynamicImage::ImageRgb8(col_colour_image(200, 100));
    let cropped = auto_crop_img(img, CropMode::Smart, Some(ImageDimensions::new(1, 1))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (100, 100));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 50);
    assert_eq!(cropped.to_rgb8().get_pixel(99, 0).0[0], 149);
}

#[test]
fn trim_borders_keeps_lone_content_pixel_at_far_corners() {
    // A single content pixel touching the far edge must survive the
    // reverse bottom/right scans: the trim keeps exactly that pixel.
    for (cx, cy) in [(99, 99), (99, 0), (0, 99)] {
        let mut img = RgbImage::from_pixel(100, 100, Rgb([255, 255, 255]));
        img.put_pixel(cx, cy, Rgb([0, 200, 0]));
        let cropped = auto_crop_img(
            image::DynamicImage::ImageRgb8(img),
            CropMode::TrimBorders,
            None,
        )
        .unwrap();
        assert_eq!(
            (cropped.width(), cropped.height()),
            (1, 1),
            "content at ({cx},{cy})"
        );
        assert_eq!(
            cropped.to_rgb8().get_pixel(0, 0).0,
            [0, 200, 0],
            "content at ({cx},{cy})"
        );
    }
}

#[test]
fn auto_crop_refuses_degenerate_target_before_decoding() {
    // Bounds refusal precedes decode: a degenerate target is
    // InvalidDimensions even when the bytes are not an image at
    // all, so absurd requests never reach the decoder. TrimBorders
    // ignores the target, so its garbage input stays InvalidImage.
    for mode in [CropMode::CenterCrop, CropMode::Smart] {
        for target in [ImageDimensions::new(0, 100), ImageDimensions::new(100, 0)] {
            let result = auto_crop(b"not-an-image", mode, Some(target));
            assert!(
                matches!(result, Err(MediaError::InvalidDimensions(_))),
                "{mode:?} target {target:?} must refuse before decode"
            );
        }
    }
    let result = auto_crop(
        b"not-an-image",
        CropMode::TrimBorders,
        Some(ImageDimensions::new(0, 0)),
    );
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn centre_crop_window_side_may_exceed_the_other_source_side() {
    // Mutation survivor: clamping the crop window width to the source
    // HEIGHT (instead of the source width) passed every pin, because
    // no window side exceeded the other source side. A 240x60 source
    // cropped to 2:1 keeps a 120x60 window — wider than the source is
    // tall — centred at column 60.
    let img = image::DynamicImage::ImageRgb8(col_colour_image(240, 60));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(2, 1))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (120, 60));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 60);
    assert_eq!(cropped.to_rgb8().get_pixel(119, 0).0[0], 179);

    // Mirror: a 60x240 source cropped to 1:2 keeps a 60x120 window —
    // taller than the source is wide — centred at row 60.
    let img = image::DynamicImage::ImageRgb8(row_colour_image(60, 240));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(1, 2))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (60, 120));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 60);
    assert_eq!(cropped.to_rgb8().get_pixel(0, 119).0[0], 179);
}

#[test]
fn over_tall_source_refused_before_decode() {
    // 1x8193 is one pixel past the pipeline default max_side (8192) on
    // the height side; auto_crop must refuse it from the header probe,
    // matching MediaPipeline::transform, not decode it first.
    let img = RgbImage::from_pixel(1, 8193, Rgb([1, 2, 3]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let result = auto_crop(&buf, CropMode::TrimBorders, None);
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn centre_crop_window_side_rounds_to_nearest_not_up() {
    // Mutation survivors: ceil() in either window-side branch passed,
    // because every pinned fractional side was .5 or above (66.67,
    // 50.5), where round and ceil agree. A .25 fraction separates
    // them: 103x200 cropped to 4:3 is 103x77.25, which rounds to a
    // 77px height (ceil would keep 78), centred at row 62.
    let img = image::DynamicImage::ImageRgb8(row_colour_image(103, 200));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(4, 3))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (103, 77));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 62);
    assert_eq!(cropped.to_rgb8().get_pixel(0, 76).0[0], 138);

    // Mirror width branch: 200x103 cropped to 3:4 is 77.25x103,
    // rounding to a 77px width starting at column 61.
    let img = image::DynamicImage::ImageRgb8(col_colour_image(200, 103));
    let cropped =
        auto_crop_img(img, CropMode::CenterCrop, Some(ImageDimensions::new(3, 4))).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (77, 103));
    assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0[0], 61);
    assert_eq!(cropped.to_rgb8().get_pixel(76, 0).0[0], 137);
}

#[test]
fn trim_borders_semi_transparent_pixels_are_content_not_background() {
    use image::{Rgba, RgbaImage};

    // Mutation survivors: relaxing either side of the fully-transparent
    // background rule to alpha < 255 passed, because no fixture paired
    // a semi-transparent pixel with a transparent one. Only alpha 0 is
    // invisible; a semi-transparent ring is visible content in both
    // directions.
    //
    // Transparent corner, semi-transparent ring: the ring must stay.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 0]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 128]));
        }
    }
    for x in 30..70 {
        for y in 30..70 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [255, 255, 255, 128]);

    // Semi-transparent corner, fully transparent ring: the ring is
    // not the corner colour and the corner is not invisible, so only
    // the exact semi-transparent border trims.
    let mut img = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 128]));
    for x in 10..90 {
        for y in 10..90 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 0]));
        }
    }
    for x in 30..70 {
        for y in 30..70 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let cropped = auto_crop_img(
        image::DynamicImage::ImageRgba8(img),
        CropMode::TrimBorders,
        None,
    )
    .unwrap();
    assert_eq!((cropped.width(), cropped.height()), (80, 80));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [255, 255, 255, 0]);
    assert_eq!(cropped.to_rgba8().get_pixel(40, 40).0, [255, 0, 0, 255]);
}

#[test]
fn trim_borders_keys_on_every_colour_channel() {
    // Mutation survivors: dropping any single channel (R, G, or B)
    // from the background equality passed, because every content
    // fixture differed from its border in several channels at once.
    // Content one step off the border in exactly one channel is a
    // different colour and must survive the trim whole.
    for centre in [
        Rgb([101, 100, 100]),
        Rgb([100, 101, 100]),
        Rgb([100, 100, 101]),
    ] {
        let mut img = RgbImage::from_pixel(100, 100, Rgb([100, 100, 100]));
        for x in 10..90 {
            for y in 10..90 {
                img.put_pixel(x, y, centre);
            }
        }
        let cropped = auto_crop_img(
            image::DynamicImage::ImageRgb8(img),
            CropMode::TrimBorders,
            None,
        )
        .unwrap();
        assert_eq!(
            (cropped.width(), cropped.height()),
            (80, 80),
            "centre {centre:?} must not trim as border"
        );
        assert_eq!(cropped.to_rgb8().get_pixel(0, 0).0, centre.0);
    }
}

//! Image compression — tests.
//!
//! Verifies JPEG re-encode at different quality presets and that PNG
//! output round-trips.

use std::io::Cursor;

use image::RgbImage;

use super::{compress, compress_img};
use crate::{ImageFormat, MediaError, compress::Quality};

/// A photographic-ish source: a 100×100 gradient (JPEG-compressible).
fn source_image() -> Vec<u8> {
    let mut img = RgbImage::new(100, 100);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgb([x as u8, y as u8, 128]);
    }
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn jpeg_compress_produces_valid_output() {
    let src = source_image();
    let out = compress(&src, ImageFormat::Jpeg, Quality::Medium).unwrap();
    assert!(!out.is_empty());
    // Output must be a decodable JPEG.
    let decoded = image::load_from_memory(&out).unwrap();
    assert!(decoded.width() > 0);
}

#[test]
fn higher_quality_is_strictly_larger() {
    let src = source_image();
    let low = compress(&src, ImageFormat::Jpeg, Quality::Low).unwrap();
    let high = compress(&src, ImageFormat::Jpeg, Quality::High).unwrap();
    // Quality 90 > quality 65 in size on this gradient. Strict, so a
    // fixed-quality encoder mutant (ignoring the preset) fails here.
    assert!(
        high.len() > low.len(),
        "high={} low={}",
        high.len(),
        low.len()
    );
}

#[test]
fn png_round_trips() {
    let src = source_image();
    let out = compress(&src, ImageFormat::Png, Quality::Medium).unwrap();
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!(decoded.width(), 100);
    assert_eq!(decoded.height(), 100);
}

#[test]
fn webp_compress_encodes_source_as_webp() {
    // Regression: the byte-level WebP arm used to return the input
    // verbatim, so a PNG (or arbitrary bytes) requested as WebP came
    // back mislabelled as WebP. The output must be a real WebP frame
    // carrying the source pixels, like every other target format.
    let src = source_image();
    let out = compress(&src, ImageFormat::WebP, Quality::Low).unwrap();
    assert_ne!(out, src);
    assert_eq!(&out[0..4], b"RIFF");
    assert_eq!(&out[8..12], b"WEBP");
    assert_eq!(image::guess_format(&out).unwrap(), image::ImageFormat::WebP);
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (100, 100));
    assert_eq!(decoded.to_rgb8().get_pixel(0, 0).0, [0, 0, 128]);
    assert_eq!(decoded.to_rgb8().get_pixel(99, 99).0, [99, 99, 128]);
}

#[test]
fn rejects_invalid_input() {
    let result = compress(b"not-an-image", ImageFormat::Jpeg, Quality::Medium);
    assert!(matches!(result, Err(MediaError::InvalidImage(_))));
}

#[test]
fn expected_ratio_is_reasonable() {
    assert!(super::expected_ratio(ImageFormat::Jpeg, Quality::High) < 1.0);
    assert!(super::expected_ratio(ImageFormat::Jpeg, Quality::High) > 0.0);
}

// ── M2: quality bounds, WebP encode arm, refusal paths ─────────────

#[test]
fn quality_presets_map_to_exact_jpeg_factors_within_bounds() {
    // Quality is a closed preset enum (no numeric constructor), so the
    // 0 / 100 / >100 inputs a raw quality knob would need refused are
    // unrepresentable; what must hold is every preset landing strictly
    // inside the JPEG 1..=100 range, ordered Low < Medium < High.
    assert_eq!(Quality::Low.jpeg_quality(), 65);
    assert_eq!(Quality::Medium.jpeg_quality(), 80);
    assert_eq!(Quality::High.jpeg_quality(), 90);
    for quality in [Quality::Low, Quality::Medium, Quality::High] {
        assert!((1..=100).contains(&quality.jpeg_quality()));
    }
    assert!(Quality::Low.jpeg_quality() < Quality::Medium.jpeg_quality());
    assert!(Quality::Medium.jpeg_quality() < Quality::High.jpeg_quality());
}

#[test]
fn expected_ratio_is_exact_per_format_and_quality_invariant() {
    for quality in [Quality::Low, Quality::Medium, Quality::High] {
        assert_eq!(super::expected_ratio(ImageFormat::Jpeg, quality), 0.20);
        assert_eq!(super::expected_ratio(ImageFormat::Png, quality), 0.60);
        assert_eq!(super::expected_ratio(ImageFormat::WebP, quality), 0.18);
    }
}

#[test]
fn compress_img_webp_encodes_a_decodable_lossless_frame() {
    // Pin the WebP encoder arm's output shape, not just non-empty.
    // (The byte-level `compress` reaches the same arm after decoding;
    // that path is pinned by `webp_compress_encodes_source_as_webp`.)
    let img = image::load_from_memory(&source_image()).unwrap();
    let out = compress_img(&img, ImageFormat::WebP, Quality::High).unwrap();
    assert_eq!(&out[0..4], b"RIFF");
    assert_eq!(&out[8..12], b"WEBP");
    assert_eq!(image::guess_format(&out).unwrap(), image::ImageFormat::WebP);
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (100, 100));
    // Lossless: the gradient corner pixel survives exactly.
    assert_eq!(decoded.to_rgb8().get_pixel(0, 0).0, [0, 0, 128]);
    assert_eq!(decoded.to_rgb8().get_pixel(99, 99).0, [99, 99, 128]);
}

#[test]
fn compress_refuses_empty_corrupt_and_truncated_input() {
    let src = source_image();
    // A PNG signature + partial IHDR: genuinely undecodable, not a
    // valid-but-unusual image.
    let truncated = &src[..20];
    for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
        for input in [&b""[..], &b"not-an-image"[..], truncated] {
            let result = compress(input, format, Quality::Medium);
            assert!(
                matches!(result, Err(MediaError::InvalidImage(_))),
                "{format:?} must refuse {} input bytes",
                input.len()
            );
        }
    }
}

#[test]
fn compress_img_refuses_zero_size_frame_for_every_format() {
    for (w, h) in [(0, 0), (0, 10), (10, 0)] {
        let img = image::DynamicImage::ImageRgb8(RgbImage::new(w, h));
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let result = compress_img(&img, format, Quality::Medium);
            assert!(
                result.is_err(),
                "{format:?} must refuse a {w}x{h} frame, got {} bytes",
                result.map(|bytes| bytes.len()).unwrap_or_default()
            );
        }
    }
}

#[test]
fn one_pixel_frame_round_trips_in_every_format() {
    let img = RgbImage::from_pixel(1, 1, image::Rgb([7, 8, 9]));
    let mut src = Vec::new();
    img.write_to(&mut Cursor::new(&mut src), image::ImageFormat::Png)
        .unwrap();

    let jpeg = compress(&src, ImageFormat::Jpeg, Quality::High).unwrap();
    assert_eq!(&jpeg[0..2], &[0xFF, 0xD8]);
    assert_eq!(
        image::guess_format(&jpeg).unwrap(),
        image::ImageFormat::Jpeg
    );
    let decoded = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (1, 1));

    let png = compress(&src, ImageFormat::Png, Quality::Low).unwrap();
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (1, 1));
    assert_eq!(decoded.to_rgb8().get_pixel(0, 0).0, [7, 8, 9]);

    let frame = image::load_from_memory(&src).unwrap();
    let webp = compress_img(&frame, ImageFormat::WebP, Quality::Medium).unwrap();
    let decoded = image::load_from_memory(&webp).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (1, 1));
    assert_eq!(decoded.to_rgb8().get_pixel(0, 0).0, [7, 8, 9]);
}

#[test]
fn jpeg_output_keeps_source_dimensions_and_format() {
    let out = compress(&source_image(), ImageFormat::Jpeg, Quality::Low).unwrap();
    assert_eq!(&out[0..2], &[0xFF, 0xD8]);
    assert_eq!(image::guess_format(&out).unwrap(), image::ImageFormat::Jpeg);
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (100, 100));
}

#[test]
fn png_and_webp_preserve_alpha_exactly() {
    // Mutation survivors: encoding PNG/WebP from an RGB frame passed
    // because every fixture was opaque. A translucent logo pixel must
    // keep its alpha through both lossless formats.
    let frame = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        4,
        4,
        image::Rgba([200, 30, 60, 128]),
    ));
    for format in [ImageFormat::Png, ImageFormat::WebP] {
        let out = compress_img(&frame, format, Quality::Medium).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 4), "{format:?}");
        assert_eq!(
            decoded.to_rgba8().get_pixel(0, 0).0,
            [200, 30, 60, 128],
            "{format:?} must preserve alpha"
        );
    }
}

#[test]
fn jpeg_encode_drops_alpha_without_premultiplying_colour() {
    // Mutation survivor: handing the RGBA frame to the JPEG encoder
    // instead of converting to RGB first. JPEG has no alpha, so a
    // fully transparent red frame must encode as red (alpha dropped),
    // never premultiplied toward black.
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        64,
        64,
        image::Rgba([255, 0, 0, 0]),
    ));
    let out = compress_img(&img, ImageFormat::Jpeg, Quality::High).unwrap();
    let decoded = image::load_from_memory(&out).unwrap().to_rgb8();
    let centre = decoded.get_pixel(32, 32).0;
    assert!(
        centre[0] > 200 && centre[1] < 55 && centre[2] < 55,
        "transparent red must stay red in JPEG, got {centre:?}"
    );
}

#[test]
fn compress_img_keeps_non_square_dimensions_in_every_format() {
    // Mutation survivor: swapping width/height in the WebP encoder
    // call passed because every WebP fixture was square (100x100,
    // 4x4, 1x1) and the pipeline discards the encoded bytes, so a
    // transposed frame was never decoded. A 6x4 frame must stay 6x4
    // in every format, with the lossless corners pixel-exact.
    let frame = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(6, 4, |x, y| {
        image::Rgba([(x * 40) as u8, (y * 60) as u8, 128, 255])
    }));
    for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
        let out = compress_img(&frame, format, Quality::High).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!(
            (decoded.width(), decoded.height()),
            (6, 4),
            "{format:?} must not transpose a non-square frame"
        );
        if format != ImageFormat::Jpeg {
            let rgba = decoded.to_rgba8();
            assert_eq!(rgba.get_pixel(0, 0).0, [0, 0, 128, 255], "{format:?}");
            assert_eq!(rgba.get_pixel(5, 3).0, [200, 180, 128, 255], "{format:?}");
        }
    }
}

#[test]
fn compress_img_zero_frame_refusal_is_invalid_image_variant() {
    // The zero-frame refusal is an encode failure, so callers see
    // InvalidImage for every format — not a dimensions error and
    // not a panic from the encoder.
    for (w, h) in [(0, 10), (10, 0)] {
        let img = image::DynamicImage::ImageRgb8(RgbImage::new(w, h));
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let result = compress_img(&img, format, Quality::Medium);
            assert!(
                matches!(result, Err(MediaError::InvalidImage(_))),
                "{format:?} {w}x{h} must refuse as InvalidImage"
            );
        }
    }
}

#[test]
fn jpeg_output_is_three_component_not_four() {
    // The JPEG arm encodes an RGB frame; feeding the encoder an RGBA
    // frame instead would risk a four-component (Adobe YCCK-style)
    // file that some decoders render inverted. Pin the SOF component
    // count of the emitted file at three.
    let src = source_image();
    let out = compress(&src, ImageFormat::Jpeg, Quality::Medium).unwrap();
    assert_eq!(&out[..2], &[0xFF, 0xD8], "JPEG SOI marker");
    let mut i = 2usize;
    let components = loop {
        assert_eq!(out[i], 0xFF, "marker prefix at {i}");
        let marker = out[i + 1];
        let len = u16::from_be_bytes([out[i + 2], out[i + 3]]) as usize;
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
            // SOF: length(2) precision(1) height(2) width(2) then the
            // component count.
            break out[i + 2 + 2 + 1 + 2 + 2];
        }
        assert_ne!(marker, 0xDA, "reached SOS without an SOF");
        i += 2 + len;
    };
    assert_eq!(components, 3);
}

#[test]
fn over_wide_source_refused_before_decode() {
    // 8193x1 is one pixel past the pipeline default max_side (8192);
    // compress must refuse it from the header probe, matching
    // MediaPipeline::transform, not decode it first.
    let img = RgbImage::from_pixel(8193, 1, image::Rgb([1, 2, 3]));
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    let result = compress(&buf, ImageFormat::Jpeg, Quality::Medium);
    assert!(matches!(result, Err(MediaError::InvalidDimensions(_))));
}

#[test]
fn jpeg_quality_presets_order_output_size_strictly() {
    // Mutation survivors: clamping the encoder quality with min(80)
    // or max(80) passed, because only Low < High size was pinned and
    // the exact preset factors were asserted on the enum, not on the
    // encoder call. On a noisy source every preset must produce a
    // strictly larger file than the one below it.
    let img = RgbImage::from_fn(256, 256, |x, y| {
        image::Rgb([
            ((x * 37 + y * 17) % 256) as u8,
            ((x * 11 + y * 53) % 256) as u8,
            (x ^ y) as u8,
        ])
    });
    let mut src = Vec::new();
    img.write_to(&mut Cursor::new(&mut src), image::ImageFormat::Png)
        .unwrap();

    let low = compress(&src, ImageFormat::Jpeg, Quality::Low).unwrap();
    let medium = compress(&src, ImageFormat::Jpeg, Quality::Medium).unwrap();
    let high = compress(&src, ImageFormat::Jpeg, Quality::High).unwrap();
    assert!(
        low.len() < medium.len() && medium.len() < high.len(),
        "low={} medium={} high={}",
        low.len(),
        medium.len(),
        high.len()
    );
    assert_ne!(low, medium);
    assert_ne!(medium, high);
}

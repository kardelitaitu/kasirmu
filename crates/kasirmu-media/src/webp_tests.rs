//! Tests for the WebP ingest pipeline (spec 0046b), ported with the
//! module from `kasirmu_bridge::products_images`: magic-byte sniffing,
//! the transcode pipeline (size/dimension caps, adaptive quality,
//! format and colour-type handling), and the 16-hex content hash.
//! The bridge keeps its own door-level tests over the re-exported
//! surface; these pin the pipeline where it now lives.

use super::*;
use crate::MediaError;
use image::GenericImageView;

/// Build a small solid-colour PNG and return its bytes.
fn tiny_png_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 50, 50, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Build a solid-colour JPEG and return its bytes.
fn tiny_jpeg_bytes() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(64, 64, image::Rgb([120, 200, 90]));
    let mut out = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut out),
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    out
}

#[test]
fn sniff_detects_png_jpeg_and_webp() {
    assert_eq!(sniff_format(&tiny_png_bytes()), Ok("png"));
    assert_eq!(sniff_format(&tiny_jpeg_bytes()), Ok("jpeg"));
    // RIFF....WEBP header
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&[0u8; 4]);
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(&[0u8; 8]);
    assert_eq!(sniff_format(&bytes), Ok("webp"));
}

#[test]
fn sniff_rejects_unknown_format_and_short_input() {
    assert!(sniff_format(b"GIF89a...........").is_err());
    assert!(sniff_format(b"tiny").is_err());
    assert!(sniff_format(&[0u8; 12]).is_err());
}

#[test]
fn sniff_boundaries_are_exact() {
    // One byte short of the header floor refuses as too small even
    // with valid PNG magic; exactly at the floor the magic decides.
    let mut short = vec![0x89, 0x50, 0x4E, 0x47];
    short.extend_from_slice(&[0u8; 7]);
    assert_eq!(short.len(), 11);
    assert!(
        matches!(sniff_format(&short), Err(m) if m.contains("too small")),
        "11 bytes cannot carry a header: {:?}",
        sniff_format(&short)
    );
    let mut exact_webp = Vec::new();
    exact_webp.extend_from_slice(b"RIFF");
    exact_webp.extend_from_slice(&[0u8; 4]);
    exact_webp.extend_from_slice(b"WEBP");
    assert_eq!(exact_webp.len(), 12);
    assert_eq!(sniff_format(&exact_webp), Ok("webp"));

    // Magic is case-sensitive and anchored at offset zero: a
    // lowercase riff or a JPEG signature one byte in is not an image
    // this pipeline accepts.
    let mut lower = exact_webp.clone();
    lower[0] = b'r';
    assert!(sniff_format(&lower).is_err());
    let mut offset_jpeg = vec![0x00, 0xFF, 0xD8, 0xFF];
    offset_jpeg.extend_from_slice(&[0u8; 8]);
    assert!(sniff_format(&offset_jpeg).is_err());
    let mut wrong_png = vec![0x89, 0x50, 0x4E, 0x48];
    wrong_png.extend_from_slice(&[0u8; 8]);
    assert!(sniff_format(&wrong_png).is_err());
}

#[test]
fn transcode_png_and_jpeg_to_webp_under_caps() {
    for bytes in [tiny_png_bytes(), tiny_jpeg_bytes()] {
        let webp = transcode_to_webp(&bytes).unwrap();
        assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
        assert!(
            webp.len() <= SIZE_HARD_REJECT,
            "webp too large: {}",
            webp.len()
        );
        assert_ne!(webp, [] as [u8; 0]);
    }
    // Re-transcoding a stored WebP is accepted and stays under cap.
    let webp = transcode_to_webp(&tiny_png_bytes()).unwrap();
    let again = transcode_to_webp(&webp).unwrap();
    assert!(again.len() <= SIZE_HARD_REJECT);
}

#[test]
fn transcode_rejects_oversized_and_garbage_input() {
    // A 5000x5000 all-black PNG exceeds MAX_DIMENSION.
    let img = image::RgbaImage::new(5000, 5000);
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let err = transcode_to_webp(&out).unwrap_err();
    assert!(matches!(err, MediaError::InvalidImage(_)));

    let garbage = vec![0x00u8; 512];
    let err = transcode_to_webp(&garbage).unwrap_err();
    assert!(matches!(err, MediaError::InvalidImage(_)));

    // PNG magic over zeroed chunks: sniff accepts, transcode refuses.
    let mut fake_png = vec![0x89, 0x50, 0x4E, 0x47];
    fake_png.extend_from_slice(&[0u8; 64]);
    assert_eq!(sniff_format(&fake_png), Ok("png"));
    assert!(matches!(
        transcode_to_webp(&fake_png).unwrap_err(),
        MediaError::InvalidImage(_)
    ));
}

#[test]
fn transcode_preserves_aspect_ratio_within_512() {
    // 1024x512 input gives 512x256 output (longest edge 512)
    let img = image::RgbaImage::from_fn(1024, 512, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 0, 255])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let webp = transcode_to_webp(&out).unwrap();
    let decoded = image::load_from_memory(&webp).unwrap();
    assert_eq!(decoded.dimensions(), (512, 256));
}

#[test]
fn transcode_dimension_boundaries() {
    let png_of = |w: u32, h: u32| -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    };
    // Exactly at the dimension cap is accepted and the long edge
    // caps at 512 with the short edge floored at one pixel.
    let webp = transcode_to_webp(&png_of(MAX_DIMENSION, 8)).expect("4096 wide is at the cap");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (512, 1)
    );
    let webp = transcode_to_webp(&png_of(8, MAX_DIMENSION)).expect("4096 tall is at the cap");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (1, 512)
    );
    // One pixel past the cap refuses before decode, naming the size.
    let err =
        transcode_to_webp(&png_of(MAX_DIMENSION + 1, 8)).expect_err("4097 wide is past the cap");
    assert!(
        matches!(&err, MediaError::InvalidImage(m) if m.contains("4097") && m.contains("exceed max")),
        "{err:?}"
    );
    // The smallest image upscales to the full target square.
    let webp = transcode_to_webp(&png_of(1, 1)).expect("1x1 transcodes");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (512, 512)
    );
}

#[test]
fn transcode_accepts_grayscale_and_16bit_images() {
    // Grayscale PNG: decodes to Luma8, which the encoder rejects
    // natively; the pipeline must convert, not refuse the photo.
    let gray = image::GrayImage::from_pixel(64, 64, image::Luma([128]));
    let mut gray_png = Vec::new();
    gray.write_to(
        &mut std::io::Cursor::new(&mut gray_png),
        image::ImageFormat::Png,
    )
    .unwrap();
    assert_eq!(sniff_format(&gray_png), Ok("png"));
    let webp = transcode_to_webp(&gray_png).expect("a grayscale PNG must transcode");
    let decoded = image::load_from_memory(&webp).unwrap();
    assert_eq!(decoded.dimensions(), (512, 512));
    let pixel = decoded.to_luma8().get_pixel(256, 256).0[0];
    assert!(
        (120..=136).contains(&pixel),
        "the gray value survives the transcode, got {pixel}"
    );

    // Gray+alpha PNG (LumaA8) takes the same conversion door.
    let gray_alpha = image::GrayAlphaImage::from_pixel(64, 64, image::LumaA([200, 255]));
    let mut ga_png = Vec::new();
    gray_alpha
        .write_to(
            &mut std::io::Cursor::new(&mut ga_png),
            image::ImageFormat::Png,
        )
        .unwrap();
    let webp = transcode_to_webp(&ga_png).expect("a gray+alpha PNG must transcode");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");

    // Grayscale JPEG decodes to Luma8 too.
    let mut gray_jpeg = Vec::new();
    gray.write_to(
        &mut std::io::Cursor::new(&mut gray_jpeg),
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    assert_eq!(sniff_format(&gray_jpeg), Ok("jpeg"));
    let webp = transcode_to_webp(&gray_jpeg).expect("a grayscale JPEG must transcode");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");

    // 16-bit RGB PNG (Rgb16): a camera-exported product shot must
    // not be refused for its bit depth, and its colour must survive.
    let deep: image::ImageBuffer<image::Rgb<u16>, Vec<u16>> =
        image::ImageBuffer::from_pixel(64, 64, image::Rgb([65535, 0, 0]));
    let mut deep_png = Vec::new();
    deep.write_to(
        &mut std::io::Cursor::new(&mut deep_png),
        image::ImageFormat::Png,
    )
    .unwrap();
    let webp = transcode_to_webp(&deep_png).expect("a 16-bit PNG must transcode");
    let decoded = image::load_from_memory(&webp).unwrap().to_rgb8();
    let pixel = decoded.get_pixel(256, 256).0;
    assert!(
        pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60,
        "the red survives the 16-bit conversion, got {pixel:?}"
    );
}

/// Deterministic block noise: `block` is the noise cell size in
/// pixels (1 = per-pixel). Amplitude is tuned so block 2 needs the
/// q30 fallback tier and block 1 needs the q24 floor tier.
fn noisy_png(block: u32) -> Vec<u8> {
    let mut state: u32 = 0x2545_F491;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let cells = (512 / block) as usize;
    let noise: Vec<u32> = (0..cells * cells * 3).map(|_| next()).collect();
    let img = image::RgbaImage::from_fn(512, 512, |x, y| {
        let cell = ((y / block) as usize * cells + (x / block) as usize) * 3;
        let chan = |i: usize| -> u8 {
            let n = noise[cell + i] % 97;
            (128i32 + n as i32 - 48).clamp(0, 255) as u8
        };
        image::Rgba([chan(0), chan(1), chan(2), 255])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[test]
fn transcode_adaptive_quality_tiers_land_under_the_cap() {
    // q40 encodes this past the cap; the q30 fallback lands under
    // it, and the result is larger than the floor tier would make
    // it, proving the fallback (not the floor) was the tier used.
    let webp = transcode_to_webp(&noisy_png(2)).expect("the fallback tier must land");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "fallback result over the cap: {}",
        webp.len()
    );
    assert!(
        webp.len() > 46_000,
        "expected the q30 tier size, got {} (floor tier would be smaller)",
        webp.len()
    );

    // Per-pixel noise at the same amplitude needs the floor tier.
    let webp = transcode_to_webp(&noisy_png(1)).expect("the floor tier must land");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "floor result over the cap: {}",
        webp.len()
    );
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
}

#[test]
fn transcode_refuses_noise_that_cannot_reach_the_size_cap() {
    // Deterministic full-amplitude per-pixel noise: WebP at the
    // floor quality still cannot squeeze 512x512 of entropy under
    // the 48 KiB cap, so every adaptive tier is tried and the
    // transcode refuses instead of storing an over-cap image.
    let mut state: u32 = 0x2545_F491;
    let img = image::RgbaImage::from_fn(512, 512, |_, _| {
        // xorshift32, deterministic, no rand dependency.
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        image::Rgba([
            (state >> 24) as u8,
            (state >> 16) as u8,
            (state >> 8) as u8,
            255,
        ])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let err = transcode_to_webp(&out).expect_err("noise over the cap must refuse");
    assert!(
        matches!(&err, MediaError::InvalidImage(m) if m.contains("even at quality")),
        "over-cap noise refuses naming the floor quality, got {err:?}"
    );
}

#[test]
fn encode_webp_adaptive_encoder_refusal_and_cap() {
    // A colour type the transcode pipeline converts away: through
    // the seam the encoder refusal faults as InvalidImage naming
    // the encoder, never a panic, if a future type slips past.
    let gray =
        image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(64, 64, image::Luma([128])));
    let err = encode_webp_adaptive(&gray).expect_err("the encoder refuses luma");
    assert!(
        matches!(&err, MediaError::InvalidImage(m) if m.contains("creating webp encoder")),
        "{err:?}"
    );
    // A plain RGB image encodes under the cap.
    let rgb = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        64,
        image::Rgb([200, 50, 50]),
    ));
    let webp = encode_webp_adaptive(&rgb).expect("rgb encodes");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(webp.len() <= SIZE_HARD_REJECT);
}

#[test]
fn sha256_hex16_is_stable_and_matches_known_vectors() {
    let hash = sha256_hex16(b"hello world");
    assert_eq!(hash.len(), 16);
    assert_eq!(hash, sha256_hex16(b"hello world"));
    assert_ne!(hash, sha256_hex16(b"hello worlD"));
    assert!(
        hash.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    // Known-answer vectors: the hash is a content address other
    // devices resolve, so its exact value is a wire contract.
    assert_eq!(sha256_hex16(b""), "e3b0c44298fc1c14");
    assert_eq!(sha256_hex16(b"abc"), "ba7816bf8f01cfea");
}

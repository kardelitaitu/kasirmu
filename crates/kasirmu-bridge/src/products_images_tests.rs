//! Tests for product image ingest pipeline (spec 0046b §3.3).
//!
//! Covers the pure helpers that don't need a Tauri runtime: magic-byte
//! sniffing, the WebP transcode pipeline (size/dimension caps, adaptive
//! quality, format rejection), and the 16-hex content hash.

use super::*;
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
fn sniff_detects_png() {
    let bytes = tiny_png_bytes();
    assert_eq!(sniff_format(&bytes), Ok("png"));
}

#[test]
fn sniff_detects_jpeg() {
    let bytes = tiny_jpeg_bytes();
    assert_eq!(sniff_format(&bytes), Ok("jpeg"));
}

#[test]
fn sniff_rejects_unknown_format() {
    let bytes = b"GIF89a..........."; // GIF magic — not allowed
    assert!(sniff_format(bytes).is_err());
}

#[test]
fn sniff_rejects_short_input() {
    assert!(sniff_format(b"tiny").is_err());
}

#[test]
fn sniff_accepts_webp_header() {
    // RIFF....WEBP header
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&[0u8; 4]);
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(&[0u8; 8]);
    assert_eq!(sniff_format(&bytes), Ok("webp"));
}

#[test]
fn transcode_png_to_webp_under_caps() {
    let bytes = tiny_png_bytes();
    let webp = transcode_to_webp(&bytes).unwrap();
    // Must be a WebP file, ≤ 512px, and under the hard reject cap.
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "webp too large: {}",
        webp.len()
    );
    assert!(!webp.is_empty());
}

#[test]
fn transcode_jpeg_to_webp_under_caps() {
    let bytes = tiny_jpeg_bytes();
    let webp = transcode_to_webp(&bytes).unwrap();
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(webp.len() <= SIZE_HARD_REJECT);
}

#[test]
fn transcode_rejects_oversized_input() {
    // A 5000x5000 all-black PNG would exceed MAX_DIMENSION.
    let img = image::RgbaImage::new(5000, 5000);
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    // 5000*5000 = 25M pixels > 16.7M cap → rejected
    let err = transcode_to_webp(&out).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
}

#[test]
fn transcode_rejects_garbage_bytes() {
    let garbage = vec![0x00u8; 512];
    let err = transcode_to_webp(&garbage).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
}

#[test]
fn transcode_preserves_aspect_ratio_within_512() {
    // 1024x512 input → 512x256 output (longest edge 512)
    let img = image::RgbaImage::from_fn(1024, 512, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 0, 255])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let webp = transcode_to_webp(&out).unwrap();

    // Decode the resulting WebP to verify dimensions
    let decoded = image::load_from_memory(&webp).unwrap();
    let (w, h) = decoded.dimensions();
    assert_eq!(w, 512);
    assert_eq!(h, 256);
}

#[test]
fn sha256_hex16_is_stable_and_16_chars() {
    let hash = sha256_hex16(b"hello world");
    assert_eq!(hash.len(), 16);
    // Deterministic
    assert_eq!(hash, sha256_hex16(b"hello world"));
    // Different input → different hash
    assert_ne!(hash, sha256_hex16(b"hello worlD"));
    // All lowercase hex
    assert!(
        hash.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

// ── State-transition refusals (coverage slice 3) ─────────────────────

#[tokio::test]
async fn ingest_refuses_empty_missing_and_garbage_source() {
    let dir = std::env::temp_dir();
    assert!(matches!(
        ingest_to_store("", &dir).await.unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(matches!(
        ingest_to_store("/nonexistent/nope.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    let garbage = dir.join("kasirmu-bridge-garbage-image.bin");
    std::fs::write(&garbage, vec![0x47u8; 256]).unwrap();
    let err = ingest_to_store(garbage.to_str().unwrap(), &dir)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let _ = std::fs::remove_file(&garbage);
}

#[tokio::test]
async fn ingest_refuses_oversized_file_before_sniffing() {
    let dir = std::env::temp_dir();
    let big = dir.join("kasirmu-bridge-oversized-image.bin");
    std::fs::write(&big, vec![0x89u8; (MAX_INPUT_BYTES as usize) + 1]).unwrap();
    let err = ingest_to_store(big.to_str().unwrap(), &dir)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );
    let _ = std::fs::remove_file(&big);
}

#[tokio::test]
async fn set_image_refuses_bad_slot_and_without_permission() {
    let bridge = crate::testing::TestBridge::new();
    let dir = std::env::temp_dir();
    let token = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    for slot in [0, 6, -1] {
        let err = set_image_scoped(&bridge.ctx(), &token, "p1", slot, "x.png", &dir)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("slot must be")),
            "slot {slot}: {err:?}"
        );
    }
    let read_token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(matches!(
        set_image_scoped(&bridge.ctx(), &read_token, "p1", 1, "x.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        clear_image_scoped(&bridge.ctx(), &read_token, "p1", 1)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        set_image_scoped(&bridge.ctx(), "bogus", "p1", 1, "x.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
}

#[tokio::test]
async fn list_and_clear_images_unknown_product() {
    let bridge = crate::testing::TestBridge::new();
    let read_token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    // Unknown product lists empty or refuses in core — never invents rows.
    match list_images_scoped(&bridge.ctx(), &read_token, "no-such-product").await {
        Ok(images) => assert!(images.is_empty()),
        Err(e) => assert!(matches!(e, BridgeError::Core { .. }), "{e:?}"),
    }
    let update_token = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    // Clearing an unassigned slot is refused or a no-op, never a panic.
    let _ = clear_image_scoped(&bridge.ctx(), &update_token, "no-such-product", 1).await;
}

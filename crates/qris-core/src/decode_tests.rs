//! Tests for `decode`: render a real payload (render feature) or use raw
//! PNG bytes, then decode it back. Wired from `decode.rs`.

use super::*;

#[cfg(feature = "render")]
fn sample_payload() -> String {
    crate::QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap()
}

#[cfg(feature = "render")]
#[test]
fn rendered_png_decodes_back_to_exact_payload() {
    let payload = sample_payload();
    let png = crate::render::to_png(&payload, 512).unwrap();
    assert_eq!(decode_image_bytes(&png).unwrap(), payload);
}

#[cfg(feature = "render")]
#[test]
fn rendered_png_file_decodes_back_to_exact_payload() {
    let payload = sample_payload();
    let png = crate::render::to_png(&payload, 512).unwrap();
    let path = std::env::temp_dir().join(format!("qris-decode-{}.png", std::process::id()));
    std::fs::write(&path, &png).unwrap();
    let decoded = decode_image_file(&path);
    let _ = std::fs::remove_file(&path);
    assert_eq!(decoded.unwrap(), payload);
}

#[test]
fn missing_file_is_decode_error() {
    assert!(matches!(
        decode_image_file("/nonexistent/qris-sticker.png"),
        Err(QrisError::DecodeError(_))
    ));
}

#[test]
fn garbage_bytes_are_decode_error() {
    assert!(matches!(
        decode_image_bytes(b"not an image at all"),
        Err(QrisError::DecodeError(_))
    ));
    assert!(matches!(
        decode_image_bytes(&[]),
        Err(QrisError::DecodeError(_))
    ));
}

#[test]
fn blank_image_has_no_qr_grid() {
    // A valid PNG with no QR code: encode a white image via the image crate.
    let img = image::GrayImage::from_pixel(64, 64, image::Luma([255u8]));
    let mut buf = Vec::new();
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    assert!(matches!(
        decode_image_bytes(&buf),
        Err(QrisError::DecodeError(_))
    ));
}

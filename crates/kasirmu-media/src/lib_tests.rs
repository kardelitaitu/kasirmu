//! Crate-root types — tests.

use super::{ImageDimensions, ImageFormat, MediaError};

#[test]
fn from_extension_known_formats_case_insensitive() {
    for (ext, expected) in [
        ("jpg", ImageFormat::Jpeg),
        ("jpeg", ImageFormat::Jpeg),
        ("JPG", ImageFormat::Jpeg),
        ("Jpeg", ImageFormat::Jpeg),
        ("jPeG", ImageFormat::Jpeg),
        ("png", ImageFormat::Png),
        ("PNG", ImageFormat::Png),
        ("Png", ImageFormat::Png),
        ("webp", ImageFormat::WebP),
        ("WEBP", ImageFormat::WebP),
        ("WebP", ImageFormat::WebP),
    ] {
        assert_eq!(
            ImageFormat::from_extension(ext),
            Some(expected),
            "extension {ext:?}"
        );
    }
}

#[test]
fn from_extension_unknown_or_malformed_is_none() {
    for ext in [
        "",
        "gif",
        "bmp",
        "tiff",
        "svg",
        "jpe",
        "pngg",
        "webp2",
        "jpeg2000",
        ".jpg",
        "jpg.",
        " jpg",
        "jpg ",
        "photo.jpg",
    ] {
        assert_eq!(ImageFormat::from_extension(ext), None, "extension {ext:?}");
    }
}

#[test]
fn mime_for_each_format() {
    assert_eq!(ImageFormat::Jpeg.mime(), "image/jpeg");
    assert_eq!(ImageFormat::Png.mime(), "image/png");
    assert_eq!(ImageFormat::WebP.mime(), "image/webp");

    // Extension -> format -> mime agrees for every supported spelling.
    assert_eq!(
        ImageFormat::from_extension("JPG").map(|f| f.mime()),
        Some("image/jpeg")
    );
    assert_eq!(
        ImageFormat::from_extension("png").map(|f| f.mime()),
        Some("image/png")
    );
    assert_eq!(
        ImageFormat::from_extension("WEBP").map(|f| f.mime()),
        Some("image/webp")
    );
}

#[test]
fn dimensions_new_stores_width_then_height() {
    let dims = ImageDimensions::new(640, 480);
    assert_eq!(dims.width, 640);
    assert_eq!(dims.height, 480);

    let zero_width = ImageDimensions::new(0, 480);
    assert_eq!(zero_width.width, 0);
    assert_eq!(zero_width.height, 480);

    let zero_height = ImageDimensions::new(640, 0);
    assert_eq!(zero_height.width, 640);
    assert_eq!(zero_height.height, 0);
}

#[test]
fn media_error_io_converts_from_io_error() {
    let err = MediaError::from(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "missing file",
    ));
    assert!(
        matches!(&err, MediaError::Io(inner) if inner.kind() == std::io::ErrorKind::NotFound),
        "expected Io(NotFound), got {err:?}"
    );
}

#[test]
fn media_error_variants_are_distinct() {
    assert!(matches!(
        MediaError::NotImplemented("x".into()),
        MediaError::NotImplemented(_)
    ));
    assert!(matches!(
        MediaError::InvalidImage("x".into()),
        MediaError::InvalidImage(_)
    ));
    assert!(matches!(
        MediaError::InvalidDimensions("x".into()),
        MediaError::InvalidDimensions(_)
    ));
}

/*
last audited 25-07-26 by RSA-Agent (kasirmu-media slice A: verified)
crate: kasirmu-media | status: SAFE | lint: CLEAN
findings: clean — no unwrap/panic/unsafe; sibling tests per convention
next: none | perf: M-2 support 25-07-26 — added the DynamicImage-taking variant (thumbnail_img / auto_crop_img) so the pipeline runs a single decode; byte-level API and behavior unchanged
*/
//! Thumbnail generation.
//!
//! Decodes an image with the `image` crate, scales it with a high-quality
//! filter while preserving aspect ratio, and re-encodes it. The output is
//! always an RGB(A) image, so a paletted/CMYK source is normalised to a
//! web-safe encoding.
//!
//! MED-C: this is a fit-to-box, not a pure downscale — a source SMALLER than
//! the requested box is scaled UP to the box (a 10x10 source with a 512 box
//! yields 512x512). That is deliberate (callers get the dimensions they asked
//! for) but the module doc used to say "downscales", which is wrong for that
//! case and matters when a tiny logo is stored at many times its original
//! size.

use std::io::Cursor;

use image::imageops::FilterType;

use crate::{ImageDimensions, MediaError};

/// Largest thumbnail bounding-box side accepted, in pixels.
///
/// Matches the pipeline's default `MediaLimits::max_side` (8192): a
/// box past it would upscale even a 1px source into a multi-gigabyte
/// frame, so it is refused before any resize allocation happens.
const MAX_THUMBNAIL_SIDE: u32 = 8192;

/// Generate a thumbnail of `image_data` fitting within `max_dimensions`.
///
/// # Arguments
///
/// * `image_data` — raw image bytes (JPEG / PNG / WebP / GIF / BMP).
/// * `max_dimensions` — the maximum bounding box for the thumbnail.
///   Aspect ratio is preserved; one side will match the bound exactly,
///   the other will be `<=` the bound.
///
/// # Returns
///
/// The re-encoded thumbnail bytes (JPEG) and its resulting dimensions.
///
/// # Errors
///
/// [`MediaError::InvalidImage`] if the input cannot be decoded, or
/// [`MediaError::InvalidDimensions`] if the source is degenerate
/// (zero width or height), exceeds the default ingestion limits
/// ([`crate::MediaLimits::default`]), or `max_dimensions` is zero or
/// exceeds the 8192px side cap.
pub fn generate_thumbnail(
    image_data: &[u8],
    max_dimensions: ImageDimensions,
) -> Result<(Vec<u8>, ImageDimensions), MediaError> {
    // Refuse a degenerate or over-cap box before decoding untrusted
    // bytes: the bound is known without touching the image.
    validate_max_dimensions(max_dimensions)?;

    let img = crate::pipeline::decode_within_limits(
        image_data,
        &crate::pipeline::MediaLimits::default(),
    )?;

    let (thumb, dims) = thumbnail_img(&img, max_dimensions)?;
    let rgb = thumb.to_rgb8();

    let mut out = Vec::new();
    rgb.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .map_err(|e| MediaError::InvalidImage(format!("encode: {e}")))?;

    Ok((out, dims))
}

/// Refuse a degenerate or over-cap thumbnail box. Shared by the
/// byte-level entry point (which validates before decoding) and
/// [`thumbnail_img`].
fn validate_max_dimensions(max_dimensions: ImageDimensions) -> Result<(), MediaError> {
    if max_dimensions.width == 0 || max_dimensions.height == 0 {
        return Err(MediaError::InvalidDimensions(
            "max dimensions must be positive".into(),
        ));
    }
    if max_dimensions.width > MAX_THUMBNAIL_SIDE || max_dimensions.height > MAX_THUMBNAIL_SIDE {
        return Err(MediaError::InvalidDimensions(
            "max dimensions exceed the 8192px side cap".into(),
        ));
    }
    Ok(())
}

/// Generate a thumbnail from an already-decoded image (M-2: lets the
/// pipeline resize without a re-decode round-trip per preset).
///
/// Returns the resized frame and its dimensions — the caller chooses the
/// encoding. Scale math and validation are identical to
/// [`generate_thumbnail`].
///
/// # Errors
///
/// [`MediaError::InvalidDimensions`] if `max_dimensions` or the source is
/// degenerate (zero width or height), or `max_dimensions` exceeds
/// the 8192px side cap.
pub fn thumbnail_img(
    img: &image::DynamicImage,
    max_dimensions: ImageDimensions,
) -> Result<(image::DynamicImage, ImageDimensions), MediaError> {
    validate_max_dimensions(max_dimensions)?;

    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(MediaError::InvalidDimensions(
            "source image has zero size".into(),
        ));
    }

    // Compute the largest dimensions that fit the box while preserving
    // aspect ratio: the binding side saturates the box exactly and the
    // other side follows the source ratio (floored, at least 1px for
    // extreme ratios). u64 math cannot overflow here — the box side is
    // capped at 8192 above and the source sides are u32.
    //
    // The previous width-first derivation undershot the box whenever
    // height bound (800x600 into 100x10 reported 13x9, saturating
    // neither side), and `resize` then re-fit that inexact-ratio box,
    // returning a 12x9 frame whose size disagreed with the reported
    // dimensions. `resize_exact` to the computed size keeps the frame
    // and the reported dimensions identical by construction.
    let (box_w, box_h) = (max_dimensions.width as u64, max_dimensions.height as u64);
    let (new_w, new_h) = if box_w * (h as u64) <= box_h * (w as u64) {
        // Width binds.
        let scaled_h = (box_w * (h as u64) / (w as u64)).clamp(1, box_h);
        (max_dimensions.width, scaled_h as u32)
    } else {
        // Height binds.
        let scaled_w = (box_h * (w as u64) / (h as u64)).clamp(1, box_w);
        (scaled_w as u32, max_dimensions.height)
    };

    // Triangle (bilinear) is the recommended high-quality downscale
    // filter; CatmullRom is sharper but slower. Triangle is the standard
    // trade-off for thumbnails.
    let thumb = img.resize_exact(new_w, new_h, FilterType::Triangle);

    Ok((thumb, ImageDimensions::new(new_w, new_h)))
}

/// A named thumbnail size preset, so callers don't hard-code pixel
/// values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThumbnailPreset {
    /// Small icon (e.g. 64×64).
    Icon,
    /// Small thumbnail (e.g. 128×128).
    Small,
    /// Medium thumbnail (e.g. 256×256).
    Medium,
    /// Large thumbnail (e.g. 512×512).
    Large,
}

impl ThumbnailPreset {
    /// The bounding-box dimensions for this preset.
    pub fn max_dimensions(&self) -> ImageDimensions {
        match self {
            Self::Icon => ImageDimensions::new(64, 64),
            Self::Small => ImageDimensions::new(128, 128),
            Self::Medium => ImageDimensions::new(256, 256),
            Self::Large => ImageDimensions::new(512, 512),
        }
    }
}

#[cfg(test)]
#[path = "thumbnail_tests.rs"]
mod tests;

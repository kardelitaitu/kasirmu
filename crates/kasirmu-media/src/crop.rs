/*
last audited 25-07-26 by RSA-Agent (kasirmu-media slice A: crop deep read)
crate: kasirmu-media | status: SAFE | lint: CLEAN
findings: exemplary — decode errors surfaced, zero-size source rejected, saturating/clamped crop math, solid-colour trim guard returns the original frame, Smart bias documented as heuristic fallback
next: none | perf: M-2 support 25-07-26 — added the DynamicImage-taking variant (thumbnail_img / auto_crop_img) so the pipeline runs a single decode; byte-level API and behavior unchanged
*/
//! Auto image crop.
//!
//! Two behaviours are implemented:
//!
//! * [`CropMode::TrimBorders`] — trims uniform (background-coloured)
//!   borders by scanning from each edge and cutting at the first pixel
//!   that differs from the corner colour.
//! * [`CropMode::CenterCrop`] — crops the image to a target aspect ratio
//!   centred on the middle of the source.
//! * [`CropMode::Smart`] — centre-crop with a slight upward bias (the
//!   typical "subject near the top" assumption for product photos). True
//!   saliency detection is future work; this is the documented fallback.

use std::io::Cursor;

use crate::{ImageDimensions, MediaError};

/// Crop behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CropMode {
    /// Trim uniform (background-coloured) borders automatically.
    TrimBorders,
    /// Centre-crop to the requested aspect ratio.
    CenterCrop,
    /// Smart-crop that keeps the detected subject in frame.
    Smart,
}

/// Auto-crop `image_data` according to `mode`.
///
/// `target` is required for [`CropMode::CenterCrop`] / [`CropMode::Smart`]
/// (the aspect ratio it implies); it is ignored for [`CropMode::TrimBorders`].
/// The result is re-encoded as JPEG.
///
/// # Errors
///
/// [`MediaError::InvalidImage`] if the input cannot be decoded, or
/// [`MediaError::InvalidDimensions`] if the source or target is
/// degenerate, or the source exceeds the default ingestion limits
/// ([`crate::MediaLimits::default`]).
pub fn auto_crop(
    image_data: &[u8],
    mode: CropMode,
    target: Option<ImageDimensions>,
) -> Result<(Vec<u8>, ImageDimensions), MediaError> {
    // Refuse a degenerate target before decoding untrusted bytes:
    // the bound is known without touching the image.
    validate_crop_target(mode, target)?;

    let img = crate::pipeline::decode_within_limits(
        image_data,
        &crate::pipeline::MediaLimits::default(),
    )?;

    let cropped = auto_crop_img(img, mode, target)?;
    let (cw, ch) = (cropped.width(), cropped.height());
    let rgb = cropped.to_rgb8();
    let mut out = Vec::new();
    rgb.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .map_err(|e| MediaError::InvalidImage(format!("encode: {e}")))?;

    Ok((out, ImageDimensions::new(cw, ch)))
}

/// Crop an already-decoded image (M-2: lets the pipeline run a single
/// full decode instead of re-decoding per stage).
///
/// The result is the cropped frame as a `DynamicImage` — the caller
/// chooses the encoding. The zero-size guard and the mode handling are
/// identical to [`auto_crop`].
///
/// # Errors
///
/// [`MediaError::InvalidDimensions`] if the source or target is degenerate.
pub fn auto_crop_img(
    img: image::DynamicImage,
    mode: CropMode,
    target: Option<ImageDimensions>,
) -> Result<image::DynamicImage, MediaError> {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(MediaError::InvalidDimensions(
            "source image has zero size".into(),
        ));
    }

    // MED-B: the doc above promises InvalidDimensions for a degenerate TARGET
    // too, but only the SOURCE was checked — a zero-width target returned a
    // 0xN image (reproduced: Some(ImageDimensions::new(0, 100)) -> Ok 0x300).
    // The target only matters for the modes that use it. A missing target is
    // refused by the CenterCrop/Smart arms below, so those arms stay
    // reachable rather than dead behind this guard.
    validate_crop_target(mode, target)?;

    let cropped = match mode {
        CropMode::TrimBorders => trim_borders(&img, w, h),
        CropMode::CenterCrop => {
            let t = target.ok_or_else(|| {
                MediaError::InvalidDimensions("CenterCrop/Smart require a target".into())
            })?;
            center_crop(&img, w, h, t, 0.5)
        }
        CropMode::Smart => {
            let t = target.ok_or_else(|| {
                MediaError::InvalidDimensions("CenterCrop/Smart require a target".into())
            })?;
            // Bias the crop window upward (0.35 of the source height above
            // the window, not 0.5) to keep the subject — typically near the
            // top for product photos — in frame.
            center_crop(&img, w, h, t, 0.35)
        }
    };

    Ok(cropped)
}

/// Refuse a degenerate target for the modes that use one. Shared
/// by the byte-level entry point (which validates before decoding)
/// and [`auto_crop_img`]. A missing target is refused by the
/// CenterCrop/Smart arms, and TrimBorders ignores the target.
fn validate_crop_target(mode: CropMode, target: Option<ImageDimensions>) -> Result<(), MediaError> {
    if matches!(mode, CropMode::CenterCrop | CropMode::Smart)
        && let Some(t) = target
        && (t.width == 0 || t.height == 0)
    {
        return Err(MediaError::InvalidDimensions(
            "crop target dimensions must be positive".into(),
        ));
    }
    Ok(())
}

/// Crop `img` to the target aspect ratio centred at `vertical_bias`
/// (0.0 = top, 1.0 = bottom) of the remaining source height.
fn center_crop(
    img: &image::DynamicImage,
    w: u32,
    h: u32,
    target: ImageDimensions,
    vertical_bias: f32,
) -> image::DynamicImage {
    // Target aspect ratio (w/h). Callers refuse a zero target side
    // before reaching here, so the division cannot divide by zero.
    let target_ratio = target.width as f32 / target.height as f32;
    let source_ratio = w as f32 / h as f32;

    // Compute the largest crop window with the target ratio that fits
    // the source.
    let (cw, ch) = if source_ratio > target_ratio {
        // Source is wider: crop the width.
        ((h as f32 * target_ratio).round() as u32, h)
    } else {
        // Source is taller (or equal): crop the height.
        (w, (w as f32 / target_ratio).round() as u32)
    };

    // An extreme target ratio rounds the short window side to 0
    // (u32::MAX:1 on a square source gave a 100x0 frame); saturate
    // each side into 1..=source so the crop is always a real frame.
    let cw = cw.clamp(1, w);
    let ch = ch.clamp(1, h);

    let x = (w.saturating_sub(cw)) / 2;
    // Vertical position = bias fraction of the slack.
    let slack = h.saturating_sub(ch);
    let y = ((slack as f32) * vertical_bias.clamp(0.0, 1.0)).round() as u32;

    img.crop_imm(
        x.min(w.saturating_sub(cw)),
        y.min(h.saturating_sub(ch)),
        cw,
        ch,
    )
}

/// Trim uniform borders by scanning from each edge for the corner colour.
///
/// The comparison is alpha-aware: it scans the RGBA frame, not an RGB
/// conversion. A pixel is background only when it equals the corner
/// pixel exactly, alpha included — an opaque edge sharing a
/// transparent corner's RGB is visible content, not border — or when
/// both it and the corner are fully transparent, since invisible
/// pixels have no colour and encoders leave arbitrary RGB under
/// alpha 0. For opaque sources this reduces to the old RGB comparison.
///
/// O-M56: Walks raw image byte buffers directly, avoiding repeated bounds-checked
/// `get_pixel` invocations, and short-circuits on solid-colour images.
fn trim_borders(img: &image::DynamicImage, w: u32, h: u32) -> image::DynamicImage {
    let rgba = img.to_rgba8();
    let raw = rgba.as_raw();
    if raw.len() < 4 || w == 0 || h == 0 {
        return img.clone();
    }
    let corner: [u8; 4] = [raw[0], raw[1], raw[2], raw[3]];
    let is_background =
        |pixel: &[u8]| pixel == corner.as_slice() || (corner[3] == 0 && pixel[3] == 0);
    let stride = (w as usize) * 4;

    // Scan top rows
    let mut top = 0u32;
    for row in 0..h {
        let offset = (row as usize) * stride;
        let row_bytes = &raw[offset..offset + stride];
        // `as_chunks` rather than `chunks_exact` (clippy 1.98's
        // chunks_exact_to_as_chunks): the row is exactly `w * 4` bytes, so the tail is
        // empty and the two spellings agree on every pixel. `.0` is the aligned part.
        if row_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| !is_background(pixel.as_slice()))
        {
            break;
        }
        top += 1;
    }

    // If all rows are the corner colour, image is solid; return without scanning remaining edges.
    if top >= h {
        return img.clone();
    }

    // Scan bottom rows
    let mut bottom = h;
    for row in (top..h).rev() {
        let offset = (row as usize) * stride;
        let row_bytes = &raw[offset..offset + stride];
        // `as_chunks` rather than `chunks_exact` (clippy 1.98's
        // chunks_exact_to_as_chunks): the row is exactly `w * 4` bytes, so the tail is
        // empty and the two spellings agree on every pixel. `.0` is the aligned part.
        if row_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| !is_background(pixel.as_slice()))
        {
            break;
        }
        bottom -= 1;
    }

    if bottom <= top {
        return img.clone();
    }

    // Scan left columns (only checking between row top and bottom)
    let mut left = 0u32;
    'left_scan: for col in 0..w {
        for row in top..bottom {
            let idx = (row as usize * w as usize + col as usize) * 4;
            if !is_background(&raw[idx..idx + 4]) {
                break 'left_scan;
            }
        }
        left += 1;
    }

    // Scan right columns (only checking between row top and bottom)
    let mut right = w;
    'right_scan: for col in (left..w).rev() {
        for row in top..bottom {
            let idx = (row as usize * w as usize + col as usize) * 4;
            if !is_background(&raw[idx..idx + 4]) {
                break 'right_scan;
            }
        }
        right -= 1;
    }

    // Guard against trimming everything (a solid-colour image).
    if top >= bottom || left >= right {
        return img.clone();
    }

    let cw = right - left;
    let ch = bottom - top;
    img.crop_imm(left, top, cw, ch)
}

#[cfg(test)]
#[path = "crop_tests.rs"]
mod tests;

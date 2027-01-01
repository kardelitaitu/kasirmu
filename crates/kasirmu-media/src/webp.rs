//! The product-image WebP pipeline (spec 0046b): magic-byte sniffing,
//! decode, resize to a 512 px longest edge, adaptive-quality lossy WebP
//! encoding, and the 16-hex content hash the stored file is named by.
//!
//! This is the pure, DB-free half of image ingest. It lived in
//! `kasirmu_bridge::products_images` until the bridge size ceiling
//! (policy E) forced the honest extraction: nothing here names a
//! session, a store, or a shell, so it belongs in the image crate.
//! The bridge keeps the ingest orchestration (bounded source read,
//! atomic content-addressed write, DB assignment) and re-exports
//! these helpers so its command bodies and tests name one surface.
//! Every refusal message is verbatim from the bridge original; the
//! bridge maps [`MediaError::InvalidImage`] back onto its own
//! `Invalid` variant, so the wire shape never moves.

use sha2::{Digest, Sha256};

use crate::MediaError;

/// Maximum decoded pixel dimensions (4096 squared).
pub const MAX_DIMENSION: u32 = 4096;

/// Target longest edge after resize.
const TARGET_DIMENSION: u32 = 512;

/// Quality tiers for adaptive WebP encoding.
const QUALITY_PRIMARY: f32 = 40.0;
const QUALITY_FALLBACK: f32 = 30.0;
const QUALITY_FLOOR: f32 = 24.0;

/// Size thresholds for adaptive quality (hard reject at 48 KB).
pub const SIZE_HARD_REJECT: usize = 48 * 1024;

/// First 64 bits of the SHA-256 digest, as 16 hex chars (about 1e-9
/// collision probability at 300k images).
const HASH16_CHARS: usize = 16;

/// Detect the image format from magic bytes. Returns the format name on
/// success; rejects everything that is not WebP, JPEG, or PNG.
///
/// # Errors
///
/// Returns the rejection reason when the header is too short or the magic
/// bytes name a format that is not accepted.
pub fn sniff_format(bytes: &[u8]) -> Result<&'static str, &'static str> {
    if bytes.len() < 12 {
        return Err("file too small to contain a valid image header");
    }
    // WebP: RIFF header + WEBP magic
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Ok("webp");
    }
    // JPEG: starts with FFD8FF
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("jpeg");
    }
    // PNG: starts with 89504E47
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return Ok("png");
    }
    Err("unsupported format: only WebP, JPEG, and PNG are accepted \
         (HEIC, AVIF, BMP, GIF, TIFF and others are rejected)")
}

/// A buffered, seekable image source: the two bounds
/// `image::ImageReader` needs, named so the dimension read can
/// take a trait object instead of a generic reader.
pub trait ImageReaderSource: std::io::BufRead + std::io::Seek {}

impl<T: std::io::BufRead + std::io::Seek> ImageReaderSource for T {}

/// Read the declared dimensions without decoding, refusing as
/// [`MediaError::InvalidImage`] when the format guess or the
/// dimension read faults.
///
/// The reader is a trait object so the format-guess fault is
/// reachable in tests through one shared body: production
/// reads from an in-memory cursor, whose reads cannot fault,
/// but the arm must still refuse as `InvalidImage` rather than
/// panic if the input source ever changes.
///
/// # Errors
///
/// Returns [`MediaError::InvalidImage`] naming the faulting
/// stage (`reading image format` or `reading image dimensions`).
pub fn read_image_dimensions(reader: &mut dyn ImageReaderSource) -> Result<(u32, u32), MediaError> {
    let reader = image::ImageReader::new(reader)
        .with_guessed_format()
        .map_err(|e| MediaError::InvalidImage(format!("reading image format: {e}")))?;
    reader
        .into_dimensions()
        .map_err(|e| MediaError::InvalidImage(format!("reading image dimensions: {e}")))
}

/// Transcode `input_bytes` to 512 px WebP at quality 40 with adaptive fallback.
///
/// Pipeline: decode, resize to 512 px longest edge, encode as lossy
/// WebP q40 (adaptive q40 to q30 to q24). Hard-rejects if the result
/// exceeds 48 KB. EXIF orientation handling is intentionally deferred
/// to P4 (the vast majority of POS product images are already correctly
/// oriented by the source device).
///
/// # Errors
///
/// Returns [`MediaError::InvalidImage`] for decompression-bomb dimensions,
/// undecodable bytes, encoder failures, or output still over the size cap
/// at the floor quality.
pub fn transcode_to_webp(input_bytes: &[u8]) -> Result<Vec<u8>, MediaError> {
    // Decompression-bomb dimension check before full decode
    let (width, height) = read_image_dimensions(&mut std::io::Cursor::new(input_bytes))?;

    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(MediaError::InvalidImage(format!(
            "image dimensions {width}×{height} exceed max {MAX_DIMENSION}"
        )));
    }

    // No separate pixel-count cap: width and height are each
    // bounded by MAX_DIMENSION above, so their product is already
    // bounded by MAX_DIMENSION squared.

    // Decode
    let img = image::load_from_memory(input_bytes)
        .map_err(|e| MediaError::InvalidImage(format!("decoding image: {e}")))?;

    // Resize to 512 px longest edge, preserving aspect ratio
    let (w, h) = (img.width(), img.height());
    let (new_w, new_h) = if w > h {
        (
            TARGET_DIMENSION,
            (h as u64 * TARGET_DIMENSION as u64 / w as u64).max(1) as u32,
        )
    } else {
        (
            (w as u64 * TARGET_DIMENSION as u64 / h as u64).max(1) as u32,
            TARGET_DIMENSION,
        )
    };
    let img = img.resize_exact(new_w, new_h, image::imageops::FilterType::Triangle);

    // The WebP encoder accepts only 8-bit RGB/RGBA. A grayscale,
    // gray+alpha or 16-bit source decodes to a variant it refuses
    // as "Unimplemented", which used to reject perfectly valid
    // product photos at ingest; convert those to RGBA8. RGB/RGBA
    // sources pass through untouched so their stored bytes (and
    // therefore their content hash) do not move.
    let img = match img {
        image::DynamicImage::ImageRgb8(_) | image::DynamicImage::ImageRgba8(_) => img,
        other => image::DynamicImage::ImageRgba8(other.to_rgba8()),
    };

    encode_webp_adaptive(&img)
}

/// Encode `img` as lossy WebP, stepping quality down
/// (q40, then q30, then q24) until the result fits the size cap.
///
/// Split from [`transcode_to_webp`] so the encoder-refusal arm is
/// reachable in tests: the transcode pipeline converts every
/// non-RGB/RGBA decode before encoding, so through the door the
/// encoder can never refuse, but the arm must still fault as
/// [`MediaError::InvalidImage`] rather than panic if a future colour
/// type slips past the conversion.
///
/// # Errors
///
/// Returns [`MediaError::InvalidImage`] when the encoder refuses the
/// colour type or the output is still over the size cap at the floor
/// quality.
pub fn encode_webp_adaptive(img: &image::DynamicImage) -> Result<Vec<u8>, MediaError> {
    let qualities = [QUALITY_PRIMARY, QUALITY_FALLBACK, QUALITY_FLOOR];
    for &quality in &qualities {
        let encoder = webp::Encoder::from_image(img)
            .map_err(|e| MediaError::InvalidImage(format!("creating webp encoder: {e}")))?;
        let encoded = encoder.encode(quality);
        let bytes = encoded.to_vec();

        if bytes.len() <= SIZE_HARD_REJECT {
            return Ok(bytes);
        }
    }

    Err(MediaError::InvalidImage(format!(
        "image exceeds {SIZE_HARD_REJECT} bytes even at quality {QUALITY_FLOOR} — \
         try a smaller or simpler image"
    )))
}

/// Compute the first 16 hex characters of the SHA-256 digest.
#[must_use]
pub fn sha256_hex16(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    hex::encode(&digest[..HASH16_CHARS / 2]) // 8 bytes to 16 hex chars
}

#[cfg(test)]
#[path = "webp_tests.rs"]
mod tests;

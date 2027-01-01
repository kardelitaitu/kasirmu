/*
last audited 25-07-26 by RSA-Agent (kasirmu-media slice A: pipeline deep read; M-1 FIXED 25-07-26)
crate: kasirmu-media | status: SAFE | lint: CLEAN
findings: M-1 FIXED — transform() now probes image dimensions header-only (ImageReader::into_dimensions, no pixel allocation) BEFORE any decode and enforces BOTH MediaLimits.max_side and max_pixels, closing the decompression-bomb gap (previously only max_input_bytes was checked). 2 new guard tests use shrunken limits so no large allocations happen in tests (26 tests pass). M-2 FIXED — transform() now decodes the source exactly ONCE into a DynamicImage and runs crop/compress/thumbnails on in-memory frames via the new auto_crop_img/compress_img/thumbnail_img stage variants (pre-fix: crop 1x, compress 1x, dims 1x, then 2x per preset, each stage re-encoded to JPEG and re-decoded by the next). Storage stub returns NotImplemented everywhere; promotion note: enforce key sanitization (no path separators/dotdot) when LocalStorage lands
next: none on M-1/M-2 (both FIXED, see findings — the previous `M-2 INFO` here contradicted the `M-2 FIXED` two lines up and read as pending work, corrected 2026-10-04). The one genuinely open item in this crate is the MediaStorage backend: every method returns NotImplemented until LocalStorage/ObjectStorage are implemented, and when they are the key must be sanitised (no path separators, no `..`) before it is joined to the root (MED-D) | perf: single decode per transform; storage layer not yet implemented
*/
//! Media pipeline orchestrator.
//!
//! The pipeline composes the media stages in the canonical order:
//!
//! ```text
//! ingest (decode + validate)
//!   → auto-crop (trim borders / centre-crop / smart)
//!   → thumbnail (per preset)
//!   → compress (format + quality)
//!   → store (MediaStorage trait)
//!   → DB metadata (media_assets / media_thumbnails rows)
//! ```
//!
//! **Order matters:** crop before resize before compress — never
//! compress-then-crop, which wastes quality on pixels that are discarded.
//!
//! The transform stages ([`crate::crop`], [`crate::thumbnail`],
//! [`crate::compress`]) are implemented. [`MediaPipeline::transform`]
//! composes them. [`MediaPipeline::process`] additionally persists the
//! variants through [`MediaStorage`] — still PLANNED (the storage
//! backends are stubs).

use crate::compress::Quality;
use crate::crop::CropMode;
use crate::storage::MediaStorage;
use crate::thumbnail::ThumbnailPreset;
use crate::{ImageDimensions, ImageFormat, MediaError};

/// Guardrails for image ingestion — protects against decompression bombs
/// and absurd dimensions.
#[derive(Debug, Clone, Copy)]
pub struct MediaLimits {
    /// Maximum decodable pixels (width × height). Default 40 MP.
    pub max_pixels: u64,
    /// Maximum file size in bytes before decoding. Default 20 MiB.
    pub max_input_bytes: u64,
    /// Maximum input side length in pixels, enforced from the header
    /// before decode. Default 8192.
    pub max_side: u32,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_pixels: 40_000_000,
            max_input_bytes: 20 * 1024 * 1024,
            max_side: 8192,
        }
    }
}

/// A single output variant produced by the pipeline.
#[derive(Debug, Clone)]
pub struct MediaVariant {
    /// Storage key (e.g. `products/abc/photo_thumb.jpg`).
    pub key: String,
    /// Image format.
    pub format: ImageFormat,
    /// Resulting dimensions.
    pub dimensions: ImageDimensions,
}

/// Orchestrates ingest → crop → thumbnail → compress → store.
///
/// **PLANNED:** [`Self::process`] returns [`MediaError::NotImplemented`]
/// until the stages are implemented. The API is fixed now so callers and
/// the DB layer can be written against it.
pub struct MediaPipeline<S: MediaStorage> {
    storage: S,
    limits: MediaLimits,
}

impl<S: MediaStorage> MediaPipeline<S> {
    /// Create a pipeline over `storage` with the default limits.
    pub fn new(storage: S) -> Self {
        Self {
            storage,
            limits: MediaLimits::default(),
        }
    }

    /// Create a pipeline with custom ingestion limits.
    pub fn with_limits(storage: S, limits: MediaLimits) -> Self {
        Self { storage, limits }
    }

    /// Access the storage backend.
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// The configured ingestion limits.
    pub fn limits(&self) -> &MediaLimits {
        &self.limits
    }

    /// Run the full transform pipeline on `input_bytes` without
    /// persisting: crop → thumbnail (per preset) → compress.
    ///
    /// Returns the processed variants (original + one per preset). The
    /// caller decides where to store the bytes.
    ///
    /// `crop_target` is the aspect-ratio box `CropMode::CenterCrop` and
    /// `CropMode::Smart` crop to. It is required for those modes and ignored by
    /// `CropMode::TrimBorders`. MED-A: this parameter used to be hard-coded
    /// `None` internally, so the two target-based modes always returned
    /// `InvalidDimensions` through the pipeline — only `TrimBorders` could ever
    /// run.
    ///
    /// # Errors
    ///
    /// [`MediaError::InvalidDimensions`] if the input exceeds the ingest
    /// guardrails, if a target-based `crop_mode` is used without a
    /// `crop_target`, or any stage error ([`MediaError::InvalidImage`]).
    #[allow(clippy::too_many_arguments)]
    pub fn transform(
        &self,
        file_name: &str,
        input_bytes: &[u8],
        crop_mode: CropMode,
        crop_target: Option<ImageDimensions>,
        target_format: ImageFormat,
        quality: Quality,
        presets: &[ThumbnailPreset],
    ) -> Result<Vec<MediaVariant>, MediaError> {
        // M-2 fix: decode the source exactly ONCE into a `DynamicImage`
        // and run every stage on in-memory frames — the pre-fix flow
        // re-encoded each stage to JPEG and re-decoded it in the next
        // (crop 1×, compress 1×, dims 1×, then 2× per preset), wasting
        // CPU and quantising the frame through repeated JPEG cycles.
        // The M-1 header-only probe inside `decode_within_limits` runs
        // first, so the full decode only happens on frames that already
        // passed the decompression-bomb guardrails.
        let img = decode_within_limits(input_bytes, &self.limits)?;

        // 1. Crop (normalise the frame first — cheap when no crop needed).
        // MED-A: thread the caller's crop target through instead of hard-coding
        // `None`, which made CenterCrop and Smart unreachable via the pipeline.
        let cropped = crate::crop::auto_crop_img(img, crop_mode, crop_target)?;
        let dims = ImageDimensions::new(cropped.width(), cropped.height());

        // 2. Original variant at the target format/quality.
        // PLANNED: the compressed bytes will be persisted with the variant
        // once the storage backends land; for now the encode itself is
        // exercised so encode errors surface here.
        let _original_bytes = crate::compress::compress_img(&cropped, target_format, quality)?;

        let mut variants = Vec::with_capacity(presets.len() + 1);
        variants.push(MediaVariant {
            key: file_name.to_owned(),
            format: target_format,
            dimensions: dims,
        });

        // 3. One thumbnail per preset.
        for preset in presets {
            let (thumb_img, thumb_dims) =
                crate::thumbnail::thumbnail_img(&cropped, preset.max_dimensions())?;
            // PLANNED: persist the compressed thumbnail bytes with the
            // variant once storage lands.
            let _thumb_bytes = crate::compress::compress_img(&thumb_img, target_format, quality)?;
            let suffix = preset_suffix(*preset);
            variants.push(MediaVariant {
                key: format!("{file_name}{suffix}"),
                format: target_format,
                dimensions: thumb_dims,
            });
        }

        Ok(variants)
    }

    /// Run the full pipeline on `input_bytes` and persist the variants
    /// through the storage backend.
    ///
    /// # STUB
    ///
    /// The transforms are real ([`Self::transform`]) and are applied;
    /// persistence is PLANNED — the storage backends are stubs, and the
    /// variant model does not yet carry the transformed bytes. Returns
    /// the same variants as [`Self::transform`].
    #[allow(clippy::too_many_arguments)]
    pub async fn process(
        &self,
        owner_key: &str,
        file_name: &str,
        input_bytes: &[u8],
        crop_mode: CropMode,
        crop_target: Option<ImageDimensions>,
        target_format: ImageFormat,
        quality: Quality,
        presets: &[ThumbnailPreset],
    ) -> Result<Vec<MediaVariant>, MediaError> {
        let _ = owner_key;
        let _ = self.storage();
        self.transform(
            file_name,
            input_bytes,
            crop_mode,
            crop_target,
            target_format,
            quality,
            presets,
        )
    }
}

/// Decode `bytes` only after the ingestion guardrails pass.
///
/// M-1: `max_input_bytes` alone left dimension bombs to the image
/// crate's default allocation cap, so a header-only probe
/// (`ImageReader::into_dimensions` reads no pixel data) enforces
/// `max_side` and `max_pixels` BEFORE any full decode allocates the
/// pixel buffer.
///
/// This is the single decode door for the crate: the pipeline passes
/// its configured limits and the byte-level transform entry points
/// ([`crate::thumbnail::generate_thumbnail`], [`crate::crop::auto_crop`],
/// [`crate::compress::compress`]) pass [`MediaLimits::default`], so no
/// public entry point decodes untrusted bytes unguarded. The EXIF
/// orientation tag is applied to the decoded frame, because the
/// re-encode in every stage strips the metadata that carries it.
///
/// # Errors
///
/// [`MediaError::InvalidDimensions`] if the input exceeds any limit,
/// or [`MediaError::InvalidImage`] if the format/dimensions cannot be
/// read, the image is truncated (a JPEG with no EOI marker — the
/// decoder would fill the missing scan grey instead of erroring),
/// non-whitespace payload trails the end of the image, or the decode
/// fails.
pub(crate) fn decode_within_limits(
    bytes: &[u8],
    limits: &MediaLimits,
) -> Result<image::DynamicImage, MediaError> {
    if bytes.len() as u64 > limits.max_input_bytes {
        return Err(MediaError::InvalidDimensions(format!(
            "input exceeds {} bytes",
            limits.max_input_bytes
        )));
    }
    let cursor = std::io::Cursor::new(bytes);
    let (width, height) = image::ImageReader::new(cursor)
        .with_guessed_format()
        .map_err(|e| MediaError::InvalidImage(format!("reading format: {e}")))?
        .into_dimensions()
        .map_err(|e| MediaError::InvalidImage(format!("reading dimensions: {e}")))?;
    if width > limits.max_side || height > limits.max_side {
        return Err(MediaError::InvalidDimensions(format!(
            "image dimensions {width}x{height} exceed max_side {}",
            limits.max_side
        )));
    }
    let pixels = width as u64 * height as u64;
    if pixels > limits.max_pixels {
        return Err(MediaError::InvalidDimensions(format!(
            "image has {pixels} pixels, exceeding max_pixels {}",
            limits.max_pixels
        )));
    }
    // After the limits (a header over the caps refuses as
    // InvalidDimensions even when the body is also truncated) and
    // before the decode allocates: no trailing payload, no grey
    // fill for a truncated scan.
    refuse_trailing_payload(bytes)?;
    // Decode through the decoder directly, not `load_from_memory`:
    // neither that nor `ImageReader::decode` applies the EXIF
    // orientation tag, and every stage re-encodes (stripping EXIF),
    // so ignoring the tag here would bake phone-camera portrait
    // photos in sideways permanently and report stored dimensions
    // instead of displayed ones. The guardrails above already bound
    // the frame before this allocation; rotation preserves the
    // pixel count and swaps the sides, so it cannot exceed them.
    // A corrupt orientation value reads as no transform in the
    // decoder, so metadata damage never refuses a valid image.
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::InvalidImage(format!("reading format: {e}")))?
        .into_decoder()
        .map_err(|e| MediaError::InvalidImage(format!("decode: {e}")))?;
    let orientation = {
        use image::ImageDecoder as _;
        decoder
            .orientation()
            .map_err(|e| MediaError::InvalidImage(format!("reading orientation: {e}")))?
    };
    let mut img = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| MediaError::InvalidImage(format!("decode: {e}")))?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Refuse bytes that do not end where the image ends.
///
/// Two silent-corruption shapes meet at this door. A truncated JPEG
/// is filled with grey by the decoder instead of erroring, so a
/// half-uploaded photo would be accepted and re-encoded with a grey
/// tail. And payload appended after a complete image (a polyglot —
/// PNG/ZIP, JPEG/ZIP) is silently stripped by the re-encode, so the
/// stored variant would not be the file that was ingested. Both are
/// refused by walking each format's own structure to the real end
/// of the image — JPEG marker segments (an EOI pair inside an APP1
/// EXIF thumbnail is segment data, not the end), PNG chunks to
/// IEND, the WebP RIFF size — rather than trusting the last bytes,
/// which a forged terminator at the end of the payload defeats.
/// Trailing ASCII whitespace padding some writers append is allowed.
/// A structure that never reaches its terminator is truncated or
/// malformed and refuses here with the same variant the decoder
/// would have produced. This catches real truncation, not a forged
/// terminator spliced into a cut scan — the decoder still fills
/// that grey.
///
/// Formats other than JPEG/PNG/WebP are not compiled into this
/// crate; the probe below refuses them, so they need no walk.
fn refuse_trailing_payload(bytes: &[u8]) -> Result<(), MediaError> {
    let (label, end) = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Jpeg) => ("JPEG", jpeg_image_end(bytes)),
        Ok(image::ImageFormat::Png) => ("PNG", png_image_end(bytes)),
        Ok(image::ImageFormat::WebP) => ("WebP", webp_image_end(bytes)),
        _ => return Ok(()),
    };
    match end {
        Some(end) if bytes[end..].iter().all(u8::is_ascii_whitespace) => Ok(()),
        Some(_) => Err(MediaError::InvalidImage(format!(
            "trailing payload after end of {label} image"
        ))),
        None => Err(MediaError::InvalidImage(format!(
            "truncated {label}: missing end-of-image marker"
        ))),
    }
}

/// Offset just past a JPEG's EOI marker, walking marker segments
/// and entropy-coded scans. `None` if the structure ends first.
fn jpeg_image_end(bytes: &[u8]) -> Option<usize> {
    // SOI is guaranteed by the format guess; start after it.
    let mut pos = 2usize;
    loop {
        // A marker is FF, optional FF padding, then a non-zero byte.
        if bytes.get(pos) != Some(&0xFF) {
            return None;
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *bytes.get(pos)?;
        pos += 1;
        match marker {
            // EOI: the image ends here.
            0xD9 => return Some(pos),
            // TEM and RSTn are standalone; RSTn belongs inside a
            // scan, but tolerating it here costs nothing.
            0x01 | 0xD0..=0xD7 => {}
            // Every other marker carries a length that includes its
            // own two bytes.
            _ => {
                let len = u16::from_be_bytes([*bytes.get(pos)?, *bytes.get(pos + 1)?]) as usize;
                if len < 2 {
                    return None;
                }
                let segment_end = pos.checked_add(len)?;
                if segment_end > bytes.len() {
                    return None;
                }
                pos = segment_end;
                if marker == 0xDA {
                    // SOS: entropy data follows until the next real
                    // marker. FF00 is a stuffed data FF and FFD0-D7
                    // are restart markers; anything else starts the
                    // next marker (progressive scans interleave
                    // table segments between SOS markers).
                    loop {
                        let ff = bytes[pos..].iter().position(|b| *b == 0xFF)? + pos;
                        match bytes.get(ff + 1) {
                            Some(0x00 | 0xD0..=0xD7) => pos = ff + 2,
                            Some(0xFF) => pos = ff + 1,
                            Some(_) => {
                                pos = ff;
                                break;
                            }
                            None => return None,
                        }
                    }
                }
            }
        }
    }
}

/// Offset just past a PNG's IEND chunk, walking chunk headers.
/// `None` if the chunks end before IEND.
fn png_image_end(bytes: &[u8]) -> Option<usize> {
    // Skip the 8-byte signature the format guess verified.
    let mut pos = 8usize;
    loop {
        let len = u32::from_be_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
        let kind = bytes.get(pos + 4..pos + 8)?;
        // Header (8) + data (len) + CRC (4), bounds-checked so a
        // header claiming more than the file holds is truncation,
        // not an overflow.
        let chunk_end = pos.checked_add(12)?.checked_add(len)?;
        if chunk_end > bytes.len() {
            return None;
        }
        pos = chunk_end;
        if kind == b"IEND" {
            return Some(pos);
        }
    }
}

/// Offset just past a WebP's RIFF chunk (plus its pad byte when
/// the declared size is odd). `None` if the file is shorter than
/// the RIFF header declares.
fn webp_image_end(bytes: &[u8]) -> Option<usize> {
    let riff_size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let end = 8usize.checked_add(riff_size)?;
    if end > bytes.len() {
        return None;
    }
    // RIFF chunks are word-aligned: an odd declared size carries
    // one pad byte the size does not count.
    if riff_size % 2 == 1 && bytes.get(end) == Some(&0) {
        return Some(end + 1);
    }
    Some(end)
}

/// Map a preset to its file-name suffix.
fn preset_suffix(preset: ThumbnailPreset) -> &'static str {
    match preset {
        ThumbnailPreset::Icon => "_icon",
        ThumbnailPreset::Small => "_small",
        ThumbnailPreset::Medium => "_medium",
        ThumbnailPreset::Large => "_large",
    }
}

/// Compute the SHA-256 content hash of `bytes` — used for dedup.
///
/// Functional today (no stub): hashing is pure and dependency-light, and
/// dedup logic can be written and tested against it immediately.
pub fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod tests;

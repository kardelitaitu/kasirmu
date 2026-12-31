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
/// read, a JPEG is truncated (no EOI marker — the decoder would fill
/// the missing scan grey instead of erroring), or the decode fails.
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
    // JPEG completeness: the decoder fills missing scan data with grey
    // instead of erroring, so a truncated upload (interrupted write or
    // transfer) would otherwise be accepted and re-encoded as a valid
    // image with a grey tail — silent corruption, where truncated
    // PNG/WebP refuse in their decoders. A complete JPEG ends with the
    // EOI marker (FF D9), allowing trailing ASCII whitespace padding
    // some writers append; anything else after the marker is trailing
    // payload the re-encode would silently strip, and a missing marker
    // is truncation. This catches real truncation, not a forged EOI
    // appended to a cut scan — the decoder still fills that grey.
    if matches!(image::guess_format(bytes), Ok(image::ImageFormat::Jpeg)) {
        let trimmed = match bytes.iter().rposition(|b| !b.is_ascii_whitespace()) {
            Some(last) => &bytes[..=last],
            None => bytes,
        };
        if !trimmed.ends_with(&[0xFF, 0xD9]) {
            return Err(MediaError::InvalidImage(
                "truncated JPEG: missing EOI marker".into(),
            ));
        }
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

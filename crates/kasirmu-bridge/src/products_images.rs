//! Product-image ingest command bodies (Wave A / S8) — the tauri-free half
//! of `apps/desktop-tauri/src/commands/products_images.rs`.
//!
//! [`set_image_scoped`](crate::products_images::set_image_scoped) is the full ingest pipeline: read the source file,
//! sniff magic bytes, validate size/dimension caps, decode, resize to 512 px
//! longest edge, encode as lossy WebP (adaptive q40 → q30 → q24 when over
//! the size cap), compute the SHA-256 content hash, atomically write
//! `{hash16}.webp` under the INJECTED media root, and assign the hash to the
//! product slot via `Store::set_product_image`. [`clear_image_scoped`](crate::products_images::clear_image_scoped) and
//! [`list_images_scoped`](crate::products_images::list_images_scoped) are the plain store writes/reads; the pure
//! pipeline helpers ([`sniff_format`](crate::products_images::sniff_format), [`transcode_to_webp`](crate::products_images::transcode_to_webp),
//! [`sha256_hex16`](crate::products_images::sha256_hex16)) are `pub` so the desktop shell's sibling test module
//! keeps its coverage.
//!
//! The read → sniff → transcode → hash → write half is factored out as
//! [`ingest_to_store`](crate::products_images::ingest_to_store), which performs no permission check and writes no
//! reference. `set_image_scoped` is the first consumer; `crate::avatars` is
//! the second. Anything that needs bytes in the content-addressed store
//! should call it rather than repeat the sequence.
//!
//! The filesystem root is injected, never resolved here: the shim passes the
//! app cache dir (`BridgeCtx::media_cache_dir`) as `image_root` and this
//! module appends `images/{hash16}.webp` — the exact layout the desktop
//! `resolve_image_path` seam produces. Gate order, store construction
//! (`Store::new`, cache-free — as the shell used) and every error message
//! are verbatim ports of the command body; the shim maps [`BridgeError`](crate::error::BridgeError)
//! back to `AppError` variant-for-variant so the wire shape never moves.

use std::path::Path;

use sha2::{Digest, Sha256};

use kasirmu_core::db::Store;
use kasirmu_core::permissions;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── Constants ──────────────────────────────────────────────────────────

/// Maximum raw input file size (5 MB).
const MAX_INPUT_BYTES: u64 = 5 * 1024 * 1024;

/// Maximum decoded pixel dimensions (4096²).
pub const MAX_DIMENSION: u32 = 4096;

/// Target longest edge after resize.
const TARGET_DIMENSION: u32 = 512;

/// Quality tiers for adaptive WebP encoding.
const QUALITY_PRIMARY: f32 = 40.0;
const QUALITY_FALLBACK: f32 = 30.0;
const QUALITY_FLOOR: f32 = 24.0;

/// Size thresholds for adaptive quality (hard reject at 48 KB).
pub const SIZE_HARD_REJECT: usize = 48 * 1024;

/// First 64 bits of the SHA-256 digest → 16 hex chars (≈1e-9 collision
/// probability at 300k images).
const HASH16_CHARS: usize = 16;

/// A product image assignment returned to the front-end. One shared
/// definition with the products domain (`crate::products::dto`) so the
/// Specta bindings name a single generated type instead of two mirrors
/// that could drift apart (the MoneyDto dedupe precedent).
pub use crate::products::ProductImageDto;

// ── Shared ingest pipeline ─────────────────────────────────────────────

/// The result of ingesting one source image into the content-addressed store.
#[derive(Debug, Clone)]
pub struct IngestedImage {
    /// First 16 hex chars of the SHA-256 digest of the transcoded WebP.
    pub hash16: String,
    /// Size of the transcoded WebP in bytes — the push-queue row's `size_bytes`.
    pub byte_len: usize,
}

/// Read `source_path`, transcode it to WebP, hash it, and atomically store it
/// at `{image_root}/images/{hash16}.webp`.
///
/// This is the DB-free half of the spec-0046b pipeline, shared by every
/// consumer that needs an image in the content-addressed store. It performs
/// no permission check and writes no reference: the caller owns both, because
/// only the caller knows which entity (a product slot, a user avatar) is being
/// pointed at the hash.
///
/// A content-addressed hit is a no-op write: if `{hash16}.webp` already exists
/// the bytes are assumed identical (same hash) and the file is left alone,
/// which is what makes two entities sharing one image cheap.
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for an empty path, a source that is
/// not a regular file (directory, FIFO, device — refused from metadata
/// before opening, since opening a FIFO blocks and reading a device
/// may never end), an unreadable file, an input over
/// `MAX_INPUT_BYTES` (5 MiB, a private const in this module; refused
/// from metadata and again by a bounded `take(cap + 1)` read, so an
/// oversize or growing file is never buffered whole), an
/// unsupported or corrupt format, or a
/// transcode that cannot reach the size cap; and [`BridgeError::Internal`] for
/// filesystem failures.
pub async fn ingest_to_store(
    source_path: &str,
    image_root: &Path,
) -> Result<IngestedImage, BridgeError> {
    if source_path.is_empty() {
        return Err(BridgeError::Invalid("source_path must not be empty".into()));
    }

    // Bounded read of a regular file only. Metadata first: opening a
    // FIFO blocks until a writer appears and reading a device such as
    // /dev/zero never ends, so non-regular sources are refused without
    // opening them, and an oversize file is refused without reading
    // it. The read itself is capped at MAX_INPUT_BYTES + 1 (the extra
    // byte is the proof of overflow) so a file that grows between the
    // metadata check and the read still cannot be buffered whole.
    let metadata = tokio::fs::metadata(source_path)
        .await
        .map_err(reading_source_error)?;
    validate_source_metadata(metadata.is_file(), metadata.len(), source_path)?;
    let file = tokio::fs::File::open(source_path)
        .await
        .map_err(reading_source_error)?;
    // Re-check the opened handle: the path could have been swapped
    // for a non-regular (or oversize) file between the metadata
    // check and the open, and the handle is the thing actually read.
    let opened = file.metadata().await;
    let mut file = file;
    let raw_bytes = read_opened_source(&mut file, opened, source_path).await?;

    // --- Sniff magic bytes (extension is ignored) ---
    let _input_format = sniff_format(&raw_bytes)
        .map_err(|e| BridgeError::Invalid(format!("unsupported or corrupt image format: {e}")))?;

    // --- Transcode & resize ---
    let webp_bytes = transcode_to_webp(&raw_bytes)?;

    // --- Hash ---
    let hash16 = sha256_hex16(&webp_bytes);

    // --- Atomic write to the injected media root ---
    let parent_dir = image_root.join("images");
    let store_path = parent_dir.join(format!("{hash16}.webp"));

    tokio::fs::create_dir_all(&parent_dir)
        .await
        .map_err(|e| BridgeError::Internal(format!("creating image store dir: {e}")))?;

    store_webp_bytes(
        &parent_dir,
        &store_path,
        &hash16,
        &webp_bytes,
        open_temp_file,
    )
    .await?;

    Ok(IngestedImage {
        hash16,
        byte_len: webp_bytes.len(),
    })
}

/// The one phrasing for a source read failure, whichever stage
/// (metadata, open, opened-handle metadata, bounded read) faulted.
fn reading_source_error(e: std::io::Error) -> BridgeError {
    BridgeError::Invalid(format!("reading source file: {e}"))
}

/// Re-validate the OPENED handle, then bounded-read it.
///
/// The path metadata check before the open cannot speak for the
/// handle actually read: the path could have been swapped for a
/// non-regular or oversize file between check and open, the
/// handle metadata read itself can fault, and the file can grow
/// or fault mid-read. Each refusal is the same `Invalid` the
/// pre-open gate raises, and no partial bytes reach the sniffer.
/// The reader is a trait object (and the metadata result a
/// value) so those race arms are reachable in tests through
/// ONE shared body: a real file cannot be made to swap, grow
/// past the cap, or fault its metadata on demand, and a
/// generic seam would monomorphise a copy per reader type,
/// leaving the production copy's arms uncovered.
async fn read_opened_source(
    reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send),
    opened: std::io::Result<std::fs::Metadata>,
    source_path: &str,
) -> Result<Vec<u8>, BridgeError> {
    let opened = opened.map_err(reading_source_error)?;
    validate_source_metadata(opened.is_file(), opened.len(), source_path)?;
    read_bounded_source(reader, opened.len()).await
}

/// Opens the unique temp file a new image is committed through.
///
/// A plain fn pointer, not a generic closure, so the production
/// opener and the test openers run ONE shared `store_webp_bytes`
/// body: a generic seam would monomorphise a copy per opener and
/// the production copy would keep the very refusal arms the
/// tests exist to pin.
type TempOpener = fn(
    &Path,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = std::io::Result<tokio::fs::File>> + Send>,
>;

/// The production temp opener: `create_new`, so a planted symlink
/// or debris at the temp path is never followed or truncated.
fn open_temp_file(
    temp_path: &Path,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<tokio::fs::File>> + Send>> {
    let temp_path = temp_path.to_owned();
    Box::pin(async move {
        tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .await
    })
}

/// Store `webp_bytes` at `store_path` unless a regular file is
/// already there (the dedupe hit).
///
/// An existing destination that is not itself a regular file (a
/// directory or a symlink squatting at `{hash16}.webp`) is NOT a
/// dedupe hit: the bytes are not stored there, so handing back
/// the hash would point every reference at a directory or
/// through a link to bytes stored elsewhere. `symlink_metadata`
/// judges the destination itself, never its target. Refuse
/// instead of claiming success. A commit failure (the temp
/// write, flush, sync or rename faulting after the destination
/// check passed) likewise refuses: the caller must never be
/// handed a hash for bytes that are not stored.
async fn store_webp_bytes(
    parent_dir: &Path,
    store_path: &Path,
    hash16: &str,
    webp_bytes: &[u8],
    open_temp: TempOpener,
) -> Result<(), BridgeError> {
    match tokio::fs::symlink_metadata(store_path).await {
        Ok(existing) if existing.file_type().is_file() => Ok(()),
        Ok(_) => Err(BridgeError::Internal(format!(
            "image store destination is not a regular file: {}",
            store_path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A unique temp name per ingest, created with
            // `create_new`: the predictable `.{hash16}.tmp` opened
            // with File::create followed a planted symlink and
            // overwrote its target, and concurrent ingests of one
            // image shared (and renamed away) a single temp file.
            // A failed create removes nothing — this ingest did
            // not create whatever is already at the path.
            static TEMP_COUNTER: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let temp_path = parent_dir.join(format!(
                ".{hash16}.{}.{}.tmp",
                std::process::id(),
                TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            let tmp = match open_temp(&temp_path).await {
                Ok(tmp) => tmp,
                Err(e) => {
                    return Err(BridgeError::Internal(format!("creating temp file: {e}")));
                }
            };
            commit_temp_image(Box::new(tmp), &temp_path, store_path, webp_bytes).await
        }
        Err(e) => Err(BridgeError::Internal(format!(
            "checking image store destination: {e}"
        ))),
    }
}

/// The source gate, applied to the path metadata before opening and
/// again to the opened handle: only a regular file at or under the
/// input cap may be read. Extracted as a pure decision because the
/// post-open application is a race arm (the path swapped between
/// check and open) that no deterministic filesystem fixture can
/// reach — the decision itself is what must be pinned.
fn validate_source_metadata(is_file: bool, len: u64, source_path: &str) -> Result<(), BridgeError> {
    if !is_file {
        return Err(BridgeError::Invalid(format!(
            "source file is not a regular file: {source_path}"
        )));
    }
    if len > MAX_INPUT_BYTES {
        return Err(BridgeError::Invalid(format!(
            "input exceeds {MAX_INPUT_BYTES} bytes (got {len})"
        )));
    }
    Ok(())
}

/// Read at most the input cap (plus the one proof byte) from
/// `reader`, refusing a source that grew past the cap after its
/// metadata was checked. The reader is a trait object so the
/// grown-file and read-fault arms are reachable in tests
/// through one shared body: both are races against a real
/// file, and the cap is a memory-safety invariant that must
/// not rest on the metadata check alone.
async fn read_bounded_source(
    reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send),
    declared_len: u64,
) -> Result<Vec<u8>, BridgeError> {
    let mut raw_bytes = Vec::with_capacity(declared_len.min(MAX_INPUT_BYTES) as usize);
    let mut limited = tokio::io::AsyncReadExt::take(reader, MAX_INPUT_BYTES + 1);
    tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut raw_bytes)
        .await
        .map_err(reading_source_error)?;
    if raw_bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(BridgeError::Invalid(format!(
            "input exceeds {} bytes (got {})",
            MAX_INPUT_BYTES,
            raw_bytes.len()
        )));
    }
    Ok(raw_bytes)
}

/// The temp sink a new image is committed through: an async
/// writer whose sync step consumes it, so the handle is
/// dropped before the rename.
///
/// A trait object, not a generic writer plus sync closure, so
/// production and the scripted test writers run ONE shared
/// `commit_temp_image` body: a generic seam monomorphises a
/// copy per writer, and each copy keeps the stage arms the
/// other writers drive.
trait TempSink: tokio::io::AsyncWrite + Unpin + Send {
    /// Flush the sink to durable storage, consuming it.
    fn sync_boxed(
        self: Box<Self>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>>;
}

impl TempSink for tokio::fs::File {
    fn sync_boxed(
        self: Box<Self>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>> {
        Box::pin(async move { self.sync_all().await })
    }
}

/// Write `webp_bytes` to the temp sink, flush and sync it, then
/// rename it onto `store_path`; any stage failure removes the temp
/// file and faults as `Internal` naming the stage, so a refused
/// ingest never strands debris or claims the image is stored.
///
/// Each stage failure is reachable in tests with a scripted
/// sink: a real file cannot be made to fail flush or sync on
/// demand. Production passes the `create_new` temp `File`,
/// whose sync is `sync_all` — flush plus sync before the
/// rename, because dropping the handle alone left a
/// renamed-but-empty store file under CI load.
async fn commit_temp_image(
    mut tmp: Box<dyn TempSink>,
    temp_path: &Path,
    store_path: &Path,
    webp_bytes: &[u8],
) -> Result<(), BridgeError> {
    if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut tmp, webp_bytes).await {
        drop(tmp);
        let _ = tokio::fs::remove_file(temp_path).await;
        return Err(BridgeError::Internal(format!("writing temp file: {e}")));
    }
    if let Err(e) = tokio::io::AsyncWriteExt::flush(&mut tmp).await {
        drop(tmp);
        let _ = tokio::fs::remove_file(temp_path).await;
        return Err(BridgeError::Internal(format!("flushing temp file: {e}")));
    }
    if let Err(e) = tmp.sync_boxed().await {
        let _ = tokio::fs::remove_file(temp_path).await;
        return Err(BridgeError::Internal(format!("syncing temp file: {e}")));
    }
    if let Err(e) = tokio::fs::rename(temp_path, store_path).await {
        let _ = tokio::fs::remove_file(temp_path).await;
        return Err(BridgeError::Internal(format!("renaming image file: {e}")));
    }
    Ok(())
}

// ── Command body: set image ────────────────────────────────────────────

/// Assign the image at `source_path` to `product_id` at `slot` (1..=5).
///
/// `image_root` is the INJECTED media root (the shell's resolved app cache
/// dir); the transcoded file lands at `image_root/images/{hash16}.webp`.
///
/// Gate order mirrors the command body: resolve the session, enforce
/// `products:update` scope-aware against the global identity DB, then
/// validate, transcode, write and assign. Returns the 16-hex-char content
/// hash of the transcoded image.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `products:update`,
/// [`BridgeError::Invalid`] for bad slots/paths/formats/oversized input,
/// and [`BridgeError::Internal`] for filesystem or store failures.
pub async fn set_image_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    product_id: &str,
    slot: i32,
    source_path: &str,
    image_root: &Path,
) -> Result<String, BridgeError> {
    // Resolve session + permission
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PRODUCTS_UPDATE)
        .await?;

    // Validate slot
    if !(1..=5).contains(&slot) {
        return Err(BridgeError::Invalid(format!(
            "slot must be between 1 and 5, got {slot}"
        )));
    }

    // Read, transcode, hash and store the image. The DB-free half lives in
    // `ingest_to_store` so the avatar command shares the exact same pipeline
    // rather than a copy of it.
    let ingested = ingest_to_store(source_path, image_root).await?;
    let hash16 = ingested.hash16;

    // --- DB assignment ---
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    // Enqueue for the cloud push scheduler (spec 0046b §3.6) BEFORE
    // the assignment: the bytes are already transcoded +
    // content-hashed, and only the pending-upload bookkeeping
    // happens here — the network leg never blocks the editor. The
    // order is the invariant: an assignment without its queue row
    // would never sync to the cloud, while a queue row whose
    // assignment then refuses is one wasted upload of a
    // content-addressed blob. The two writes cannot share one
    // transaction (the core assignment opens its own), so the
    // fallible bookkeeping goes first, as with the tax-rate
    // pre-validation on the product doors.
    store.enqueue_image_push(&hash16, ingested.byte_len as i64)?;
    store.set_product_image(product_id, slot, &hash16)?;

    tracing::info!(product_id, slot, hash = %hash16, "product image set");
    Ok(hash16)
}

// ── Command body: clear image ──────────────────────────────────────────

/// Remove the image at `slot` for `product_id`.
///
/// Only the DB assignment is removed; the file on disk is left for the GC
/// sweep (P4) since content-addressed dedup means the same file may be
/// referenced by other products.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `products:update`, and
/// [`BridgeError::Core`]/[`BridgeError::Internal`] on store failures.
pub async fn clear_image_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    product_id: &str,
    slot: i32,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PRODUCTS_UPDATE)
        .await?;

    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.clear_product_image(product_id, slot)?;

    tracing::info!(product_id, slot, "product image cleared");
    Ok(())
}

// ── Command body: list images ──────────────────────────────────────────

/// List the image assignments for a product (slots 1..=5), ordered by slot.
///
/// The editor flow calls this on open to show the primary + alternatives.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `products:read`, and
/// [`BridgeError::Core`]/[`BridgeError::Internal`] on store failures.
pub async fn list_images_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    product_id: &str,
) -> Result<Vec<ProductImageDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PRODUCTS_READ)
        .await?;

    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let images = store.list_product_images(product_id)?;
    Ok(images
        .into_iter()
        .map(|img| ProductImageDto {
            slot: img.slot,
            hash: img.hash,
            position: img.position,
        })
        .collect())
}

// ── Image pipeline helpers ─────────────────────────────────────────────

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
trait ImageReaderSource: std::io::BufRead + std::io::Seek {}

impl<T: std::io::BufRead + std::io::Seek> ImageReaderSource for T {}

/// Read the declared dimensions without decoding, refusing as
/// `Invalid` when the format guess or the dimension read faults.
///
/// The reader is a trait object so the format-guess fault is
/// reachable in tests through one shared body: production
/// reads from an in-memory cursor, whose reads cannot fault,
/// but the arm must still refuse as `Invalid` rather than
/// panic if the input source ever changes.
fn read_image_dimensions(reader: &mut dyn ImageReaderSource) -> Result<(u32, u32), BridgeError> {
    let reader = image::ImageReader::new(reader)
        .with_guessed_format()
        .map_err(|e| BridgeError::Invalid(format!("reading image format: {e}")))?;
    reader
        .into_dimensions()
        .map_err(|e| BridgeError::Invalid(format!("reading image dimensions: {e}")))
}

/// Transcode `input_bytes` to 512 px WebP at quality 40 with adaptive fallback.
///
/// Pipeline: decode → resize to 512 px longest edge → encode as lossy
/// WebP q40 (adaptive q40→q30→q24). Hard-rejects if the result exceeds
/// 48 KB. EXIF orientation handling is intentionally deferred to P4
/// (the vast majority of POS product images are already correctly
/// oriented by the source device).
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for decompression-bomb dimensions,
/// undecodable bytes, encoder failures, or output still over the size cap
/// at the floor quality.
pub fn transcode_to_webp(input_bytes: &[u8]) -> Result<Vec<u8>, BridgeError> {
    // Decompression-bomb dimension check before full decode
    let (width, height) = read_image_dimensions(&mut std::io::Cursor::new(input_bytes))?;

    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(BridgeError::Invalid(format!(
            "image dimensions {width}×{height} exceed max {MAX_DIMENSION}"
        )));
    }

    // No separate pixel-count cap: width and height are each
    // bounded by MAX_DIMENSION above, so their product is already
    // bounded by MAX_DIMENSION².

    // Decode
    let img = image::load_from_memory(input_bytes)
        .map_err(|e| BridgeError::Invalid(format!("decoding image: {e}")))?;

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
/// (q40 → q30 → q24) until the result fits the size cap.
///
/// Split from [`transcode_to_webp`] so the encoder-refusal arm is
/// reachable in tests: the transcode pipeline converts every
/// non-RGB/RGBA decode before encoding, so through the door the
/// encoder can never refuse — but the arm must still fault as
/// `Invalid` rather than panic if a future colour type slips past
/// the conversion.
fn encode_webp_adaptive(img: &image::DynamicImage) -> Result<Vec<u8>, BridgeError> {
    let qualities = [QUALITY_PRIMARY, QUALITY_FALLBACK, QUALITY_FLOOR];
    for &quality in &qualities {
        let encoder = webp::Encoder::from_image(img)
            .map_err(|e| BridgeError::Invalid(format!("creating webp encoder: {e}")))?;
        let encoded = encoder.encode(quality);
        let bytes = encoded.to_vec();

        if bytes.len() <= SIZE_HARD_REJECT {
            return Ok(bytes);
        }
    }

    Err(BridgeError::Invalid(format!(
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
    hex::encode(&digest[..HASH16_CHARS / 2]) // 8 bytes → 16 hex chars
}

#[cfg(test)]
#[path = "products_images_tests.rs"]
mod products_images_tests;

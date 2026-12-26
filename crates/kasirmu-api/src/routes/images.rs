//! Image byte-store endpoints (spec 0046b §3.4, §3.7).
//!
//! The cloud serves content-addressed WebP images from the `OZ_IMAGE_DIR`
//! volume. Immutable content addressing: the sha-256 of the transcoded
//! bytes is simultaneously the filename (`{hash16}.webp`), the ETag, the
//! DB value, and the cache key. No invalidation logic exists anywhere.
//!
//! - `PUT /api/v1/images` — single upload (≤32 KB, ≤512×512 declared
//!   canvas), magic-bytes + dimension-header + sha-256 re-verification,
//!   atomic temp+rename on the same volume.
//! - `GET /api/v1/images/{hash16}` — tenant JWT + `image_refs` existence
//!   check, immutable `Cache-Control`, strict hash grammar, 404 unknown.
//! - `POST /api/v1/images:batch` — up to 16 images / 512 KB in one request,
//!   length-prefixed binary frames, per-hash `stored|duplicate|rejected`.
//! - `GET /api/v1/images:pack?hashes=...` — up to 64 files / 2 MB for cold
//!   start (length-prefixed frames).
//!
//! # Backend
//!
//! Every read and write of the `image_refs` spine goes through the backend
//! the deployment actually uses: `AppState::pg` when it is set (the cloud
//! server), the local `kasirmu_core::Store` otherwise. The SQLite handle in a
//! Postgres deployment is an empty in-memory fixture, so reading it answered
//! `404` for every stored image and left the GC nothing to sweep (M8). The
//! dispatch is the four `spine_*` helpers below, and nothing in these
//! handlers touches `state.db` directly.
//!
//! # Auth model
//!
//! PUT endpoints accept any valid tenant JWT (the tablet image-push
//! scheduler uploads with a sync/JWT token, not an admin key — so these
//! are intentionally NOT operator/admin-gated). The quota does not weaken
//! that: an upload is still only accepted from a caller entitled to the
//! tenant whose spine it charges, and a fetch still requires an active
//! `image_refs` row for the CALLER's tenant.
//!
//! # Quota
//!
//! `PUT /api/v1/images` charges the tenant's live bytes (the same
//! `SUM(bytes) WHERE refcount > 0` accounting `image_bytes_used` uses) and
//! refuses an upload that would cross `OZ_IMAGE_QUOTA_BYTES` — default
//! 256 MiB, see [`DEFAULT_IMAGE_QUOTA_BYTES`] — with a typed `413` naming the
//! cap, BEFORE any byte is written. The batch endpoint reports the refused
//! frame as `rejected` (its documented `stored|duplicate|rejected`
//! vocabulary) and logs the refusal; a client that wants the typed error
//! uses the single upload.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::path::{Path as FsPath, PathBuf};
use std::sync::OnceLock;

use kasirmu_core::db::Store;

use crate::AppState;
use crate::auth::ApiTokenClaims;

/// Maximum size of a single uploaded image (spec 0046b §3.4: 32 KB).
pub const MAX_IMAGE_BYTES: usize = 32 * 1024;
/// Maximum declared width/height of an uploaded image, in pixels.
/// The ceiling and the header parser that enforces it live in
/// `kasirmu_core::webp`, shared with the tablet download cache so the
/// cloud door and the tablet door can never drift apart.
pub use kasirmu_core::webp::MAX_IMAGE_DIMENSION;
/// Batch limits (spec 0046b §3.6): 16 images / 512 KB per request.
pub const BATCH_MAX_IMAGES: usize = 16;
/// Batch byte cap (spec 0046b §3.6).
pub const BATCH_MAX_BYTES: usize = 512 * 1024;
/// Pack limits (spec 0046b §3.7): 64 files / 2 MB.
pub const PACK_MAX_FILES: usize = 64;
/// Pack byte cap (spec 0046b §3.7).
pub const PACK_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Missing-set candidate cap: one request may ask about at most this
/// many hashes. Matches the image-push scheduler's largest batch knob
/// (`OZ_IMG_PUSH_BATCH` max), so a legitimate client never trips it,
/// while an unbounded `?hashes=` list cannot turn one request into an
/// unbounded set-difference query and response.
pub const MISSING_MAX_HASHES: usize = 1024;
// ── Per-tenant storage quota ───────────────────────────────────────────

/// Environment variable that overrides [`DEFAULT_IMAGE_QUOTA_BYTES`].
pub const IMAGE_QUOTA_ENV_VAR: &str = "OZ_IMAGE_QUOTA_BYTES";

/// Default cap on the LIVE image bytes one tenant may hold: **256 MiB**.
///
/// The per-image caps above bound a single request, not a tenant: one
/// authenticated tenant could upload 32 KB images forever and fill the
/// volume. 256 MiB is ~8 000 full-size (32 KB) images — well above a real
/// catalogue's thumbnail set, and small enough that the number of tenants a
/// volume can hold is bounded. Override with `OZ_IMAGE_QUOTA_BYTES` (bytes).
pub const DEFAULT_IMAGE_QUOTA_BYTES: u64 = 256 * 1024 * 1024;

/// The process-wide quota, resolved exactly once.
static IMAGE_QUOTA_BYTES: OnceLock<u64> = OnceLock::new();

/// Parse an `OZ_IMAGE_QUOTA_BYTES` value into a byte cap.
///
/// - absent or blank → [`DEFAULT_IMAGE_QUOTA_BYTES`]
/// - a byte count → that count; `0` refuses EVERY upload (fail closed)
/// - anything else → the default, with a warning naming the bad value
///
/// Pure, so the mapping is testable without mutating process env (which
/// races parallel tests).
pub fn parse_image_quota(env: Option<&str>) -> u64 {
    let Some(raw) = env else {
        return DEFAULT_IMAGE_QUOTA_BYTES;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_IMAGE_QUOTA_BYTES;
    }
    match trimmed.parse::<u64>() {
        Ok(bytes) => bytes,
        Err(_) => {
            tracing::warn!(
                value = trimmed,
                default_bytes = DEFAULT_IMAGE_QUOTA_BYTES,
                "OZ_IMAGE_QUOTA_BYTES is not a byte count; using the default cap"
            );
            DEFAULT_IMAGE_QUOTA_BYTES
        }
    }
}

/// Resolve the quota from `OZ_IMAGE_QUOTA_BYTES` (see [`parse_image_quota`]).
pub fn image_quota_from_env() -> u64 {
    parse_image_quota(std::env::var(IMAGE_QUOTA_ENV_VAR).ok().as_deref())
}

/// The process-wide quota, read once and cached for the life of the process.
///
/// "Once" is the point: a per-request `std::env::var` would let a mid-flight
/// env change move the cap under a running upload. The cloud server calls
/// [`init_image_quota_from_env`] at boot, next to the GC loop it starts, so
/// its value is fixed before the first request; any other mount resolves the
/// cap on first upload instead — still once per process.
pub fn image_quota_bytes() -> u64 {
    *IMAGE_QUOTA_BYTES.get_or_init(image_quota_from_env)
}

/// Resolve the quota from the environment NOW (startup) and return it.
///
/// Idempotent: later calls return the value the first one fixed, so a second
/// startup path can never move the cap after the fact.
pub fn init_image_quota_from_env() -> u64 {
    image_quota_bytes()
}

// ── Hash helpers ───────────────────────────────────────────────────────

/// Compute the 16-hex-char content hash (first 16 hex chars of sha-256).
pub fn sha256_hex16(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    hex::encode(&digest[..8])
}

/// Validate a 16-char lowercase hex content hash (strict grammar — also
/// kills directory traversal in the path segment). Delegates to the
/// shared core grammar so the cloud door and the core setters can never
/// drift apart.
pub fn is_valid_hash16(s: &str) -> bool {
    kasirmu_core::db::Hash16::is_valid(s)
}

/// Whether `data` is a WebP whose declared canvas fits the
/// product-image ceiling. Delegates to the shared core parser
/// (`kasirmu_core::webp`), which the tablet download cache also
/// applies before caching — fail-closed on malformed, truncated, or
/// animated headers, never waved through on magic alone.
use kasirmu_core::webp::is_bounded_webp;
#[cfg(test)]
use kasirmu_core::webp::is_webp_magic;

/// End offset of a length-prefixed frame starting at `offset`, or
/// `None` when the frame would run past `body_len` — including the
/// overflow case: a `u32::MAX` length prefix makes `offset + frame_len`
/// wrap on 32-bit targets (and panic in debug builds), so the addition
/// is checked, never plain.
fn frame_end(offset: usize, frame_len: usize, body_len: usize) -> Option<usize> {
    offset.checked_add(frame_len).filter(|&end| end <= body_len)
}

// ── File helpers ───────────────────────────────────────────────────────

/// Path of the stored file for `hash16`.
fn image_path(image_dir: &FsPath, hash16: &str) -> PathBuf {
    image_dir.join(format!("{hash16}.webp"))
}

/// Read a stored image for serving, refusing anything the upload doors
/// would refuse today.
///
/// The volume may hold legacy files planted before the dimension gate
/// (or by a hand-copy): serving them redistributes a decompression
/// bomb to every tablet decoder that asks. The read is bounded at
/// [`MAX_IMAGE_BYTES`] + 1 (a larger file is refused without being
/// allocated whole), the declared canvas must fit
/// [`MAX_IMAGE_DIMENSION`], and the bytes must hash to the name they
/// are served under — a mismatched file is not the image the spine
/// row describes. `None` is the uniform not-found answer; the caller
/// logs the refusal.
async fn read_servable_image(image_dir: &FsPath, hash16: &str) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let path = image_path(image_dir, hash16);
    let file = tokio::fs::File::open(&path).await.ok()?;
    let mut bytes = Vec::new();
    file.take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() > MAX_IMAGE_BYTES || !is_bounded_webp(&bytes) || sha256_hex16(&bytes) != hash16 {
        tracing::warn!(
            hash = %hash16,
            bytes = bytes.len(),
            "image serve refused: legacy file fails size/dimension/hash gate"
        );
        return None;
    }
    Some(bytes)
}

/// Outcome of one [`audit_image_volume`] sweep.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImageVolumeAudit {
    /// `{hash16}.webp` files examined.
    pub scanned: usize,
    /// Files passing the size/dimension/hash gate.
    pub ok: usize,
    /// Hashes refused by the gate, in directory order.
    pub refused: Vec<String>,
    /// Refused files renamed to `{hash}.webp.quarantine` (0 in report mode).
    pub quarantined: usize,
}

/// Sweep the image volume for legacy files the serve gate now refuses.
///
/// Report mode (`quarantine = false`) only counts and names them — the
/// cloud GC cycle runs it hourly so a poisoned legacy file is visible
/// in logs before an operator acts. Quarantine mode renames each
/// refused file to `{hash}.webp.quarantine` (never deletes: the bytes
/// may be the only copy, and the spine row still names the hash, so a
/// re-push of a corrected image restores service). Non-image files
/// and already-quarantined files are ignored. Reads are bounded at
/// [`MAX_IMAGE_BYTES`] + 1 per file.
pub fn audit_image_volume(image_dir: &FsPath, quarantine: bool) -> ImageVolumeAudit {
    let mut audit = ImageVolumeAudit::default();
    let Ok(entries) = std::fs::read_dir(image_dir) else {
        return audit;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(hash) = name.strip_suffix(".webp") else {
            continue;
        };
        if !is_valid_hash16(hash) {
            continue;
        }
        audit.scanned += 1;
        let servable = std::fs::File::open(entry.path())
            .and_then(|file| {
                use std::io::Read;
                let mut bytes = Vec::new();
                file.take((MAX_IMAGE_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)?;
                Ok(bytes)
            })
            .is_ok_and(|bytes| {
                bytes.len() <= MAX_IMAGE_BYTES
                    && is_bounded_webp(&bytes)
                    && sha256_hex16(&bytes) == hash
            });
        if servable {
            audit.ok += 1;
            continue;
        }
        audit.refused.push(hash.to_owned());
        if quarantine {
            let target = image_dir.join(format!("{hash}.webp.quarantine"));
            if std::fs::rename(entry.path(), &target).is_ok() {
                audit.quarantined += 1;
            }
        }
    }
    audit
}

/// Atomically write `bytes` to `image_dir/{hash16}.webp` via temp+rename
/// on the same volume. Returns `true` when the file already existed
/// (duplicate upload).
///
/// **Async on purpose (debt O-H13).** Every filesystem call here used to be the
/// blocking `std::fs` form, called from `process_image`, which is an `async fn`
/// driven by the axum runtime. A blocking write parks the worker thread for the
/// whole disk I/O, so one slow or contended volume stalls every other request
/// multiplexed onto that thread — and the image path is where that bites, because
/// it writes on every upload. `tokio::fs` moves the syscall to the blocking pool.
///
/// `try_exists` rather than `exists`: the blocking `Path::exists` swallows the
/// error and reports `false`, which would turn a permission fault into a second
/// write attempt against a path we cannot actually see. `try_exists` propagates
/// it, so a real fault still reaches the caller's `Err(_) => Rejected` arm
/// instead of being quietly retried.
async fn store_image_atomic(
    image_dir: &FsPath,
    hash16: &str,
    bytes: &[u8],
) -> std::io::Result<bool> {
    let final_path = image_path(image_dir, hash16);
    if tokio::fs::try_exists(&final_path).await? {
        return Ok(true); // duplicate — content-addressed identity
    }
    let tmp_path = image_dir.join(format!(".{hash16}.{}.tmp", std::process::id()));
    tokio::fs::write(&tmp_path, bytes).await?;
    match tokio::fs::rename(&tmp_path, &final_path).await {
        Ok(()) => Ok(false),
        Err(_) => {
            // A concurrent writer may have won the rename — the file now
            // exists; treat as a duplicate (idempotent success).
            let _ = tokio::fs::remove_file(&tmp_path).await;
            if tokio::fs::try_exists(&final_path).await? {
                Ok(true)
            } else {
                Err(std::io::Error::other("atomic rename failed"))
            }
        }
    }
}

// ── Shared per-image processing ────────────────────────────────────────

/// Outcome of processing one uploaded image.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ImageOutcome {
    Stored(String),
    Duplicate(String),
    Rejected,
    /// The body was storable but would push the tenant past the cap, so
    /// nothing was written and no refcount moved.
    QuotaExceeded {
        /// The tenant's live image bytes at decision time.
        used: u64,
        /// The cap those bytes were compared against.
        quota: u64,
    },
    StorageError(String),
}

// ── Backend dispatch (SQLite ⇄ Postgres) ───────────────────────────────
//
// The image spine is the only record of which hashes a tenant may fetch, so
// it has to be read from the backend that actually owns the rows. In a
// Postgres deployment `state.db` is an empty in-memory SQLite fixture:
// reading it answered 404 for every stored image and left the GC with
// nothing to sweep (M8). These helpers are the single dispatch point —
// `Some(pool)` → `crate::pg`, `None` → the local `Store` — and no handler
// below locks `state.db` itself any more.

/// Whether the deployment's backend records an ACTIVE reference for
/// `(tenant_id, hash)`.
async fn spine_ref_exists(state: &AppState, tenant_id: &str, hash: &str) -> Result<bool, String> {
    if let Some(pool) = &state.pg {
        return crate::pg::image_ref_exists(pool, tenant_id, hash)
            .await
            .map_err(|e| e.to_string());
    }
    let db = state.db.lock().await;
    Store::new(&db)
        .image_ref_exists(tenant_id, hash)
        .map_err(|e| e.to_string())
}

/// The tenant's live image bytes from the deployment's backend — the same
/// `SUM(bytes) WHERE refcount > 0` accounting on both sides.
async fn spine_bytes_used(state: &AppState, tenant_id: &str) -> Result<i64, String> {
    if let Some(pool) = &state.pg {
        return crate::pg::image_bytes_used(pool, tenant_id)
            .await
            .map_err(|e| e.to_string());
    }
    let db = state.db.lock().await;
    Store::new(&db)
        .image_bytes_used(tenant_id)
        .map_err(|e| e.to_string())
}

/// Increment the tenant's refcount for `hash` on the deployment's backend.
async fn spine_ref_image(
    state: &AppState,
    tenant_id: &str,
    hash: &str,
    bytes: i64,
) -> Result<(), String> {
    if let Some(pool) = &state.pg {
        return crate::pg::ref_image(pool, tenant_id, hash, bytes)
            .await
            .map_err(|e| e.to_string());
    }
    let db = state.db.lock().await;
    Store::new(&db)
        .ref_image(tenant_id, hash, bytes)
        .map_err(|e| e.to_string())
}

/// Which of `hashes` the tenant holds an ACTIVE reference for, in request
/// order — one batched lookup per backend, never one query per hash.
async fn spine_refs_present(
    state: &AppState,
    tenant_id: &str,
    hashes: &[&str],
) -> Result<Vec<bool>, String> {
    if let Some(pool) = &state.pg {
        return crate::pg::image_refs_present(pool, tenant_id, hashes)
            .await
            .map_err(|e| e.to_string());
    }
    let db = state.db.lock().await;
    Store::new(&db)
        .image_refs_present(tenant_id, hashes)
        .map_err(|e| e.to_string())
}

/// Validate + store one image body under an explicit byte cap.
///
/// The cap is a parameter rather than a read of [`image_quota_bytes`] so a test
/// can exercise the boundary without mutating process-global state; the
/// handlers resolve the process-wide value once and pass it in.
///
/// The quota is decided BEFORE any byte is written: a refused upload leaves
/// the volume and the spine exactly as it found them, which is what makes
/// "stored bytes unchanged" true rather than merely likely.
///
/// The refcount is always incremented — even on a duplicate upload (a no-op
/// that skips the refcount would let GC eat a file another product just
/// started referencing — spec 0046b §3.4 audit fix).
async fn process_image_with_quota(
    state: &AppState,
    claims: &ApiTokenClaims,
    bytes: &[u8],
    quota: u64,
) -> ImageOutcome {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return ImageOutcome::Rejected;
    }
    if !is_bounded_webp(bytes) {
        return ImageOutcome::Rejected;
    }
    let hash16 = sha256_hex16(bytes);
    let tenant_id = claims.tenant_id.as_deref().unwrap_or("default");

    // A re-upload of a hash this tenant already references is already counted
    // in `used` (same content ⇒ same `bytes` row), so charging it again would
    // refuse an idempotent re-push. Everything else must fit: used + incoming
    // ≤ quota. Fail CLOSED when the spine cannot answer — an unreadable usage
    // figure must not read as "0 bytes used".
    match spine_ref_exists(state, tenant_id, &hash16).await {
        Ok(true) => {}
        Ok(false) => match spine_bytes_used(state, tenant_id).await {
            Ok(used) => {
                // A negative sum can only come from hand-edited rows; clamp it
                // rather than let it wrap through `as u64`.
                let used = used.max(0) as u64;
                let incoming = bytes.len() as u64;
                if used.saturating_add(incoming) > quota {
                    tracing::warn!(
                        tenant_id,
                        used_bytes = used,
                        incoming_bytes = incoming,
                        quota_bytes = quota,
                        quota_env = IMAGE_QUOTA_ENV_VAR,
                        hash = %hash16,
                        "image upload refused: tenant image quota exceeded"
                    );
                    return ImageOutcome::QuotaExceeded { used, quota };
                }
            }
            Err(e) => {
                tracing::error!(tenant_id, error = %e, "image quota lookup failed");
                return ImageOutcome::StorageError(format!("image spine lookup failed: {e}"));
            }
        },
        Err(e) => {
            tracing::error!(tenant_id, error = %e, "image spine lookup failed");
            return ImageOutcome::StorageError(format!("image spine lookup failed: {e}"));
        }
    }

    // Atomic write; `duplicate` = the file already existed.
    let duplicate = match store_image_atomic(&state.image_dir, &hash16, bytes).await {
        Ok(d) => d,
        Err(e) => {
            tracing::error!(hash = %hash16, error = %e, "image atomic file storage failed");
            return ImageOutcome::StorageError(format!("image storage failed: {e}"));
        }
    };
    if let Err(e) = spine_ref_image(state, tenant_id, &hash16, bytes.len() as i64).await {
        tracing::error!(tenant_id, hash = %hash16, error = %e, "image refcount write failed");
        // The refcount row is what makes the bytes fetchable and countable
        // against the quota. A file nobody references is an orphan the GC can
        // only reclaim after the grace window — remove the one WE created.
        if !duplicate {
            let _ = tokio::fs::remove_file(image_path(&state.image_dir, &hash16)).await;
        }
        return ImageOutcome::StorageError(format!("image refcount write failed: {e}"));
    }
    if duplicate {
        ImageOutcome::Duplicate(hash16)
    } else {
        ImageOutcome::Stored(hash16)
    }
}

/// The typed refusal for an over-quota upload: `413` carrying the cap, the
/// tenant's usage and the env knob that sets it, so a client can tell "over
/// quota" from "malformed" without guessing at prose.
fn quota_exceeded_response(used: u64, quota: u64) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(serde_json::json!({
            "error": "tenant image quota exceeded",
            "quota_bytes": quota,
            "used_bytes": used,
            "quota_env": IMAGE_QUOTA_ENV_VAR,
        })),
    )
        .into_response()
}

// ── Request / response types ───────────────────────────────────────────

/// Response body for a successful single upload.
#[derive(Serialize)]
pub struct PutImageResponse {
    /// Content-addressed hash (first 16 hex chars of sha-256).
    pub hash16: String,
}

/// Per-hash batch result.
#[derive(Serialize)]
pub struct BatchImageResult {
    /// Content hash when the image was accepted; `None` when rejected.
    pub hash: Option<String>,
    /// Outcome: `"stored"` | `"duplicate"` | `"rejected"`.
    pub status: &'static str,
}

/// Response body for a batch upload.
#[derive(Serialize)]
pub struct BatchPutResponse {
    /// Per-hash outcomes, in the same order as the request frames.
    pub results: Vec<BatchImageResult>,
}

/// Query params for the single-image upload (`?hash=...` optional).
#[derive(Deserialize, Default)]
pub struct PutImageQuery {
    /// Client-computed hash for 409 verification (spec 0046b §3.4).
    pub hash: Option<String>,
}

/// Query params for the pack endpoint (`?hashes=a,b,c`).
#[derive(Deserialize)]
pub struct PackQuery {
    /// Comma-separated list of content hashes to include in the pack.
    pub hashes: String,
}

/// Query params for the missing-set endpoint (`?hashes=a,b,c`).
#[derive(Deserialize)]
pub struct MissingQuery {
    /// Comma-separated list of candidate content hashes.
    pub hashes: String,
}

// ── Handlers ───────────────────────────────────────────────────────────

/// `PUT /api/v1/images` — single upload.
///
/// Body: the transcoded WebP bytes. The server re-verifies magic bytes +
/// size and recomputes sha-256 before storing; a corrupt upload can never
/// enter the store. An optional `?hash=` query param (the hash the client
/// computed) is verified — a mismatch returns 409 and the bytes are
/// discarded (spec 0046b §3.4).
pub async fn put_image(
    State(state): State<AppState>,
    axum::Extension(claims): axum::Extension<ApiTokenClaims>,
    Query(query): Query<PutImageQuery>,
    body: Bytes,
) -> Response {
    put_image_with_quota(state, claims, query, body, image_quota_bytes()).await
}

/// [`put_image`] with an explicit cap — the handler body, so the quota can be
/// exercised end-to-end without mutating the process-wide value.
async fn put_image_with_quota(
    state: AppState,
    claims: ApiTokenClaims,
    query: PutImageQuery,
    body: Bytes,
    quota: u64,
) -> Response {
    // Mirror `process_image`'s deterministic rejection (empty / oversize /
    // non-WebP) so a malformed payload still gets a 400, not a 409, and so
    // the client-hash handshake below only ever applies to a storable body.
    if body.is_empty() || body.len() > MAX_IMAGE_BYTES || !is_bounded_webp(&body) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "image rejected: must be a WebP ≤ 32 KB and ≤ 512×512 px"})),
        )
            .into_response();
    }
    // Verify the client-computed hash (spec 0046b §3.4) BEFORE persisting
    // anything. The store is content-addressed — sha-256 of the upload IS
    // the identity — so the check is pure CPU and needs no IO. Doing it up
    // front means a mismatch returns 409 with the bytes genuinely discarded
    // (never written, never refcounted) instead of orphaning a stored file.
    let hash16 = sha256_hex16(&body);
    if let Some(expected) = query.hash.as_deref()
        && (!is_valid_hash16(expected) || expected != hash16)
    {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({"error": "hash mismatch"})),
        )
            .into_response();
    }
    let outcome = process_image_with_quota(&state, &claims, &body, quota).await;
    match outcome {
        ImageOutcome::Stored(_) | ImageOutcome::Duplicate(_) => {
            (StatusCode::CREATED, Json(PutImageResponse { hash16 })).into_response()
        }
        ImageOutcome::QuotaExceeded { used, quota } => quota_exceeded_response(used, quota),
        ImageOutcome::Rejected => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "image rejected: must be a WebP ≤ 32 KB and ≤ 512×512 px"})),
        )
            .into_response(),
        ImageOutcome::StorageError(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": err})),
        )
            .into_response(),
    }
}

/// `POST /api/v1/images:batch` — up to 16 images / 512 KB per request.
///
/// Body: length-prefixed binary frames — `[u32 be len][bytes]` repeated.
/// The server re-verifies each frame independently; partial success is
/// allowed and the response reports per-hash outcomes.
pub async fn put_image_batch(
    State(state): State<AppState>,
    axum::Extension(claims): axum::Extension<ApiTokenClaims>,
    body: Bytes,
) -> Response {
    if body.len() > BATCH_MAX_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({"error": "batch exceeds 512 KB"})),
        )
            .into_response();
    }
    // Resolved once per request, not per frame: the cap cannot move between
    // two frames of the same batch.
    let quota = image_quota_bytes();
    let mut results: Vec<BatchImageResult> = Vec::new();
    let mut offset = 0usize;
    while results.len() < BATCH_MAX_IMAGES {
        // A trailing partial length prefix ends the batch (the frames
        // already read keep their outcomes); `frame_end` proves the
        // 4-byte slice below is in bounds without an overflowing add.
        let Some(len_end) = frame_end(offset, 4, body.len()) else {
            break;
        };
        // INVARIANT: `frame_end` proved `offset + 4 <= body.len()`, so
        // the slice is exactly 4 bytes and `TryInto<[u8; 4]>` cannot fail.
        let len_bytes: [u8; 4] = body[offset..len_end].try_into().unwrap();
        let frame_len = u32::from_be_bytes(len_bytes) as usize;
        let Some(end) = frame_end(len_end, frame_len, body.len()) else {
            results.push(BatchImageResult {
                hash: None,
                status: "rejected",
            });
            break;
        };
        let frame = &body[len_end..end];
        offset = end;
        match process_image_with_quota(&state, &claims, frame, quota).await {
            ImageOutcome::Stored(h) => results.push(BatchImageResult {
                hash: Some(h),
                status: "stored",
            }),
            ImageOutcome::Duplicate(h) => results.push(BatchImageResult {
                hash: Some(h),
                status: "duplicate",
            }),
            // The documented batch vocabulary is exactly
            // `stored|duplicate|rejected` (spec/schemas.rs), so an over-quota
            // frame is reported as `rejected` — the same word a malformed frame
            // gets. `process_image_with_quota` already logged the cap and the
            // usage; a client that needs the typed 413 uses the single upload.
            ImageOutcome::Rejected
            | ImageOutcome::QuotaExceeded { .. }
            | ImageOutcome::StorageError(_) => results.push(BatchImageResult {
                hash: None,
                status: "rejected",
            }),
        }
    }
    (StatusCode::CREATED, Json(BatchPutResponse { results })).into_response()
}

/// `GET /api/v1/images/{hash16}` — immutable fetch.
///
/// Tenant JWT + `image_refs(tenant_id, hash)` existence check closes
/// cross-tenant fetch (unguessable-hash security alone does not); strict
/// hash-grammar validation kills directory traversal; immutable
/// `Cache-Control` makes every cache layer between the tablet LRU and the
/// volume cheap.
pub async fn get_image(
    State(state): State<AppState>,
    axum::Extension(claims): axum::Extension<ApiTokenClaims>,
    Path(hash16): Path<String>,
) -> Response {
    if !is_valid_hash16(&hash16) {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not found"})),
        )
            .into_response();
    }
    let tenant_id = claims.tenant_id.as_deref().unwrap_or("default");
    // Existence check on the content spine — one indexed lookup, against the
    // backend that actually owns the rows (M8: the SQLite fixture in a PG
    // deployment has no rows at all, so this used to 404 every image).
    match spine_ref_exists(&state, tenant_id, &hash16).await {
        Ok(true) => {}
        Ok(false) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "not found"})),
            )
                .into_response();
        }
        Err(e) => {
            tracing::error!(
                tenant_id,
                hash = %hash16,
                operation = "spine_ref_exists",
                error = %e,
                "image fetch: spine lookup failed"
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "internal error"})),
            )
                .into_response();
        }
    }
    // Bounded + dimension/hash-verified read: a legacy oversize file
    // on the volume is refused here, never redistributed.
    match read_servable_image(&state.image_dir, &hash16).await {
        Some(bytes) => {
            let mut response = bytes.into_response();
            let headers = response.headers_mut();
            // `from_static` instead of `"…".parse().unwrap()`: these are literal
            // ASCII values, so the parse could never fail -- but the unwrap still
            // read as a panic site to a human and to scripts/dev/scan-unwrap-panic.py.
            // from_static is infallible by signature, so the panic is gone rather
            // than merely justified.
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
            headers.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("max-age=31536000, immutable"),
            );
            // INVARIANT: `hash16` is `sha256_hex16(...)` = `hex::encode(&digest[..8])`,
            // i.e. exactly 16 lowercase hex chars, so the quoted form is visible
            // ASCII and `from_str` cannot reject it. Dynamic, so no from_static.
            headers.insert(header::ETAG, format!("\"{hash16}\"").parse().unwrap());
            // Compression hygiene: no Content-Encoding on image routes —
            // WebP is already the compression (spec 0046b §3.7).
            response
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not found"})),
        )
            .into_response(),
    }
}

/// `GET /api/v1/images:pack?hashes=a,b,...` — cold-start pack.
///
/// Up to 64 files / 2 MB, length-prefixed frames `[u32 be len][bytes]`.
/// Missing/unreferenced hashes are silently skipped (the puller treats a
/// missing frame as 404 for that hash and keeps it in the missing set).
///
/// One `image_refs` lookup for the whole request (see the body), then the
/// frames are read and appended in REQUEST ORDER.
pub async fn get_image_pack(
    State(state): State<AppState>,
    axum::Extension(claims): axum::Extension<ApiTokenClaims>,
    Query(query): Query<PackQuery>,
) -> Response {
    let tenant_id = claims.tenant_id.as_deref().unwrap_or("default");
    let hashes: Vec<&str> = query
        .hashes
        .split(',')
        .filter(|h| !h.is_empty() && is_valid_hash16(h))
        .collect();
    if hashes.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "no valid hashes"})),
        )
            .into_response();
    }
    if hashes.len() > PACK_MAX_FILES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({"error": "pack exceeds 64 files"})),
        )
            .into_response();
    }

    // Content-spine gate for the WHOLE request: ONE batched statement over the
    // hash set on the deployment's backend (chunked inside the Store, or inside
    // `crate::pg` for Postgres), not one query per hash. Debt O-M24: the old
    // per-hash loop ran 64 separate statements — every one of them a chance to
    // queue behind, and block, every other writer in the server (and on SQLite
    // it also took the process-wide `AppState.db` mutex 64 times).
    //
    // Fail-CLOSED by decision, not by accident: this is the content-spine
    // tenancy gate, so an error must read as "referenced by nobody" and skip
    // every frame — never as "referenced". Skipping is recoverable (the puller
    // treats a missing frame as a 404 for that hash and retries), but it is
    // otherwise silent, so name it. The blast radius is deliberately wider than
    // the old per-hash form: one failed batched read now skips the whole pack
    // instead of only the hash whose individual query failed. That is the same
    // fail direction, and a database that cannot answer one chunked lookup
    // cannot answer the other 63 either.
    let referenced: Vec<bool> = match spine_refs_present(&state, tenant_id, &hashes).await {
        Ok(flags) => flags,
        Err(e) => {
            tracing::warn!(
                tenant_id,
                hashes = hashes.len(),
                operation = "spine_refs_present",
                error = %e,
                "images:pack spine lookup failed, treating every hash as unreferenced (fail-closed, all frames skipped)"
            );
            vec![false; hashes.len()]
        }
    };
    let mut out: Vec<u8> = Vec::with_capacity(PACK_MAX_BYTES.min(1024));
    for (h, &is_referenced) in hashes.iter().zip(&referenced) {
        if !is_referenced {
            continue;
        }
        // Same serve gate as the single fetch: legacy oversize or
        // hash-mismatched files are skipped, never packed.
        match read_servable_image(&state.image_dir, h).await {
            Some(bytes) => {
                // Checked arithmetic for the same reason as the batch
                // frame parser: the on-disk file size is not trusted to
                // keep `out.len() + 4 + bytes.len()` from overflowing,
                // and a length that does not fit the u32 frame prefix
                // must never be truncated into a corrupt frame.
                let Ok(frame_len) = u32::try_from(bytes.len()) else {
                    break;
                };
                let fits = out
                    .len()
                    .checked_add(4)
                    .and_then(|n| n.checked_add(bytes.len()))
                    .is_some_and(|total| total <= PACK_MAX_BYTES);
                if !fits {
                    break;
                }
                out.extend_from_slice(&frame_len.to_be_bytes());
                out.extend_from_slice(&bytes);
            }
            None => continue, // missing/refused file → skip
        }
    }
    let mut response = out.into_response();
    // Literal ASCII values, so `from_static` -- infallible by signature -- rather
    // than `.parse().unwrap()`. See the GET image handler for the same change.
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=31536000, immutable"),
    );
    response
}

/// `GET /api/v1/images:missing?hashes=a,b,c` — server-side missing-set nudge.
///
/// Given a comma-separated list of candidate content hashes, returns the
/// subset the tenant does NOT have an active reference for (`image_refs`
/// set-difference, spec 0046b §3.4/§3.7). The desktop push scheduler calls
/// this before a batch upload so it pushes exactly the hashes the cloud
/// lacks first, then the rest opportunistically.
pub async fn get_image_missing(
    State(state): State<AppState>,
    axum::Extension(claims): axum::Extension<ApiTokenClaims>,
    Query(query): Query<MissingQuery>,
) -> Response {
    let tenant_id = claims.tenant_id.as_deref().unwrap_or("default");
    let candidates: Vec<String> = query
        .hashes
        .split(',')
        .filter(|h| !h.is_empty() && is_valid_hash16(h))
        .map(str::to_owned)
        .collect();
    if candidates.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "no valid hashes"})),
        )
            .into_response();
    }
    if candidates.len() > MISSING_MAX_HASHES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({
                "error": format!("missing exceeds {MISSING_MAX_HASHES} hashes")
            })),
        )
            .into_response();
    }
    // De-duplicate candidates (set-difference semantics).
    let candidates: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        candidates
            .into_iter()
            .filter(|h| seen.insert(h.clone()))
            .collect()
    };

    // ADVISORY, and the fallback below is a deliberate availability choice, not
    // an oversight: this response only REORDERS the desktop's push queue — the
    // set it uploads comes from the local queue (platform/sync/src/image_push.rs
    // `peek_push_batch`), never from this list — so a failed lookup must not
    // fail the request. The cost is that an empty answer is now AMBIGUOUS: it
    // means either "nothing is missing" or "the lookup failed", and the warning
    // is the only way to tell them apart. Keep it loud.
    let missing = if let Some(pool) = &state.pg {
        match crate::pg::list_missing_hashes(pool, tenant_id, &candidates).await {
            Ok(missing) => missing,
            Err(e) => {
                tracing::warn!(
                    tenant_id,
                    operation = "pg::list_missing_hashes",
                    error = %e,
                    "images:missing lookup failed, answering an empty set (advisory: desktop falls back to queue order)"
                );
                Vec::new()
            }
        }
    } else {
        let db = state.db.lock().await;
        let store = Store::new(&db);
        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        match store.missing_hashes(tenant_id, &refs) {
            Ok(missing) => missing.into_iter().map(str::to_owned).collect(),
            Err(e) => {
                tracing::warn!(
                    tenant_id,
                    operation = "Store::missing_hashes",
                    error = %e,
                    "images:missing lookup failed, answering an empty set (advisory: desktop falls back to queue order)"
                );
                Vec::new()
            }
        }
    };

    (
        StatusCode::OK,
        Json(serde_json::json!({ "missing_hashes": missing })),
    )
        .into_response()
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;

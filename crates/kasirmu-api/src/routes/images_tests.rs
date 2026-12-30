//! Tests for the image byte-store endpoints (spec 0046b §3.4, §3.7).

use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use crate::router;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

// ── Helpers ──────────────────────────────────────────────────────────

/// A unique scratch directory for image storage, kept INSIDE the checkout.
///
/// Delegates to [`kasirmu_test_support::ScratchDir`], which owns the whole
/// `C:\WINDOWS\TEMP` rationale in one place (see that crate's docs). Measured
/// 2026-10-21: all twelve image tests failed here with `Os { code: 5 }` before
/// the fixture moved under the gitignored `target/` tree.
///
/// A GUARD, not a bare path: [`kasirmu_test_support::scratch_dir`] deletes
/// nothing on drop, so every call leaked one `kasirmu-api-img-*` directory per
/// run forever. The guard is returned alongside the path and the caller keeps it
/// bound for the whole test body, so the directory outlives every write the
/// test makes into it and is removed when the test ends.
fn scratch_image_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-api-img");
    (scratch.path().to_path_buf(), scratch)
}

/// Create a unique scratch directory for image storage (no `tempfile` dep).
///
/// The third element is the `ScratchDir` that owns `image_dir`; bind it and
/// keep it alive for the whole test, and drop the explicit `cleanup` call —
/// the guard removes the directory when it goes out of scope.
fn temp_image_dir() -> (
    AppState,
    std::path::PathBuf,
    kasirmu_test_support::ScratchDir,
) {
    let (dir, scratch) = scratch_image_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: None,
        api_secret: "test-secret".into(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: dir.clone(),
    };
    (state, dir, scratch)
}

/// Clean up the temp image dir created by [`temp_image_dir`].
fn cleanup(dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// Generate a test JWT for the given tenant_id, signed with the same
/// secret the stateful auth middleware validates against
/// (`AppState::api_secret`).
fn test_token(state: &AppState, tenant_id: &str) -> String {
    use crate::auth::create_token;
    create_token("test", Some(1), Some(tenant_id), Some(&state.api_secret))
        .unwrap()
        .token
}

fn make_webp_body() -> Vec<u8> {
    // Minimal header-valid WebP: a 1x1 VP8L chunk. RIFF size is the file
    // size minus 8; the VP8L chunk declares 5 payload bytes (the 0x2f
    // signature plus the packed 14-bit width-1 / height-1 fields, both 0
    // here), followed by the even-alignment pad byte.
    let mut data = Vec::with_capacity(26);
    data.extend_from_slice(b"RIFF"); // 0-3
    data.extend_from_slice(&18u32.to_le_bytes()); // 4-7: file size - 8
    data.extend_from_slice(b"WEBP"); // 8-11
    data.extend_from_slice(b"VP8L"); // 12-15: lossless chunk tag
    data.extend_from_slice(&5u32.to_le_bytes()); // 16-19: chunk payload size
    data.push(0x2f); // 20: VP8L signature
    data.extend_from_slice(&0u32.to_le_bytes()); // 21-24: (1-1) | (1-1) << 14
    data.push(0x00); // 25: pad to even chunk size
    data
}

/// Wrap `chunks` (FourCC, payload) in a RIFF/WEBP container with correct
/// RIFF and chunk sizes and even-alignment padding.
fn webp_container(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&0u32.to_le_bytes()); // patched below
    data.extend_from_slice(b"WEBP");
    for (tag, payload) in chunks {
        data.extend_from_slice(*tag);
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        data.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            data.push(0);
        }
    }
    let riff_size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

/// A VP8 (lossy) header declaring `width`x`height`: 3-byte frame tag
/// (keyframe, show_frame), the 9d 01 2a start code, then the two 14-bit
/// dimension fields (scale bits zero).
fn webp_vp8(width: u32, height: u32) -> Vec<u8> {
    let mut payload = vec![0x10, 0x00, 0x00, 0x9d, 0x01, 0x2a];
    payload.extend_from_slice(&((width & 0x3fff) as u16).to_le_bytes());
    payload.extend_from_slice(&((height & 0x3fff) as u16).to_le_bytes());
    webp_container(&[(b"VP8 ", payload)])
}

/// A VP8L (lossless) header declaring `width`x`height` (stored minus one
/// in 14-bit fields after the 0x2f signature).
fn webp_vp8l(width: u32, height: u32) -> Vec<u8> {
    let packed = (width - 1) | ((height - 1) << 14);
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&packed.to_le_bytes());
    webp_container(&[(b"VP8L", payload)])
}

/// A VP8X (extended) header declaring a `width`x`height` canvas (stored
/// minus one in 24-bit fields), followed by `inner` as the image chunk.
fn webp_vp8x(width: u32, height: u32, inner: Vec<u8>) -> Vec<u8> {
    let mut payload = vec![0x00, 0x00, 0x00, 0x00]; // flags + reserved
    payload.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    payload.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    // `inner` is a whole container; lift its chunks (everything past the
    // 12-byte RIFF/WEBP header) in after the VP8X chunk.
    let mut data = webp_container(&[(b"VP8X", payload)]);
    data.extend_from_slice(&inner[12..]);
    let riff_size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

// ── Helper tests ─────────────────────────────────────────────────────

#[test]
fn sha256_hex16_produces_16_hex_chars() {
    let hash = sha256_hex16(b"hello");
    assert_eq!(hash.len(), 16);
    assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[test]
fn is_valid_hash16_accepts_correct_hash() {
    assert!(is_valid_hash16("abcdef0123456789"));
    assert!(!is_valid_hash16("")); // empty
    assert!(!is_valid_hash16("abc")); // too short
    assert!(!is_valid_hash16("abcdef0123456789Z")); // 17 chars
    assert!(!is_valid_hash16("ABCDEF0123456789")); // uppercase
    assert!(!is_valid_hash16("abcdef012345678!")); // invalid char
}

#[test]
fn frame_end_rejects_overflow_and_overrun() {
    assert_eq!(frame_end(4, 10, 20), Some(14));
    assert_eq!(frame_end(4, 17, 20), None, "frame past the body");
    assert_eq!(
        frame_end(usize::MAX - 1, 4, usize::MAX),
        None,
        "offset + frame_len must be checked, never wrap"
    );
    assert_eq!(frame_end(0, usize::MAX, usize::MAX), Some(usize::MAX));
}

#[test]
fn is_webp_magic_detects_valid_webp() {
    let data = make_webp_body();
    assert!(is_webp_magic(&data));
}

#[test]
fn is_webp_magic_rejects_non_webp() {
    assert!(!is_webp_magic(b""));
    assert!(!is_webp_magic(b"not webp"));
    assert!(!is_webp_magic(b"RIFF....XXXX"));
}

#[tokio::test]
async fn store_image_atomic_writes_file() {
    let (_, dir, _scratch) = temp_image_dir();
    let hash = "abcdef0123456789";
    let bytes = b"test image data";
    let duplicate = store_image_atomic(&dir, hash, bytes).await.unwrap();
    assert!(!duplicate);
    let path = dir.join(format!("{hash}.webp"));
    assert!(path.exists());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    cleanup(&dir);
}

#[tokio::test]
async fn store_image_atomic_detects_duplicate() {
    let (_, dir, _scratch) = temp_image_dir();
    let hash = "abcdef0123456789";
    let bytes = b"test image data";
    store_image_atomic(&dir, hash, bytes).await.unwrap();
    let duplicate = store_image_atomic(&dir, hash, bytes).await.unwrap();
    assert!(duplicate);
    cleanup(&dir);
}

/// Signed-in claims for `tenant`, shaped exactly as the auth middleware
/// produces them (no terminal, no permission list).
fn claims_for(tenant: &str) -> crate::auth::ApiTokenClaims {
    crate::auth::ApiTokenClaims {
        sub: "test".into(),
        jti: uuid::Uuid::new_v4().to_string(),
        exp: 9999999999,
        iat: 1000000000,
        tenant_id: Some(tenant.into()),
        terminal_id: None,
        permissions: None,
    }
}

#[test]
fn process_image_rejects_empty_body() {
    let (state, dir, _scratch) = temp_image_dir();
    let claims = claims_for("tenant-a");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let outcome = rt.block_on(process_image_with_quota(
        &state,
        &claims,
        b"",
        DEFAULT_IMAGE_QUOTA_BYTES,
    ));
    assert_eq!(outcome, ImageOutcome::Rejected);
    cleanup(&dir);
}

// ── Endpoint tests ───────────────────────────────────────────────────

#[tokio::test]
async fn put_image_accepts_valid_webp() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let body = make_webp_body();
    let hash = sha256_hex16(&body);

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["hash16"], hash);
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_rejects_non_webp() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::from(Vec::from(b"not a webp image" as &[u8])))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_hash_mismatch_returns_409_without_storing() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let body = make_webp_body();
    // A valid-format but wrong hash — must NOT persist the bytes.
    let wrong_hash = "ffffffffffffffff";
    let uri = format!("/api/v1/images?hash={wrong_hash}");

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(&uri)
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // The content-addressed file must NOT exist (bytes were discarded,
    // not orphaned) and the refcount must be zero.
    let stored_count = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "webp")
        })
        .count();
    assert_eq!(stored_count, 0, "hash mismatch must not persist any file");

    let db = state.db.lock().await;
    let n: i64 = kasirmu_core::db::Store::new(&db)
        .conn()
        .query_row("SELECT COUNT(*) FROM image_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "hash mismatch must not create a refcount");
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_hash_match_stores_successfully() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let body = make_webp_body();
    let hash = sha256_hex16(&body);
    let uri = format!("/api/v1/images?hash={hash}");

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(&uri)
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["hash16"], hash);
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_malformed_body_with_wrong_hash_returns_400_not_409() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    // The body is NOT a WebP AND the supplied hash doesn't match. The
    // malformed body must win (400, not 409) — the client-hash handshake
    // only ever applies to a storable payload.
    let uri = "/api/v1/images?hash=ffffffffffffffff";
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(uri)
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .body(Body::from(Vec::from(b"not a webp image" as &[u8])))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_db_refcount_failure_returns_500_not_400() {
    let (state, dir, _scratch) = temp_image_dir();
    // Drop image_refs table to simulate an internal database failure
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE image_refs;").unwrap();
    }
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let body = make_webp_body();

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    // O-L07: Must be 500 Internal Server Error, NOT 400 Bad Request.
    // Since M8 the FIRST spine statement of an upload is the quota lookup
    // (`image_ref_exists`), so a missing table is named there; the intent —
    // a broken spine is an internal failure the client must not retry as a
    // bad image — is unchanged.
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert!(
        json["error"]
            .as_str()
            .unwrap()
            .contains("image spine lookup failed"),
        "error message must describe the internal failure: {json:?}"
    );
    cleanup(&dir);
}

#[tokio::test]
async fn get_image_returns_404_for_unknown_hash() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");

    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/images/abcdef0123456789")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    cleanup(&dir);
}

#[tokio::test]
async fn get_image_returns_404_for_invalid_hash() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");

    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/images/short")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    cleanup(&dir);
}

#[tokio::test]
async fn get_image_succeeds_when_refcounted() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let app = router(state.clone());

    // Upload an image first
    let body = make_webp_body();
    let hash = sha256_hex16(&body);

    // PUT the image
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::from(body.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Now GET it
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/images/{hash}"))
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let headers = resp.headers();
    assert_eq!(
        headers.get("content-type").unwrap().to_str().unwrap(),
        "image/webp"
    );
    assert_eq!(
        headers.get("cache-control").unwrap().to_str().unwrap(),
        "max-age=31536000, immutable"
    );
    assert_eq!(
        headers.get("etag").unwrap().to_str().unwrap(),
        format!("\"{hash}\"")
    );
    cleanup(&dir);
}

#[tokio::test]
async fn batch_put_accepts_multiple_images() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");

    // Build a batch body: two frames
    let img1 = make_webp_body();
    let img2 = make_webp_body();
    let mut batch = Vec::new();
    batch.extend_from_slice(&(img1.len() as u32).to_be_bytes());
    batch.extend_from_slice(&img1);
    batch.extend_from_slice(&(img2.len() as u32).to_be_bytes());
    batch.extend_from_slice(&img2);

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::from(batch))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    // Both frames carry identical bytes → content-addressed dedupe: the
    // first is stored, the second is a duplicate (same hash).
    assert_eq!(results[0]["status"], "stored");
    assert_eq!(results[1]["status"], "duplicate");
    cleanup(&dir);
}

#[tokio::test]
async fn missing_returns_only_hashes_not_in_image_refs() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let app = router(state.clone());

    // Upload an image → refcount becomes 1.
    let body = make_webp_body();
    let hash = sha256_hex16(&body);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/images")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // The uploaded hash has refcount=1 → NOT missing.
    // Some other random hash → IS missing.
    let missing_uri = format!("/api/v1/images:missing?hashes={hash},bbbbbbbbbbbbbbbb");
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&missing_uri)
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let missing = json["missing_hashes"].as_array().unwrap();
    assert_eq!(missing.len(), 1, "only the unknown hash should be missing");
    assert_eq!(missing[0], "bbbbbbbbbbbbbbbb");
    cleanup(&dir);
}

// ── Image pack (O-M24) ───────────────────────────────────────────────

/// Build `n` DISTINCT WebP bodies so each hashes differently. Size matters:
/// one body is `body_len` bytes and the pack frames are what the 2 MB
/// ceiling counts.
fn make_webp_bodies(n: usize, body_len: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|i| {
            let mut b = make_webp_body();
            b.resize(body_len.max(30), 0);
            // Distinguish the bodies in the trailing bytes, past the WebP
            // header, so the size is preserved and the hashes still differ
            // without corrupting the chunk tag or dimension fields.
            let end = b.len();
            b[end - 4..].copy_from_slice(&(i as u32).to_be_bytes());
            let riff_size = (b.len() - 8) as u32;
            b[4..8].copy_from_slice(&riff_size.to_le_bytes());
            b
        })
        .collect()
}

/// Upload `bodies` through the real PUT route so the files AND the
/// `image_refs` rows both exist, exactly as in production.
async fn upload_all(state: &AppState, tenant: &str, bodies: &[Vec<u8>]) {
    let token = test_token(state, tenant);
    for body in bodies {
        let resp = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/v1/images")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::from(body.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }
}

/// Decode `[u32 be len][bytes]` frames into the list of frame payloads.
/// Deliberately strict: a trailing partial frame is a failure, not tail-
/// truncation — the pack either frames cleanly or it does not.
fn decode_pack_frames(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut off = 0usize;
    while off < bytes.len() {
        assert!(off + 4 <= bytes.len(), "truncated length prefix at {off}");
        let len = u32::from_be_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        off += 4;
        assert!(off + len <= bytes.len(), "truncated frame body at {off}");
        frames.push(bytes[off..off + len].to_vec());
        off += len;
    }
    frames
}

async fn get_pack(state: &AppState, tenant: &str, hashes: &[&str]) -> axum::response::Response {
    let token = test_token(state, tenant);
    router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/images:pack?hashes={}", hashes.join(",")))
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

/// O-M24, half (a): the pack answers with EXACTLY the same bytes, in exactly
/// the same order, after the per-hash `image_ref_exists` loop was replaced by
/// one batched lookup. The request mixes present hashes, absent hashes, a
/// hash that only ANOTHER tenant references, a hash repeated mid-list, and
/// malformed entries (dropped by the grammar filter, they do not 400 the
/// request) — every case the old per-hash loop handled.
#[tokio::test]
async fn pack_batched_lookup_matches_the_per_hash_answer() {
    let (state, dir, _scratch) = temp_image_dir();
    let imgs = make_webp_bodies(3, 64);
    upload_all(&state, "tenant-a", &imgs).await;
    let foreign = make_webp_bodies(4, 64).pop().unwrap();
    upload_all(&state, "tenant-b", &[foreign]).await;

    let h: Vec<String> = imgs.iter().map(|b| sha256_hex16(b)).collect();
    let foreign_h = sha256_hex16(&make_webp_bodies(4, 64)[3]);
    let order = [
        h[1].as_str(),
        "aaaaaaaaaaaaaaaa", // absent
        h[0].as_str(),
        foreign_h.as_str(), // present for tenant-b only → skipped
        "nonsense",         // malformed → filtered, request still 200
        h[2].as_str(),
        h[0].as_str(), // repeated → appears twice, in place
    ];
    let resp = get_pack(&state, "tenant-a", &order).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "application/octet-stream",
        "the pack Content-Type is part of the wire contract"
    );
    assert_eq!(
        resp.headers()
            .get("cache-control")
            .unwrap()
            .to_str()
            .unwrap(),
        "max-age=31536000, immutable"
    );
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();

    // The caller-visible ordering IS the request order, missing entries
    // skipped — not the query's row order and not a re-sort.
    let frames = decode_pack_frames(&bytes);
    assert_eq!(
        frames,
        vec![
            imgs[1].clone(),
            imgs[0].clone(),
            imgs[2].clone(),
            imgs[0].clone()
        ]
    );
    cleanup(&dir);
}

/// A pack whose hashes are ALL absent (or foreign) is an empty 200 body —
/// not a 404 — the same answer the per-hash loop gave when every hash was
/// skipped, and the puller's cue that nothing in this pack is available.
#[tokio::test]
async fn pack_with_no_referenced_hashes_is_an_empty_ok_body() {
    let (state, dir, _scratch) = temp_image_dir();
    let foreign = make_webp_bodies(1, 64).pop().unwrap();
    upload_all(&state, "tenant-b", std::slice::from_ref(&foreign)).await;
    let foreign_h = sha256_hex16(&foreign);
    let resp = get_pack(&state, "tenant-a", &["aaaaaaaaaaaaaaaa", &foreign_h]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        bytes.is_empty(),
        "no referenced hash → no frames, not a 404"
    );
    cleanup(&dir);
}

/// The 400 for a request with no USABLE hash is unchanged by the batching:
/// the grammar filter runs before any database work, and an empty result
/// never reaches the store.
#[tokio::test]
async fn pack_with_no_valid_hashes_is_bad_request() {
    let (state, dir, _scratch) = temp_image_dir();
    let resp = get_pack(&state, "tenant-a", &["short", "UPPERCASE0000000", ""]).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "no valid hashes");
    cleanup(&dir);
}

/// The file cap (64) and the BYTE cap (2 MB) are both still enforced.
///
/// `PACK_MAX_BYTES` pins the exact ceiling: 2 MB of frames is the most a
/// pack may carry, and the frame that would cross it is dropped, not
/// truncated. `PACK_MAX_FILES` takes the earlier 413 path — a distinct
/// status, and the only one that depends on `hashes.len()` rather than on
/// the bytes.
#[tokio::test]
async fn pack_enforces_the_file_and_byte_ceilings() {
    let (state, dir, _scratch) = temp_image_dir();
    // Thin WebP bodies: the frame overhead is 4 bytes per image, so the cap
    // must be reached by IMAGE BYTES, which is what O-M24's ledger note
    // (`a Vec growing to PACK_MAX_BYTES`) is about.
    let body_len = 32 * 1024;
    let imgs = make_webp_bodies(PACK_MAX_FILES, body_len);
    upload_all(&state, "tenant-a", &imgs).await;
    let hashes: Vec<String> = imgs.iter().map(|b| sha256_hex16(b)).collect();
    let refs: Vec<&str> = hashes.iter().map(String::as_str).collect();

    let resp = get_pack(&state, "tenant-a", &refs).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        bytes.len() <= PACK_MAX_BYTES,
        "pack body {} exceeded PACK_MAX_BYTES {PACK_MAX_BYTES}",
        bytes.len()
    );
    let frames = decode_pack_frames(&bytes);
    let expected_max = PACK_MAX_BYTES / (body_len + 4);
    assert_eq!(
        frames.len(),
        expected_max,
        "the byte cap keeps floor(PACK_MAX_BYTES / frame_size) whole frames"
    );
    // Every frame is a WHOLE image — a truncated frame would mean the cap cut
    // through a body instead of before it.
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(frame, &imgs[i], "frame {i} is a whole, ordered body");
    }

    // 65 hashes is over the FILE cap, regardless of size → 413.
    let mut too_many: Vec<&str> = refs.clone();
    too_many.push("aaaaaaaaaaaaaaaa");
    let resp = get_pack(&state, "tenant-a", &too_many).await;
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "pack exceeds 64 files");
    cleanup(&dir);
}

async fn body_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse JSON body")
}

// ── Failure arms: storage, batch framing, spine lookup ─────────

fn image_req(method: &str, uri: &str, token: &str, body: Vec<u8>) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::from(body))
        .unwrap()
}

/// The image directory does not exist (volume unmounted / startup
/// create failed elsewhere): the atomic write fails and the upload is
/// a 500 naming storage — not a 400 rejection the client would retry
/// as a bad image, and not a silent 201 for bytes never stored.
#[tokio::test]
async fn put_image_storage_failure_is_500_not_400() {
    let (mut state, dir, _scratch) = temp_image_dir();
    state.image_dir = dir.join("not-created");
    let token = test_token(&state, "tenant-a");
    let resp = router(state)
        .oneshot(image_req("PUT", "/api/v1/images", &token, make_webp_body()))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert!(
        json["error"]
            .as_str()
            .unwrap()
            .contains("image storage failed"),
        "error must name storage: {json}"
    );
    cleanup(&dir);
}

/// Batch framing refusals: an over-cap body is 413 before any frame is
/// read; a truncated final frame is one `rejected` result (partial
/// success semantics), frames past the 16-image cap are not processed,
/// and a storage failure inside a batch is `rejected`, not a 500 that
/// would discard the other frames' outcomes.
#[tokio::test]
async fn batch_framing_caps_and_truncation() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let app = router(state.clone());

    let resp = app
        .clone()
        .oneshot(image_req(
            "POST",
            "/api/v1/images",
            &token,
            vec![0u8; BATCH_MAX_BYTES + 1],
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body_json(resp).await["error"], "batch exceeds 512 KB");

    // Length prefix promises 100 bytes, body carries 3: one rejected.
    let mut truncated = 100u32.to_be_bytes().to_vec();
    truncated.extend_from_slice(b"abc");
    let resp = app
        .clone()
        .oneshot(image_req("POST", "/api/v1/images", &token, truncated))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["results"].as_array().unwrap().len(), 1);
    assert_eq!(json["results"][0]["status"], "rejected");
    assert!(json["results"][0]["hash"].is_null());

    // 17 valid frames: exactly BATCH_MAX_IMAGES results come back.
    let imgs = make_webp_bodies(BATCH_MAX_IMAGES + 1, 64);
    let mut framed = Vec::new();
    for img in &imgs {
        framed.extend_from_slice(&(img.len() as u32).to_be_bytes());
        framed.extend_from_slice(img);
    }
    let resp = app
        .clone()
        .oneshot(image_req("POST", "/api/v1/images", &token, framed))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(
        json["results"].as_array().unwrap().len(),
        BATCH_MAX_IMAGES,
        "frames past the cap are not processed"
    );

    // Empty batch body: no frames, no results, still 201.
    let resp = app
        .oneshot(image_req("POST", "/api/v1/images", &token, Vec::new()))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        body_json(resp).await["results"].as_array().unwrap().len(),
        0
    );
    cleanup(&dir);
}

#[tokio::test]
async fn batch_storage_failure_is_rejected_per_frame() {
    let (mut state, dir, _scratch) = temp_image_dir();
    state.image_dir = dir.join("not-created");
    let token = test_token(&state, "tenant-a");
    let img = make_webp_body();
    let mut framed = (img.len() as u32).to_be_bytes().to_vec();
    framed.extend_from_slice(&img);
    let resp = router(state)
        .oneshot(image_req("POST", "/api/v1/images", &token, framed))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["results"][0]["status"], "rejected");
    cleanup(&dir);
}

/// A referenced hash whose file vanished (volume loss, GC race) reads
/// 404 on the single fetch and is skipped in the pack — the refcount
/// spine alone must not conjure bytes.
#[tokio::test]
async fn referenced_but_missing_file_is_404_and_pack_skips() {
    let (state, dir, _scratch) = temp_image_dir();
    let img = make_webp_body();
    upload_all(&state, "tenant-a", std::slice::from_ref(&img)).await;
    let hash = sha256_hex16(&img);
    std::fs::remove_file(dir.join(format!("{hash}.webp"))).unwrap();

    let token = test_token(&state, "tenant-a");
    let resp = router(state.clone())
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images/{hash}"),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = get_pack(&state, "tenant-a", &[&hash]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty(), "missing file contributes no frame");
    cleanup(&dir);
}

/// Spine lookup failure (image_refs gone): the single fetch is a 500
/// (it cannot prove tenancy), the pack fails CLOSED (empty, even
/// though the file exists on disk), and the advisory missing-set
/// answers empty rather than failing the push scheduler.
#[tokio::test]
async fn spine_lookup_failure_fails_closed() {
    let (state, dir, _scratch) = temp_image_dir();
    let img = make_webp_body();
    upload_all(&state, "tenant-a", std::slice::from_ref(&img)).await;
    let hash = sha256_hex16(&img);
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE image_refs").unwrap();
    }
    let token = test_token(&state, "tenant-a");
    let app = router(state.clone());

    let resp = app
        .clone()
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images/{hash}"),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = get_pack(&state, "tenant-a", &[&hash]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        bytes.is_empty(),
        "pack must fail closed when the spine cannot answer"
    );

    let resp = app
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images:missing?hashes={hash}"),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        body_json(resp).await["missing_hashes"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "advisory missing-set answers empty on lookup failure"
    );
    cleanup(&dir);
}

/// The missing-set endpoint must bound its candidate list: an unbounded
/// `?hashes=` list turns one request into an unbounded set-difference
/// query (and an unbounded response). The cap matches the image-push
/// scheduler's largest batch knob (`OZ_IMG_PUSH_BATCH` max 1024), so a
/// legitimate client can never trip it.
#[tokio::test]
async fn missing_rejects_more_than_the_hash_cap() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let app = router(state);

    let at_cap: Vec<String> = (0..1024).map(|i| format!("{i:016x}")).collect();
    let resp = app
        .clone()
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images:missing?hashes={}", at_cap.join(",")),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "1024 hashes is at the cap");
    assert_eq!(
        body_json(resp).await["missing_hashes"]
            .as_array()
            .unwrap()
            .len(),
        1024
    );

    let over_cap: Vec<String> = (0..1025).map(|i| format!("{i:016x}")).collect();
    let resp = app
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images:missing?hashes={}", over_cap.join(",")),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        body_json(resp).await["error"],
        "missing exceeds 1024 hashes"
    );
    cleanup(&dir);
}

/// A frame length prefix of `u32::MAX` must be one `rejected` result,
/// never an overflowing `offset + frame_len` (which wraps on 32-bit
/// targets and panics in debug builds).
#[tokio::test]
async fn batch_frame_length_u32_max_is_rejected_not_overflowing() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let mut body = u32::MAX.to_be_bytes().to_vec();
    body.extend_from_slice(b"abc");
    let resp = router(state)
        .oneshot(image_req("POST", "/api/v1/images", &token, body))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["results"].as_array().unwrap().len(), 1);
    assert_eq!(json["results"][0]["status"], "rejected");
    cleanup(&dir);
}

#[tokio::test]
async fn missing_with_no_valid_hashes_is_bad_request() {
    let (state, dir, _scratch) = temp_image_dir();
    let token = test_token(&state, "tenant-a");
    let resp = router(state)
        .oneshot(image_req(
            "GET",
            "/api/v1/images:missing?hashes=short,UPPERCASE0000000",
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(resp).await["error"], "no valid hashes");
    cleanup(&dir);
}

// ── Per-tenant quota (M8) ────────────────────────────────────────────

/// `OZ_IMAGE_QUOTA_BYTES` mapping: absent/blank → the documented default, a
/// byte count → itself (including `0`, which refuses everything — fail
/// closed), and garbage → the default rather than an unbounded cap.
#[test]
fn parse_image_quota_defaults_and_overrides() {
    assert_eq!(parse_image_quota(None), DEFAULT_IMAGE_QUOTA_BYTES);
    assert_eq!(parse_image_quota(Some("")), DEFAULT_IMAGE_QUOTA_BYTES);
    assert_eq!(parse_image_quota(Some("   ")), DEFAULT_IMAGE_QUOTA_BYTES);
    assert_eq!(parse_image_quota(Some("1024")), 1024);
    assert_eq!(parse_image_quota(Some(" 4096 ")), 4096);
    assert_eq!(
        parse_image_quota(Some("0")),
        0,
        "0 is a legal cap: refuse every upload"
    );
    assert_eq!(
        parse_image_quota(Some("256MiB")),
        DEFAULT_IMAGE_QUOTA_BYTES,
        "an unparseable value must fall back to the default, never to no cap"
    );
    assert_eq!(DEFAULT_IMAGE_QUOTA_BYTES, 256 * 1024 * 1024);
}

/// Over-quota upload: typed `413` naming the cap, and NOTHING stored — no
/// file, no refcount row, zero counted bytes. The quota is decided before the
/// first byte is written, which is what makes "unchanged" true rather than
/// merely likely.
#[tokio::test]
async fn over_quota_upload_is_refused_and_stores_nothing() {
    let (state, dir, _scratch) = temp_image_dir();
    let claims = claims_for("tenant-a");
    let img = make_webp_body();
    let hash = sha256_hex16(&img);
    let quota = img.len() as u64 - 1; // one byte short of fitting

    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img.clone()),
        quota,
    )
    .await;

    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "tenant image quota exceeded");
    assert_eq!(json["quota_bytes"], quota);
    assert_eq!(json["used_bytes"], 0);
    assert_eq!(json["quota_env"], IMAGE_QUOTA_ENV_VAR);

    assert!(
        !dir.join(format!("{hash}.webp")).exists(),
        "a refused upload must not write the file"
    );
    let db = state.db.lock().await;
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store.image_bytes_used("tenant-a").unwrap(),
        0,
        "a refused upload must not be counted"
    );
    let rows: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM image_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused upload must not create a refcount row");
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    cleanup(&dir);
}

/// Within quota: stored, fetchable through the backend, and counted at
/// exactly the image's byte size. The boundary is strict `>`, so
/// `used + incoming == quota` still passes.
#[tokio::test]
async fn within_quota_upload_succeeds_and_is_counted() {
    let (state, dir, _scratch) = temp_image_dir();
    let claims = claims_for("tenant-a");
    let img = make_webp_body();
    let hash = sha256_hex16(&img);

    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img.clone()),
        img.len() as u64,
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "exactly at the cap passes"
    );

    {
        let db = state.db.lock().await;
        let store = kasirmu_core::db::Store::new(&db);
        assert_eq!(
            store.image_bytes_used("tenant-a").unwrap(),
            img.len() as i64,
            "the live image bytes ARE the tenant's charge"
        );
        assert!(store.image_ref_exists("tenant-a", &hash).unwrap());
    }
    assert!(dir.join(format!("{hash}.webp")).exists());

    // A different image may use the remaining headroom but not exceed it.
    let mut img2 = img.clone();
    let last = img2.len() - 1;
    img2[last] ^= 0x01; // trailing pad byte: still a valid body, new hash
    let quota = img.len() as u64 + img2.len() as u64;
    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img2.clone()),
        quota,
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "used + incoming == quota must pass"
    );
    let db = state.db.lock().await;
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store.image_bytes_used("tenant-a").unwrap(),
        (img.len() + img2.len()) as i64
    );
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    cleanup(&dir);
}

/// Re-pushing a hash the tenant already holds must not be charged twice: the
/// bytes are already in `used`, so with zero headroom the identical re-upload
/// is still a `duplicate`, not a 413. (Without this, a retrying push
/// scheduler deadlocks against its own quota.)
#[tokio::test]
async fn re_upload_of_a_held_hash_is_not_charged_twice() {
    let (state, dir, _scratch) = temp_image_dir();
    let claims = claims_for("tenant-a");
    let img = make_webp_body();

    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img.clone()),
        img.len() as u64,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);

    // No headroom left at all — only the exists-check can let this through.
    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img.clone()),
        img.len() as u64,
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "a duplicate push is idempotent even at the cap"
    );

    let db = state.db.lock().await;
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store.image_bytes_used("tenant-a").unwrap(),
        img.len() as i64,
        "the duplicate must not double-count"
    );
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    cleanup(&dir);
}

/// **M8 (Postgres).** End-to-end through the PG arm: upload → counted → fetch
/// → foreign tenant refused → quota from PG accounting → orphan sweep.
///
/// Skipped unless a Postgres is reachable (`OZ_TEST_PG_URL`, default the dev
/// container on :15432), so the default `cargo test -p kasirmu-api image` run
/// exercises the SQLite backend only.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_backend_upload_fetch_quota_and_gc() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_img").await
    else {
        eprintln!("image PG test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // The SQLite half is the deliberately EMPTY fixture a PG deployment boots
    // with. Every assertion below fails if a handler still reads it.
    let (mut state, dir, _scratch) = temp_image_dir();
    state.pg = Some(pool.clone());
    let claims = claims_for("tenant-pg");
    let token = test_token(&state, "tenant-pg");
    let img = make_webp_body();
    let hash = sha256_hex16(&img);

    let resp = router(state.clone())
        .oneshot(image_req("PUT", "/api/v1/images", &token, img.clone()))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    assert_eq!(
        crate::pg::image_bytes_used(&pool, "tenant-pg")
            .await
            .unwrap(),
        img.len() as i64,
        "the upload must be counted on the PG spine"
    );
    assert!(
        crate::pg::image_ref_exists(&pool, "tenant-pg", &hash)
            .await
            .unwrap()
    );

    let resp = router(state.clone())
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images/{hash}"),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "a PG deployment must serve an image it stored (the pre-M8 bug 404'd here)"
    );

    // Tenant scoping is unchanged: the same hash is invisible to another tenant.
    let other = test_token(&state, "tenant-other");
    let resp = router(state.clone())
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images/{hash}"),
            &other,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Quota is enforced from the PG accounting: the tenant already holds
    // `img.len()` bytes, so a DIFFERENT image cannot fit under a smaller cap
    // (re-sending the identical body would be a duplicate, correctly allowed).
    let mut img2 = img.clone();
    // Byte 21 is the packed VP8L width-1 field: 1x1 -> 2x1 stays a
    // bounded WebP with a different hash. (Byte 16 is the chunk size;
    // flipping it makes the container malformed and the 400 wins.)
    img2[21] ^= 0x01;
    let resp = put_image_with_quota(
        state.clone(),
        claims.clone(),
        PutImageQuery::default(),
        Bytes::from(img2),
        img.len() as u64 - 1,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Orphan sweep: retire the tenant's only reference and age it past the
    // 24-hour grace, exactly what a product-retire leaves behind, then run the
    // spine half of the GC cycle (the cycle itself is runtime-tested on
    // SQLite in `image_gc_tests`).
    let client = pool.get().await.unwrap();
    client
        .execute(
            "UPDATE image_refs SET refcount = 0, updated_at = $2              WHERE tenant_id = $1 AND hash = $3",
            &[&"tenant-pg", &"2000-01-01T00:00:00.000Z", &hash],
        )
        .await
        .unwrap();
    let swept = crate::pg::gc_images(&pool, "tenant-pg", 86_400)
        .await
        .unwrap();
    assert_eq!(swept, vec![hash.clone()], "the orphan must be swept");
    assert!(
        !crate::pg::image_hash_still_referenced(&pool, &hash)
            .await
            .unwrap(),
        "no tenant references the swept hash any more"
    );
    assert_eq!(
        crate::pg::image_bytes_used(&pool, "tenant-pg")
            .await
            .unwrap(),
        0
    );
    assert!(
        crate::pg::image_ref_tenants(&pool)
            .await
            .unwrap()
            .is_empty(),
        "the throwaway database has no refs left"
    );

    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
    cleanup(&dir);
}

// ── WebP dimension bounds (decompression-bomb refusal) ───────────────
//
// The client transcodes every product/avatar image to a 512 px longest
// edge before upload, so a stored WebP declaring more than that on either
// side was never produced by the pipeline: a few dozen bytes can declare
// a 16383x16383 canvas that a tablet decoder would try to allocate
// (~1 GiB of RGBA) on display. Every header kind that carries dimensions
// (VP8 lossy, VP8L lossless, VP8X extended canvas — and the image chunk
// inside a VP8X container, whose declared size must not exceed the
// canvas) is refused at BOTH upload doors.

#[tokio::test]
async fn put_image_rejects_webp_declaring_huge_dimensions() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let bodies = [
        ("vp8 lossy", webp_vp8(16383, 16383)),
        ("vp8l lossless", webp_vp8l(16384, 16384)),
        (
            "vp8x canvas",
            webp_vp8x(1_000_000, 1_000_000, webp_vp8l(1, 1)),
        ),
        (
            "vp8x canvas small, inner frame huge",
            webp_vp8x(512, 512, webp_vp8(16383, 16383)),
        ),
        ("one side over the ceiling", webp_vp8l(513, 1)),
        ("other side over the ceiling", webp_vp8(1, 513)),
    ];
    for (name, body) in bodies {
        let resp = app
            .clone()
            .oneshot(image_req("PUT", "/api/v1/images", &token, body))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "{name}: a WebP declaring dimensions past the 512 px pipeline              ceiling must be refused, not stored"
        );
    }
    let stored = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(stored, 0, "no refused body may reach the volume");
    cleanup(&dir);
}

#[tokio::test]
async fn put_image_accepts_webp_at_the_dimension_ceiling() {
    // 512x512 is exactly what the transcode pipeline emits for a square
    // source; the boundary itself must pass for every header kind.
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    for body in [
        webp_vp8(512, 512),
        webp_vp8l(512, 512),
        webp_vp8x(512, 512, webp_vp8(512, 512)),
        webp_vp8x(512, 256, webp_vp8l(512, 256)),
    ] {
        let resp = app
            .clone()
            .oneshot(image_req("PUT", "/api/v1/images", &token, body))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }
    cleanup(&dir);
}

#[tokio::test]
async fn batch_rejects_huge_dimension_frame_and_stores_the_rest() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());
    let token = test_token(&state, "tenant-a");
    let huge = webp_vp8l(16384, 16384);
    let valid = make_webp_body();
    let mut framed = Vec::new();
    for img in [&huge, &valid] {
        framed.extend_from_slice(&(img.len() as u32).to_be_bytes());
        framed.extend_from_slice(img);
    }
    let resp = app
        .oneshot(image_req("POST", "/api/v1/images", &token, framed))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["results"][0]["status"], "rejected");
    assert!(json["results"][0]["hash"].is_null());
    assert_eq!(json["results"][1]["status"], "stored");
    cleanup(&dir);
}

// ── Legacy volume residue: serve-side gate + sweep ───────────────────

/// Plant a legacy file directly on the volume (bypassing the upload
/// doors, as a pre-dimension-gate store would hold it) plus its spine
/// row, then fetch it through the router.
async fn plant_and_fetch(body: &[u8]) -> (StatusCode, Vec<u8>) {
    let (state, dir, _scratch) = temp_image_dir();
    let hash = sha256_hex16(body);
    std::fs::write(dir.join(format!("{hash}.webp")), body).unwrap();
    {
        let db = state.db.lock().await;
        Store::new(&db)
            .ref_image("tenant-a", &hash, body.len() as i64)
            .unwrap();
    }
    let token = test_token(&state, "tenant-a");
    let app = router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/images/{hash}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

#[tokio::test]
async fn get_image_refuses_legacy_oversize_dimension_file() {
    // 16384x16384 declared canvas, tiny body: the decompression bomb a
    // pre-gate volume may still hold. Serve-side must refuse it, not
    // redistribute it to a tablet decoder.
    let (status, _) = plant_and_fetch(&webp_vp8l(16384, 16384)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_image_refuses_legacy_oversize_byte_file() {
    let mut body = make_webp_body();
    body.resize(MAX_IMAGE_BYTES + 1, 0);
    let (status, _) = plant_and_fetch(&body).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_image_refuses_hash_mismatched_file() {
    // File content does not hash to its name: not the image the spine
    // row describes, never serve it under that identity.
    let (state, dir, _scratch) = temp_image_dir();
    let hash = sha256_hex16(&make_webp_body());
    std::fs::write(dir.join(format!("{hash}.webp")), webp_vp8l(2, 2)).unwrap();
    {
        let db = state.db.lock().await;
        Store::new(&db).ref_image("tenant-a", &hash, 26).unwrap();
    }
    let token = test_token(&state, "tenant-a");
    let resp = router(state)
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/images/{hash}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn audit_image_volume_reports_and_quarantines_oversize() {
    let (dir, _scratch) = scratch_image_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let good = make_webp_body();
    let good_hash = sha256_hex16(&good);
    std::fs::write(dir.join(format!("{good_hash}.webp")), &good).unwrap();
    let bomb = webp_vp8l(16384, 16384);
    let bomb_hash = sha256_hex16(&bomb);
    std::fs::write(dir.join(format!("{bomb_hash}.webp")), &bomb).unwrap();
    std::fs::write(dir.join("not-an-image.txt"), b"junk").unwrap();

    let report = audit_image_volume(&dir, false);
    assert_eq!(report.scanned, 2);
    assert_eq!(report.ok, 1);
    assert_eq!(report.refused, vec![bomb_hash.clone()]);
    assert!(
        dir.join(format!("{bomb_hash}.webp")).exists(),
        "report mode moves nothing"
    );

    let report = audit_image_volume(&dir, true);
    assert_eq!(report.quarantined, 1);
    assert!(!dir.join(format!("{bomb_hash}.webp")).exists());
    assert!(dir.join(format!("{bomb_hash}.webp.quarantine")).exists());
    assert!(dir.join(format!("{good_hash}.webp")).exists());
}

// ── Volume audit edge cases ──────────────────────────────────────────

/// The hourly audit runs against whatever the volume holds: a missing
/// directory is an empty audit (not an error), and foreign files —
/// non-image names, invalid hash names, already-quarantined files — are ignored rather than counted as refused images.
#[test]
fn audit_image_volume_tolerates_missing_dir_and_foreign_files() {
    let (dir, _scratch) = scratch_image_dir();

    let report = audit_image_volume(&dir.join("does-not-exist"), true);
    assert_eq!(report, ImageVolumeAudit::default());

    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("README"), b"operator notes").unwrap();
    std::fs::write(dir.join("not-a-hash.webp"), make_webp_body()).unwrap();
    std::fs::write(
        dir.join("0123456789abcdef.webp.quarantine"),
        make_webp_body(),
    )
    .unwrap();

    let report = audit_image_volume(&dir, true);
    assert_eq!(report.scanned, 0, "foreign files are not scanned images");
    assert_eq!(report.ok, 0);
    assert!(report.refused.is_empty());
    assert_eq!(report.quarantined, 0);
    assert!(
        dir.join("not-a-hash.webp").exists(),
        "quarantine mode must not move files it does not own"
    );
}

/// A refused file whose quarantine rename cannot complete stays put and
/// is NOT counted as quarantined: the report must never claim a poisoned
/// file was moved when it is still in the serving directory.
#[test]
fn audit_image_volume_does_not_claim_a_failed_quarantine() {
    let (dir, _scratch) = scratch_image_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let bomb = webp_vp8l(16384, 16384);
    let bomb_hash = sha256_hex16(&bomb);
    std::fs::write(dir.join(format!("{bomb_hash}.webp")), &bomb).unwrap();
    // A directory squatting on the quarantine target makes the rename fail.
    std::fs::create_dir_all(dir.join(format!("{bomb_hash}.webp.quarantine"))).unwrap();

    let report = audit_image_volume(&dir, true);
    assert_eq!(report.scanned, 1);
    assert_eq!(report.refused, vec![bomb_hash.clone()]);
    assert_eq!(
        report.quarantined, 0,
        "a failed rename must not be reported as quarantined"
    );
    assert!(
        dir.join(format!("{bomb_hash}.webp")).exists(),
        "the refused file remains where the operator can find it"
    );
}

/// The startup quota init is idempotent by contract: the cloud server
/// calls it at boot and every later call returns the value the first one
/// fixed, so a second startup path can never move the cap mid-flight.
#[test]
fn init_image_quota_from_env_is_idempotent() {
    let first = init_image_quota_from_env();
    assert!(first > 0, "the quota cap must be a positive byte count");
    assert_eq!(init_image_quota_from_env(), first);
    assert_eq!(image_quota_bytes(), first);
}

// ── Quota accounting failure arms ────────────────────────────────────

/// The quota figure itself unreadable (the `bytes` column gone, while
/// the existence lookup still answers): the upload must fail CLOSED
/// with a 500 and store nothing. Reading an unreadable usage figure
/// as "0 bytes used" would let a broken spine mint unlimited quota.
#[tokio::test]
async fn quota_lookup_failure_fails_closed_and_stores_nothing() {
    let (state, dir, _scratch) = temp_image_dir();
    {
        let db = state.db.lock().await;
        db.execute_batch("ALTER TABLE image_refs RENAME COLUMN bytes TO bytes_gone")
            .unwrap();
    }
    let claims = claims_for("tenant-a");
    let img = make_webp_body();
    let hash = sha256_hex16(&img);
    let resp = put_image_with_quota(
        state.clone(),
        claims,
        PutImageQuery::default(),
        Bytes::from(img),
        DEFAULT_IMAGE_QUOTA_BYTES,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert!(
        json["error"]
            .as_str()
            .unwrap()
            .contains("image spine lookup failed"),
        "error must name the spine lookup: {json}"
    );
    assert!(
        !dir.join(format!("{hash}.webp")).exists(),
        "a quota lookup failure must not write the file"
    );
    cleanup(&dir);
}

/// A hand-edited spine row with negative `bytes` (the column carries
/// no CHECK) must not wrap through `as u64` into a usage figure that
/// refuses every later upload: the sum is clamped at zero, so an
/// upload that fits the cap on its own still passes.
#[tokio::test]
async fn negative_spine_bytes_do_not_brick_the_quota() {
    let (state, dir, _scratch) = temp_image_dir();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO image_refs (tenant_id, hash, refcount, bytes, updated_at) \
             VALUES ('tenant-a', 'ffffffffffffffff', 1, -1000000, '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let claims = claims_for("tenant-a");
    let img = make_webp_body();
    let resp = put_image_with_quota(
        state.clone(),
        claims,
        PutImageQuery::default(),
        Bytes::from(img.clone()),
        img.len() as u64,
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "negative stored bytes clamp to zero used, never wrap"
    );
    cleanup(&dir);
}

// ── Refcount-write failure: orphan cleanup ───────────────────────────

/// Install a trigger that makes every `image_refs` insert abort, so
/// the refcount write fails AFTER the quota lookups and the atomic
/// file store have both succeeded.
async fn break_refcount_writes(state: &AppState) {
    let db = state.db.lock().await;
    db.execute_batch(
        "CREATE TRIGGER fail_image_ref_insert BEFORE INSERT ON image_refs \
         BEGIN SELECT RAISE(ABORT, 'refcount write broken'); END;",
    )
    .unwrap();
}

/// Refcount write fails for a file THIS upload created: the orphan
/// is removed (nobody references it, and the GC grace window is the
/// only other reclaimer) and the answer is a 500 naming the refcount
/// write — never a 201 for bytes no spine row makes fetchable.
#[tokio::test]
async fn refcount_failure_removes_the_orphan_it_created() {
    let (state, dir, _scratch) = temp_image_dir();
    break_refcount_writes(&state).await;
    let token = test_token(&state, "tenant-a");
    let img = make_webp_body();
    let hash = sha256_hex16(&img);
    let resp = router(state)
        .oneshot(image_req("PUT", "/api/v1/images", &token, img))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert!(
        json["error"]
            .as_str()
            .unwrap()
            .contains("image refcount write failed"),
        "error must name the refcount write: {json}"
    );
    assert!(
        !dir.join(format!("{hash}.webp")).exists(),
        "the orphan file this upload created must be removed"
    );
    cleanup(&dir);
}

/// Refcount write fails for a DUPLICATE file (already on the volume,
/// e.g. another tenant's copy of the same content-addressed bytes):
/// the shared file must NOT be removed — this upload did not create
/// it, and deleting it would break the tenant still serving it.
#[tokio::test]
async fn refcount_failure_keeps_a_pre_existing_duplicate_file() {
    let (state, dir, _scratch) = temp_image_dir();
    let img = make_webp_body();
    let hash = sha256_hex16(&img);
    std::fs::write(dir.join(format!("{hash}.webp")), &img).unwrap();
    break_refcount_writes(&state).await;
    let token = test_token(&state, "tenant-a");
    let resp = router(state)
        .oneshot(image_req("PUT", "/api/v1/images", &token, img.clone()))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        std::fs::read(dir.join(format!("{hash}.webp"))).unwrap(),
        img,
        "a pre-existing duplicate file must survive a failed refcount write"
    );
    cleanup(&dir);
}

// ── Foreign volume entries ───────────────────────────────────────────

/// A directory squatting on `{hash}.webp` (a botched restore, a stray
/// `mkdir`): the spine row exists, but there are no servable bytes.
/// The single fetch is a uniform 404 and the pack skips the frame —
/// never a 500, never a panic on the read error.
#[tokio::test]
async fn directory_squatting_on_an_image_name_is_not_served() {
    let (state, dir, _scratch) = temp_image_dir();
    let img = make_webp_body();
    let hash = sha256_hex16(&img);
    std::fs::create_dir_all(dir.join(format!("{hash}.webp"))).unwrap();
    {
        let db = state.db.lock().await;
        Store::new(&db)
            .ref_image("tenant-a", &hash, img.len() as i64)
            .unwrap();
    }
    let token = test_token(&state, "tenant-a");
    let resp = router(state.clone())
        .oneshot(image_req(
            "GET",
            &format!("/api/v1/images/{hash}"),
            &token,
            Vec::new(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = get_pack(&state, "tenant-a", &[&hash]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty(), "a directory contributes no pack frame");
    cleanup(&dir);
}

/// The volume audit walks whatever the directory holds, including a
/// filename that is not valid UTF-8: such an entry is foreign (it
/// cannot be a `{hash16}.webp` the store wrote) and is ignored, not
/// counted as a refused image and never quarantined.
#[cfg(unix)]
#[test]
fn audit_image_volume_ignores_non_utf8_filenames() {
    use std::os::unix::ffi::OsStringExt;
    let (dir, _scratch) = scratch_image_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let foreign = std::ffi::OsString::from_vec(vec![0xff, 0xfe, b'.', b'w', b'e', b'b', b'p']);
    // APFS refuses to create a non-UTF-8 name at all (EILSEQ); the
    // arm exists for the Linux cloud volume, where ext4 allows it.
    if std::fs::write(dir.join(&foreign), make_webp_body()).is_err() {
        return;
    }
    let good = make_webp_body();
    let good_hash = sha256_hex16(&good);
    std::fs::write(dir.join(format!("{good_hash}.webp")), &good).unwrap();

    let report = audit_image_volume(&dir, true);
    assert_eq!(report.scanned, 1, "only the real image is scanned");
    assert_eq!(report.ok, 1);
    assert!(report.refused.is_empty());
    assert_eq!(report.quarantined, 0);
    assert!(
        dir.join(&foreign).exists(),
        "quarantine mode must not move a foreign file"
    );
}

// ── ADR-87 D8: `images:batch` alias through the real router ─────────

/// Paired-terminal image push, end to end: a terminal-preset scoped
/// token (terminal identity + `TERMINAL_PRESET`, the shape the
/// client-credentials mint produces) posts a batch to the alias path
/// the push client uses and succeeds; a scoped token without
/// `products:upload_images` is refused 403 naming the key; a legacy
/// token still succeeds on this loopback-shaped mount.
#[tokio::test]
async fn batch_alias_terminal_preset_scoped_and_legacy() {
    let (state, dir, _scratch) = temp_image_dir();
    let app = router(state.clone());

    let img = make_webp_body();
    let mut batch = Vec::new();
    batch.extend_from_slice(&(img.len() as u32).to_be_bytes());
    batch.extend_from_slice(&img);

    let post_batch = |token: String| {
        let app = app.clone();
        let batch = batch.clone();
        async move {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/images:batch")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::from(batch))
                    .unwrap(),
            )
            .await
            .unwrap()
        }
    };

    // Scoped without the upload key: 403 naming exactly it.
    let denied = crate::auth::create_token_full(
        "catalogue-reader",
        Some(1),
        Some("tenant-a"),
        None,
        Some(&["products:read".to_string()]),
        Some(&state.api_secret),
    )
    .unwrap()
    .token;
    let resp = post_batch(denied).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(
        json["required"],
        serde_json::json!(["products:upload_images"])
    );

    // Terminal-preset token with terminal identity: batch lands.
    let terminal_keys: Vec<String> = crate::read_tiers::TERMINAL_PRESET
        .iter()
        .map(|k| k.to_string())
        .collect();
    let terminal = crate::auth::create_token_full(
        "pos-terminal",
        Some(1),
        Some("tenant-a"),
        Some("term-1"),
        Some(&terminal_keys),
        Some(&state.api_secret),
    )
    .unwrap()
    .token;
    let resp = post_batch(terminal).await;
    assert_eq!(resp.status(), StatusCode::CREATED, "terminal batch push");
    let json = body_json(resp).await;
    assert_eq!(json["results"][0]["status"], "stored");

    // Legacy token (no permissions claim) on the loopback mount:
    // same bytes, content-addressed duplicate, still 201.
    let legacy = test_token(&state, "tenant-a");
    let resp = post_batch(legacy).await;
    assert_eq!(resp.status(), StatusCode::CREATED, "legacy batch push");
    let json = body_json(resp).await;
    assert_eq!(json["results"][0]["status"], "duplicate");

    cleanup(&dir);
}

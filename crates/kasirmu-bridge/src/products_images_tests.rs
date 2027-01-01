//! Tests for product image ingest pipeline (spec 0046b §3.3).
//!
//! Covers the pure helpers that don't need a Tauri runtime: magic-byte
//! sniffing, the WebP transcode pipeline (size/dimension caps, adaptive
//! quality, format rejection), and the 16-hex content hash.

use super::*;
use image::GenericImageView;

/// Build a small solid-colour PNG and return its bytes.
fn tiny_png_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 50, 50, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Build a solid-colour JPEG and return its bytes.
fn tiny_jpeg_bytes() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(64, 64, image::Rgb([120, 200, 90]));
    let mut out = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut out),
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    out
}

#[test]
fn sniff_detects_png() {
    let bytes = tiny_png_bytes();
    assert_eq!(sniff_format(&bytes), Ok("png"));
}

#[test]
fn sniff_detects_jpeg() {
    let bytes = tiny_jpeg_bytes();
    assert_eq!(sniff_format(&bytes), Ok("jpeg"));
}

#[test]
fn sniff_rejects_unknown_format() {
    let bytes = b"GIF89a..........."; // GIF magic — not allowed
    assert!(sniff_format(bytes).is_err());
}

#[test]
fn sniff_rejects_short_input() {
    assert!(sniff_format(b"tiny").is_err());
}

#[test]
fn sniff_accepts_webp_header() {
    // RIFF....WEBP header
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&[0u8; 4]);
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(&[0u8; 8]);
    assert_eq!(sniff_format(&bytes), Ok("webp"));
}

#[test]
fn transcode_png_to_webp_under_caps() {
    let bytes = tiny_png_bytes();
    let webp = transcode_to_webp(&bytes).unwrap();
    // Must be a WebP file, ≤ 512px, and under the hard reject cap.
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "webp too large: {}",
        webp.len()
    );
    assert_ne!(webp, [] as [u8; 0]);
}

#[test]
fn transcode_jpeg_to_webp_under_caps() {
    let bytes = tiny_jpeg_bytes();
    let webp = transcode_to_webp(&bytes).unwrap();
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(webp.len() <= SIZE_HARD_REJECT);
}

#[test]
fn transcode_rejects_oversized_input() {
    // A 5000x5000 all-black PNG would exceed MAX_DIMENSION.
    let img = image::RgbaImage::new(5000, 5000);
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    // 5000*5000 = 25M pixels > 16.7M cap → rejected
    let err = transcode_to_webp(&out).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
}

#[test]
fn transcode_rejects_garbage_bytes() {
    let garbage = vec![0x00u8; 512];
    let err = transcode_to_webp(&garbage).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
}

#[test]
fn transcode_preserves_aspect_ratio_within_512() {
    // 1024x512 input → 512x256 output (longest edge 512)
    let img = image::RgbaImage::from_fn(1024, 512, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 0, 255])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let webp = transcode_to_webp(&out).unwrap();

    // Decode the resulting WebP to verify dimensions
    let decoded = image::load_from_memory(&webp).unwrap();
    let (w, h) = decoded.dimensions();
    assert_eq!(w, 512);
    assert_eq!(h, 256);
}

#[test]
fn sha256_hex16_is_stable_and_16_chars() {
    let hash = sha256_hex16(b"hello world");
    assert_eq!(hash.len(), 16);
    // Deterministic
    assert_eq!(hash, sha256_hex16(b"hello world"));
    // Different input → different hash
    assert_ne!(hash, sha256_hex16(b"hello worlD"));
    // All lowercase hex
    assert!(
        hash.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

// ── State-transition refusals (coverage slice 3) ─────────────────────

#[tokio::test]
async fn ingest_refuses_empty_missing_and_garbage_source() {
    let dir = std::env::temp_dir();
    assert!(matches!(
        ingest_to_store("", &dir).await.unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(matches!(
        ingest_to_store("/nonexistent/nope.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    let garbage = dir.join("kasirmu-bridge-garbage-image.bin");
    std::fs::write(&garbage, vec![0x47u8; 256]).unwrap();
    let err = ingest_to_store(garbage.to_str().unwrap(), &dir)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let _ = std::fs::remove_file(&garbage);
}

#[tokio::test]
async fn ingest_refuses_oversized_file_before_sniffing() {
    let dir = std::env::temp_dir();
    let big = dir.join("kasirmu-bridge-oversized-image.bin");
    std::fs::write(&big, vec![0x89u8; (MAX_INPUT_BYTES as usize) + 1]).unwrap();
    let err = ingest_to_store(big.to_str().unwrap(), &dir)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );
    let _ = std::fs::remove_file(&big);
}

/// The source path is caller-controlled: ingest must refuse anything
/// that is not a regular file BEFORE opening it (opening a FIFO blocks
/// until a writer appears; reading a device like /dev/zero never
/// ends), and must refuse an oversize file from its metadata without
/// reading it — a sparse file far past the cap, made unreadable here
/// so only a metadata-first check can report the size refusal.
#[tokio::test]
async fn ingest_refuses_non_regular_and_sparse_oversize_sources() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-bounded");
    let root = scratch.path().join("media");

    // A directory is not a regular file.
    let err = ingest_to_store(scratch.path().to_str().unwrap(), &root)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
        "directory: {err:?}"
    );

    // A sparse file one byte past the cap, unreadable: the refusal
    // must come from metadata, before any read is attempted.
    let sparse = scratch.path().join("sparse.png");
    {
        let file = std::fs::File::create(&sparse).unwrap();
        file.set_len(MAX_INPUT_BYTES + 1).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&sparse, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    let err = ingest_to_store(sparse.to_str().unwrap(), &root)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "sparse oversize must refuse on size before reading: {err:?}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&sparse, std::fs::Permissions::from_mode(0o600));
    }

    // Device and FIFO sources are refused without opening them; the
    // timeout proves the FIFO open never blocks the ingest.
    #[cfg(unix)]
    {
        let err = ingest_to_store("/dev/null", &root).await.unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
            "device: {err:?}"
        );
        let fifo = scratch.path().join("source.fifo");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo available on unix test hosts");
        assert!(made.success(), "mkfifo fixture");
        let err = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            ingest_to_store(fifo.to_str().unwrap(), &root),
        )
        .await
        .expect("ingest must not block opening a FIFO")
        .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
            "fifo: {err:?}"
        );
    }
}

#[tokio::test]
async fn set_image_refuses_bad_slot_and_without_permission() {
    let bridge = crate::testing::TestBridge::new();
    let dir = std::env::temp_dir();
    let token = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    for slot in [0, 6, -1] {
        let err = set_image_scoped(&bridge.ctx(), &token, "p1", slot, "x.png", &dir)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("slot must be")),
            "slot {slot}: {err:?}"
        );
    }
    let read_token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(matches!(
        set_image_scoped(&bridge.ctx(), &read_token, "p1", 1, "x.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        clear_image_scoped(&bridge.ctx(), &read_token, "p1", 1)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        set_image_scoped(&bridge.ctx(), "bogus", "p1", 1, "x.png", &dir)
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
}

#[tokio::test]
async fn list_and_clear_images_unknown_product() {
    let bridge = crate::testing::TestBridge::new();
    let read_token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    // Unknown product lists empty or refuses in core — never invents rows.
    match list_images_scoped(&bridge.ctx(), &read_token, "no-such-product").await {
        Ok(images) => assert!(images.is_empty()),
        Err(e) => assert!(matches!(e, BridgeError::Core { .. }), "{e:?}"),
    }
    let update_token = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    // Clearing an unassigned slot is refused or a no-op, never a panic.
    let _ = clear_image_scoped(&bridge.ctx(), &update_token, "no-such-product", 1).await;
}

// ── term15: ingest success/dedupe, set/list/clear, type refusals ────

fn term15_write_source(dir: &std::path::Path, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_string()
}

#[tokio::test]
async fn term15_ingest_stores_content_addressed_and_dedupes() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-term15");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    let ingested = ingest_to_store(&source, &root).await.unwrap();
    assert_eq!(ingested.hash16.len(), 16);
    let stored = root
        .join("images")
        .join(format!("{}.webp", ingested.hash16));
    let bytes = std::fs::read(&stored).unwrap();
    assert_eq!(bytes.len(), ingested.byte_len);
    assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP");
    assert_eq!(ingested.hash16, sha256_hex16(&bytes));

    // Dedupe hit: the existing file is left alone, byte for byte.
    std::fs::write(&stored, b"sentinel").unwrap();
    let again = ingest_to_store(&source, &root).await.unwrap();
    assert_eq!(again.hash16, ingested.hash16);
    assert_eq!(again.byte_len, ingested.byte_len);
    assert_eq!(std::fs::read(&stored).unwrap(), b"sentinel");
}

#[tokio::test]
async fn term15_ingest_refuses_directory_and_unwritable_root() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-term15-refuse");
    // A directory is not a readable image file.
    let err = ingest_to_store(scratch.path().to_str().unwrap(), scratch.path())
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    // A media root that is a plain file cannot host images/: Internal.
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let file_root = scratch.path().join("not-a-dir");
    std::fs::write(&file_root, b"x").unwrap();
    let err = ingest_to_store(&source, &file_root).await.unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("creating image store dir")),
        "{err:?}"
    );
}

#[tokio::test]
async fn term15_set_list_clear_image_round_trip() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version)
             VALUES ('prod-term15', 'SKU-15', 'Product 15', 1000, 'IDR', 'retail', 1)",
            [],
        )
        .unwrap();
    }
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-term15-rt");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    let hash = set_image_scoped(&ctx, &update, "prod-term15", 1, &source, &root)
        .await
        .unwrap();
    assert_eq!(hash.len(), 16);
    let images = list_images_scoped(&ctx, &read, "prod-term15")
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].slot, 1);
    assert_eq!(images[0].hash, hash);

    // A second slot lists after the first, ordered by slot.
    let hash2 = set_image_scoped(&ctx, &update, "prod-term15", 2, &source, &root)
        .await
        .unwrap();
    assert_eq!(hash2, hash, "same source dedupes to the same hash");
    let images = list_images_scoped(&ctx, &read, "prod-term15")
        .await
        .unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[1].slot, 2);

    // Read-only token cannot clear; the assignment survives the refusal.
    assert!(matches!(
        clear_image_scoped(&ctx, &read, "prod-term15", 2).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(
        list_images_scoped(&ctx, &read, "prod-term15")
            .await
            .unwrap()
            .len(),
        2
    );

    clear_image_scoped(&ctx, &update, "prod-term15", 2)
        .await
        .unwrap();
    let images = list_images_scoped(&ctx, &read, "prod-term15")
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].slot, 1);
}

#[tokio::test]
async fn term15_set_image_unknown_product_refuses_without_assignment() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-term15-unknown");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    let err = set_image_scoped(&ctx, &update, "prod-ghost-15", 1, &source, &root)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
        "{err:?}"
    );
    let images = list_images_scoped(&ctx, &read, "prod-ghost-15")
        .await
        .unwrap_or_default();
    assert!(images.is_empty(), "a refused assignment leaves no rows");
}

#[test]
fn term15_sniff_and_transcode_type_and_dimension_refusals() {
    // RIFF container that is not WebP (a WAV header) is refused.
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&[0u8; 4]);
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(&[0u8; 8]);
    assert!(sniff_format(&wav).is_err());
    // Exactly at the header floor with unknown magic is refused, and a
    // JPEG prefix one byte short of the floor is refused as too small.
    assert!(sniff_format(&[0u8; 12]).is_err());
    assert!(sniff_format(&[0xFF, 0xD8, 0xFF]).is_err());

    // Height alone over the dimension cap refuses before decode.
    let img = image::RgbaImage::new(8, MAX_DIMENSION + 1);
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let err = transcode_to_webp(&out).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceed max")),
        "{err:?}"
    );

    // Sniff-valid but undecodable bytes refuse in transcode.
    let mut fake_png = vec![0x89, 0x50, 0x4E, 0x47];
    fake_png.extend_from_slice(&[0u8; 64]);
    assert_eq!(sniff_format(&fake_png), Ok("png"));
    assert!(matches!(
        transcode_to_webp(&fake_png).unwrap_err(),
        BridgeError::Invalid(_)
    ));
}

#[test]
fn term15_transcode_tall_and_webp_inputs() {
    // Tall input: height is the longest edge and caps at 512.
    let img = image::RgbaImage::from_pixel(256, 1024, image::Rgba([10, 20, 30, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let webp = transcode_to_webp(&out).unwrap();
    let decoded = image::load_from_memory(&webp).unwrap();
    assert_eq!(decoded.dimensions(), (128, 512));

    // A WebP input re-transcodes to a valid WebP under the caps.
    let again = transcode_to_webp(&webp).unwrap();
    assert!(again.starts_with(b"RIFF") && &again[8..12] == b"WEBP");
    assert!(again.len() <= SIZE_HARD_REJECT);
}

// ── Slice 25a: image doors — store faults, broken tables, FS faults ──
//
// The set/clear/list doors each carry their own store-lock mapping;
// a poisoned lock must fault as Internal, never as an empty list or
// a clear that silently did nothing. The ingest half must never
// claim a content-addressed file is stored when the destination is
// a directory, and a failed temp write/rename must not strand the
// temp file. A noisy image that cannot reach the size cap at the
// floor quality refuses instead of storing an over-cap WebP.

fn s25a_seed_image_product(bridge: &crate::testing::TestBridge, id: &str, sku: &str) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version)
         VALUES (?1, ?2, 'Image Product', 1000, 'IDR', 'retail', 1)",
        rusqlite::params![id, sku],
    )
    .unwrap();
}

fn s25a_store_count(bridge: &crate::testing::TestBridge, sql: &str) -> i64 {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn s25a_poisoned_store_lock_refuses_every_image_door() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s25a-poison", "SKU-S25A-IMG");
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s25a-poison");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    // Control: assignment lands and lists before the fault.
    let hash = set_image_scoped(&ctx, &update, "prod-s25a-poison", 1, &source, &root)
        .await
        .unwrap();
    assert_eq!(
        list_images_scoped(&ctx, &read, "prod-s25a-poison")
            .await
            .unwrap()
            .len(),
        1
    );

    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("store lock");
        panic!("s25a deliberate poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    for (door, res) in [
        (
            "list",
            list_images_scoped(&ctx, &read, "prod-s25a-poison")
                .await
                .map(|_| ()),
        ),
        (
            "clear",
            clear_image_scoped(&ctx, &update, "prod-s25a-poison", 1).await,
        ),
        (
            "set",
            set_image_scoped(&ctx, &update, "prod-s25a-poison", 2, &source, &root)
                .await
                .map(|_| ()),
        ),
    ] {
        match res {
            Err(BridgeError::Internal(msg)) => {
                assert!(msg.contains("store db lock"), "{door}: {msg}")
            }
            other => panic!("{door}: a poisoned store lock must fault, got {other:?}"),
        }
    }

    // Nothing moved behind the fault: read the store file directly,
    // since its mutex is the poisoned one. The set door ingested
    // (content-addressed file already existed) but assigned nothing
    // and queued nothing new.
    let path = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        count("SELECT COUNT(*) FROM product_images WHERE product_id = 'prod-s25a-poison'"),
        1,
        "the refused clear/set leave the one assignment standing"
    );
    assert_eq!(
        count(
            "SELECT COUNT(*) FROM product_images WHERE product_id = 'prod-s25a-poison' AND slot = 2"
        ),
        0,
        "the refused set assigns no second slot"
    );
    assert_eq!(
        count(&format!(
            "SELECT COUNT(*) FROM image_push_queue WHERE hash = '{hash}'"
        )),
        1,
        "only the control set queued a push"
    );
}

#[tokio::test]
async fn s25a_broken_image_tables_refuse_not_empty_or_assigned() {
    // product_images gone: list/clear/set fault as Db. The set
    // queues its push BEFORE assigning (so an assignment can never
    // exist without its sync bookkeeping), so the refused set
    // leaves one orphan queue row for a content-addressed blob —
    // a wasted upload, never an unsyncable assignment.
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s25a-broken", "SKU-S25A-BROKEN");
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s25a-broken");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE product_images;")
            .unwrap();
    }
    for (door, res) in [
        (
            "list",
            list_images_scoped(&ctx, &read, "prod-s25a-broken")
                .await
                .map(|_| ()),
        ),
        (
            "clear",
            clear_image_scoped(&ctx, &update, "prod-s25a-broken", 1).await,
        ),
        (
            "set",
            set_image_scoped(&ctx, &update, "prod-s25a-broken", 1, &source, &root)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(
                res,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door} without product_images must surface as Db, got {res:?}"
        );
    }
    assert_eq!(
        s25a_store_count(&bridge, "SELECT COUNT(*) FROM image_push_queue"),
        1,
        "the push bookkeeping precedes the assignment; the orphan row is the deliberate cost"
    );

    // image_push_queue gone: the set must refuse WITHOUT leaving an
    // assignment that will never sync to the cloud — and a refused
    // REPLACEMENT must leave the previous assignment standing, not
    // clear the slot the operator was told still holds the old photo.
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s25a-noqueue", "SKU-S25A-NOQUEUE");
    let ctx = bridge.ctx();
    let first = set_image_scoped(&ctx, &update, "prod-s25a-noqueue", 1, &source, &root)
        .await
        .unwrap();
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE image_push_queue;").unwrap();
    }
    let other = term15_write_source(scratch.path(), "other.jpg", &tiny_jpeg_bytes());
    let err = set_image_scoped(&ctx, &update, "prod-s25a-noqueue", 1, &other, &root)
        .await
        .expect_err("a set that cannot queue its push must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "broken image_push_queue surfaces as Db, got {err:?}"
    );
    let images = list_images_scoped(&ctx, &read, "prod-s25a-noqueue")
        .await
        .unwrap();
    assert_eq!(images.len(), 1, "the previous assignment survives");
    assert_eq!(
        images[0].hash, first,
        "a refused replacement restores the previous hash, never the unsyncable new one"
    );
    // Same for a slot that was empty: refused set leaves it empty.
    let err = set_image_scoped(&ctx, &update, "prod-s25a-noqueue", 2, &other, &root)
        .await
        .expect_err("a set that cannot queue its push must refuse");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    assert_eq!(
        list_images_scoped(&ctx, &read, "prod-s25a-noqueue")
            .await
            .unwrap()
            .len(),
        1,
        "a refused set on an empty slot leaves no unsyncable assignment behind"
    );
}

#[tokio::test]
async fn s25a_ingest_refuses_directory_at_destination_and_cleans_temp() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s25a-fs");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    // Learn the content hash from a clean ingest into a probe root.
    let probe_root = scratch.path().join("probe");
    let ingested = ingest_to_store(&source, &probe_root).await.unwrap();
    let hash = ingested.hash16.clone();

    // A directory squatting at {hash}.webp is not a dedupe hit: the
    // bytes are NOT stored there, so ingest must refuse rather than
    // hand back a hash that resolves to a directory.
    let root = scratch.path().join("media-dir-dest");
    std::fs::create_dir_all(root.join("images").join(format!("{hash}.webp"))).unwrap();
    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("a directory at the destination must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("not a regular file")),
        "directory destination refuses as Internal naming it, got {err:?}"
    );

    // Slice 26a: the temp name is unique per ingest and created
    // with create_new, so debris squatting at the legacy predictable
    // temp path — a directory, or a symlink to /dev/full — neither
    // blocks the ingest nor is written through or removed.
    let root = scratch.path().join("media-temp-dir");
    let legacy_temp = root.join("images").join(format!(".{hash}.tmp"));
    std::fs::create_dir_all(&legacy_temp).unwrap();
    let ingested = ingest_to_store(&source, &root)
        .await
        .expect("debris at the legacy temp path must not block the ingest");
    assert_eq!(ingested.hash16, hash);
    assert!(legacy_temp.is_dir(), "the planted directory is left alone");
    assert!(
        root.join("images").join(format!("{hash}.webp")).exists(),
        "the destination lands past the planted debris"
    );

    #[cfg(unix)]
    {
        let root = scratch.path().join("media-dev-full");
        let images = root.join("images");
        std::fs::create_dir_all(&images).unwrap();
        let temp = images.join(format!(".{hash}.tmp"));
        std::os::unix::fs::symlink("/dev/full", &temp).unwrap();
        let ingested = ingest_to_store(&source, &root)
            .await
            .expect("a planted /dev/full temp symlink must not hijack the ingest");
        assert_eq!(ingested.hash16, hash);
        assert!(
            std::fs::symlink_metadata(&temp)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the planted link is left alone"
        );
        assert!(images.join(format!("{hash}.webp")).exists());
    }

    // A read-only images/ refuses at temp creation as Internal,
    // and no destination file appears.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch.path().join("media-readonly");
        let images = root.join("images");
        std::fs::create_dir_all(&images).unwrap();
        std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o555)).unwrap();
        let err = ingest_to_store(&source, &root)
            .await
            .expect_err("a read-only images dir must refuse");
        std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("creating temp file")),
            "read-only images dir refuses as Internal naming temp creation, got {err:?}"
        );
        assert!(
            !images.join(format!("{hash}.webp")).exists(),
            "no destination file appears past a refused ingest"
        );
        assert_eq!(
            std::fs::read_dir(&images).unwrap().count(),
            0,
            "a refused temp creation strands nothing"
        );
    }
}

#[test]
fn s25a_transcode_refuses_noise_that_cannot_reach_the_size_cap() {
    // Deterministic per-pixel noise: WebP at the floor quality
    // still cannot squeeze 512x512 of entropy under the 48 KiB cap,
    // so every adaptive tier is tried and the transcode refuses
    // instead of storing an over-cap image.
    let mut state: u32 = 0x2545_F491;
    let img = image::RgbaImage::from_fn(512, 512, |_, _| {
        // xorshift32 — deterministic, no rand dependency.
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        image::Rgba([
            (state >> 24) as u8,
            (state >> 16) as u8,
            (state >> 8) as u8,
            255,
        ])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let err = transcode_to_webp(&out).expect_err("noise over the cap must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("even at quality")),
        "over-cap noise refuses naming the floor quality, got {err:?}"
    );
}

#[tokio::test]
async fn s25a_image_doors_exact_gates_and_slot_bounds() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s25a-gates", "SKU-S25A-GATES");
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s25a-gates");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    // Slot 5 is the last valid slot and lands; slot 6 refuses
    // before the source is even read (a missing source still gets
    // the slot refusal, proving the gate order).
    set_image_scoped(&ctx, &update, "prod-s25a-gates", 5, &source, &root)
        .await
        .unwrap();
    let err = set_image_scoped(
        &ctx,
        &update,
        "prod-s25a-gates",
        6,
        "/nonexistent/nope.png",
        &root,
    )
    .await
    .expect_err("slot 6 must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("slot must be")),
        "slot refusal precedes the source read, got {err:?}"
    );

    // Exact gates: update cannot list, read cannot set or clear,
    // and bogus tokens are InvalidSession on every door.
    assert!(matches!(
        list_images_scoped(&ctx, &update, "prod-s25a-gates").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        clear_image_scoped(&ctx, "bogus", "prod-s25a-gates", 5).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_images_scoped(&ctx, "bogus", "prod-s25a-gates").await,
        Err(BridgeError::InvalidSession)
    ));
    // The assignment survived every refusal above.
    let images = list_images_scoped(&ctx, &read, "prod-s25a-gates")
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].slot, 5);
}

#[test]
fn s25a_transcode_refuses_header_valid_but_undecodable_png() {
    // A PNG whose IHDR parses (dimensions read fine) but whose
    // pixel data is corrupt: the dimension gate passes and the
    // decode itself must refuse as Invalid, never panic or store.
    let mut corrupt = tiny_png_bytes();
    let idat = corrupt
        .windows(4)
        .position(|w| w == b"IDAT")
        .expect("tiny PNG carries an IDAT chunk");
    for byte in &mut corrupt[idat + 4..idat + 24] {
        *byte = 0;
    }
    assert_eq!(sniff_format(&corrupt), Ok("png"));
    let err = transcode_to_webp(&corrupt).expect_err("corrupt PNG must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("decoding image")),
        "undecodable bytes refuse at decode, got {err:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn s25a_ingest_refuses_unreadable_regular_file() {
    use std::os::unix::fs::PermissionsExt;
    // Metadata succeeds on a chmod-000 regular file; the open is
    // what refuses, as Invalid naming the read — before any sniff.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s25a-unreadable");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o000)).unwrap();
    let root = scratch.path().join("media");
    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("an unreadable source must refuse");
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("reading source file")),
        "unreadable source refuses as Invalid naming the read, got {err:?}"
    );
    assert!(
        !root.join("images").exists(),
        "nothing is stored past a refused read"
    );
}

// ── Slice 26a: ingest filesystem doors — planted links, races, faults ──
//
// The temp path used to be the predictable `.{hash16}.tmp`, opened
// with File::create: a symlink planted there was followed, so the
// ingest truncated and overwrote whatever it pointed at before
// renaming the link itself onto the destination, and two concurrent
// ingests of the same image wrote one shared temp file. The
// destination check also followed links, so a symlink squatting at
// {hash16}.webp counted as a dedupe hit for bytes stored elsewhere.

#[cfg(unix)]
#[tokio::test]
async fn s26a_ingest_never_follows_a_planted_temp_symlink() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s26a-temp-link");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let probe_root = scratch.path().join("probe");
    let hash = ingest_to_store(&source, &probe_root).await.unwrap().hash16;

    // A symlink at the legacy predictable temp path, pointing at a
    // file the ingest has no business touching.
    let root = scratch.path().join("media");
    let images = root.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let victim = scratch.path().join("victim.txt");
    std::fs::write(&victim, b"do not overwrite").unwrap();
    let planted = images.join(format!(".{hash}.tmp"));
    std::os::unix::fs::symlink(&victim, &planted).unwrap();

    let ingested = ingest_to_store(&source, &root)
        .await
        .expect("a planted temp symlink must not block or hijack the ingest");
    assert_eq!(ingested.hash16, hash);
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"do not overwrite",
        "the symlink target is never written through"
    );
    assert!(
        std::fs::symlink_metadata(&planted)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the planted link itself is left alone"
    );
    let stored = std::fs::read(images.join(format!("{hash}.webp"))).unwrap();
    assert_eq!(sha256_hex16(&stored), hash);

    // The source side stays permissive: a picker path that is a
    // symlink to a regular image still ingests.
    let linked_source = scratch.path().join("linked-source.png");
    std::os::unix::fs::symlink(&source, &linked_source).unwrap();
    let root2 = scratch.path().join("media-linked-source");
    let ingested = ingest_to_store(linked_source.to_str().unwrap(), &root2)
        .await
        .expect("a symlinked source image still ingests");
    assert_eq!(ingested.hash16, hash);
}

#[tokio::test]
async fn s26a_concurrent_ingests_of_one_image_all_land() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s26a-concurrent");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");

    // The same image ingested from several doors at once (product
    // slot + avatar, a double-tap): every caller succeeds with the
    // same hash, and no temp file is stranded.
    let mut handles = Vec::new();
    for _ in 0..8 {
        let source = source.clone();
        let root = root.clone();
        handles.push(tokio::spawn(async move {
            ingest_to_store(&source, &root).await
        }));
    }
    let mut hashes = Vec::new();
    for handle in handles {
        let ingested = handle
            .await
            .expect("ingest task must not panic")
            .expect("every concurrent ingest of one image lands");
        hashes.push(ingested.hash16);
    }
    assert!(hashes.iter().all(|h| h == &hashes[0]), "{hashes:?}");
    let images = root.join("images");
    let stored = std::fs::read(images.join(format!("{}.webp", hashes[0]))).unwrap();
    assert_eq!(sha256_hex16(&stored), hashes[0]);
    let leftovers: Vec<String> = std::fs::read_dir(&images)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "no temp files stranded: {leftovers:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn s26a_ingest_refuses_a_symlink_at_the_destination() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s26a-dest-link");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let probe_root = scratch.path().join("probe");
    let hash = ingest_to_store(&source, &probe_root).await.unwrap().hash16;

    // A symlink squatting at {hash}.webp, pointing at a regular
    // file: the bytes are not stored at the destination, so this
    // is not a dedupe hit and the ingest must refuse rather than
    // hand back a hash that resolves through the link.
    let root = scratch.path().join("media");
    let images = root.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let victim = scratch.path().join("elsewhere.bin");
    std::fs::write(&victim, b"not the image").unwrap();
    let dest = images.join(format!("{hash}.webp"));
    std::os::unix::fs::symlink(&victim, &dest).unwrap();

    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("a symlink at the destination must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("not a regular file")),
        "symlink destination refuses as Internal naming it, got {err:?}"
    );
    assert_eq!(std::fs::read(&victim).unwrap(), b"not the image");
    assert!(
        std::fs::symlink_metadata(&dest)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the refused ingest leaves the link in place for the operator"
    );

    // A dangling symlink is refused the same way, not silently
    // replaced by the rename.
    let root = scratch.path().join("media-dangling");
    let images = root.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let dest = images.join(format!("{hash}.webp"));
    std::os::unix::fs::symlink(scratch.path().join("missing.bin"), &dest).unwrap();
    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("a dangling symlink at the destination must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("not a regular file")),
        "dangling symlink destination refuses as Internal, got {err:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn s26a_ingest_destination_metadata_fault_is_internal() {
    use std::os::unix::fs::PermissionsExt;
    // images/ exists but cannot be searched: checking the
    // destination faults with something other than NotFound, which
    // must surface as Internal — never as "not stored yet, write
    // blind" and never as a claimed dedupe hit.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s26a-dest-meta");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");
    let images = root.join("images");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o000)).unwrap();
    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("an unsearchable images dir must refuse");
    std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("checking image store destination")),
        "destination metadata fault refuses as Internal naming the check, got {err:?}"
    );
    assert_eq!(
        std::fs::read_dir(&images).unwrap().count(),
        0,
        "nothing is stored past the refused check"
    );
}

#[tokio::test]
async fn s26a_clear_refuses_out_of_range_slots_and_ghost_product() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s26a-clear", "SKU-S26A-CLEAR");
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s26a-clear");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");
    set_image_scoped(&ctx, &update, "prod-s26a-clear", 1, &source, &root)
        .await
        .unwrap();

    // The clear door carries no slot check of its own, so the core
    // refusal is the invariant: out-of-range slots fault as
    // Validation and the standing assignment survives.
    for slot in [0, 6, -1] {
        let err = clear_image_scoped(&ctx, &update, "prod-s26a-clear", slot)
            .await
            .expect_err("out-of-range clear slot must refuse");
        assert!(
            matches!(
                err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    ..
                }
            ),
            "slot {slot} must refuse as Validation, got {err:?}"
        );
    }
    assert_eq!(
        list_images_scoped(&ctx, &read, "prod-s26a-clear")
            .await
            .unwrap()
            .len(),
        1,
        "refused clears leave the assignment standing"
    );

    // A ghost product is NotFound on clear and an empty list on
    // read — pinned exactly, not "either is fine".
    let err = clear_image_scoped(&ctx, &update, "prod-s26a-ghost", 1)
        .await
        .expect_err("clearing a ghost product must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            }
        ),
        "ghost clear must be NotFound, got {err:?}"
    );
    assert!(
        list_images_scoped(&ctx, &read, "prod-s26a-ghost")
            .await
            .unwrap()
            .is_empty(),
        "ghost product lists no images"
    );
}

// ── Slice 27a: image doors — colour types, caps, menu/promotion ─────
//
// The WebP encoder only accepts 8-bit RGB/RGBA; every other decoded
// colour type (grayscale, gray+alpha, 16-bit) used to fall into its
// "Unimplemented" arm, so a perfectly valid grayscale product photo
// was refused at ingest. The remaining tests pin the exact-cap and
// dimension boundaries, the sniff/sha grammars, and the menu-image
// and primary-promotion doors reached through the bridge.

#[test]
fn s27a_transcode_accepts_grayscale_and_16bit_images() {
    // Grayscale PNG: decodes to Luma8, which the encoder rejects
    // natively — the pipeline must convert, not refuse the photo.
    let gray = image::GrayImage::from_pixel(64, 64, image::Luma([128]));
    let mut gray_png = Vec::new();
    gray.write_to(
        &mut std::io::Cursor::new(&mut gray_png),
        image::ImageFormat::Png,
    )
    .unwrap();
    assert_eq!(sniff_format(&gray_png), Ok("png"));
    let webp = transcode_to_webp(&gray_png).expect("a grayscale PNG must transcode");
    let decoded = image::load_from_memory(&webp).unwrap();
    assert_eq!(decoded.dimensions(), (512, 512));
    let pixel = decoded.to_luma8().get_pixel(256, 256).0[0];
    assert!(
        (120..=136).contains(&pixel),
        "the gray value survives the transcode, got {pixel}"
    );

    // Gray+alpha PNG (LumaA8) takes the same conversion door.
    let gray_alpha = image::GrayAlphaImage::from_pixel(64, 64, image::LumaA([200, 255]));
    let mut ga_png = Vec::new();
    gray_alpha
        .write_to(
            &mut std::io::Cursor::new(&mut ga_png),
            image::ImageFormat::Png,
        )
        .unwrap();
    let webp = transcode_to_webp(&ga_png).expect("a gray+alpha PNG must transcode");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");

    // Grayscale JPEG decodes to Luma8 too.
    let mut gray_jpeg = Vec::new();
    gray.write_to(
        &mut std::io::Cursor::new(&mut gray_jpeg),
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    assert_eq!(sniff_format(&gray_jpeg), Ok("jpeg"));
    let webp = transcode_to_webp(&gray_jpeg).expect("a grayscale JPEG must transcode");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");

    // 16-bit RGB PNG (Rgb16): a camera-exported product shot must
    // not be refused for its bit depth, and its colour must survive.
    let deep: image::ImageBuffer<image::Rgb<u16>, Vec<u16>> =
        image::ImageBuffer::from_pixel(64, 64, image::Rgb([65535, 0, 0]));
    let mut deep_png = Vec::new();
    deep.write_to(
        &mut std::io::Cursor::new(&mut deep_png),
        image::ImageFormat::Png,
    )
    .unwrap();
    let webp = transcode_to_webp(&deep_png).expect("a 16-bit PNG must transcode");
    let decoded = image::load_from_memory(&webp).unwrap().to_rgb8();
    let pixel = decoded.get_pixel(256, 256).0;
    assert!(
        pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60,
        "the red survives the 16-bit conversion, got {pixel:?}"
    );
}

#[tokio::test]
async fn s27a_ingest_and_set_refuse_sniff_valid_but_undecodable() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s27a-undecodable");
    // PNG magic over zeroed chunks: sniff accepts, transcode refuses,
    // and the ingest must propagate that refusal storing nothing.
    let mut fake_png = vec![0x89, 0x50, 0x4E, 0x47];
    fake_png.extend_from_slice(&[0u8; 64]);
    let source = term15_write_source(scratch.path(), "fake.png", &fake_png);
    let root = scratch.path().join("media");
    let err = ingest_to_store(&source, &root)
        .await
        .expect_err("an undecodable image must refuse at ingest");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(
        !root.join("images").exists(),
        "nothing is stored past a refused transcode"
    );

    // Through the set door: a garbage or missing source refuses
    // before any queue row or assignment is written, so the editor
    // never shows an image whose bytes were never stored.
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s27a-garbage", "SKU-S27A-GARBAGE");
    let ctx = bridge.ctx();
    let garbage = term15_write_source(scratch.path(), "garbage.png", &[0x47u8; 256]);
    for source in [garbage.as_str(), "/nonexistent/nope.png"] {
        let err = set_image_scoped(&ctx, &update, "prod-s27a-garbage", 1, source, &root)
            .await
            .expect_err("a bad source must refuse at the set door");
        assert!(matches!(err, BridgeError::Invalid(_)), "{source}: {err:?}");
    }
    assert!(
        list_images_scoped(&ctx, &read, "prod-s27a-garbage")
            .await
            .unwrap()
            .is_empty(),
        "a refused set leaves no assignment"
    );
    assert_eq!(
        s25a_store_count(&bridge, "SELECT COUNT(*) FROM image_push_queue"),
        0,
        "a refused set queues no push"
    );
}

#[test]
fn s27a_sniff_boundaries_and_sha256_vectors() {
    // One byte short of the header floor refuses as too small even
    // with valid PNG magic; exactly at the floor the magic decides.
    let mut short = vec![0x89, 0x50, 0x4E, 0x47];
    short.extend_from_slice(&[0u8; 7]);
    assert_eq!(short.len(), 11);
    assert!(
        matches!(sniff_format(&short), Err(m) if m.contains("too small")),
        "11 bytes cannot carry a header: {:?}",
        sniff_format(&short)
    );
    let mut exact_webp = Vec::new();
    exact_webp.extend_from_slice(b"RIFF");
    exact_webp.extend_from_slice(&[0u8; 4]);
    exact_webp.extend_from_slice(b"WEBP");
    assert_eq!(exact_webp.len(), 12);
    assert_eq!(sniff_format(&exact_webp), Ok("webp"));

    // Magic is case-sensitive and anchored at offset zero: a
    // lowercase riff or a JPEG signature one byte in is not an image
    // this pipeline accepts.
    let mut lower = exact_webp.clone();
    lower[0] = b'r';
    assert!(sniff_format(&lower).is_err());
    let mut offset_jpeg = vec![0x00, 0xFF, 0xD8, 0xFF];
    offset_jpeg.extend_from_slice(&[0u8; 8]);
    assert!(sniff_format(&offset_jpeg).is_err());
    let mut wrong_png = vec![0x89, 0x50, 0x4E, 0x48];
    wrong_png.extend_from_slice(&[0u8; 8]);
    assert!(sniff_format(&wrong_png).is_err());

    // Known-answer vectors: the hash is a content address other
    // devices resolve, so its exact value is a wire contract.
    assert_eq!(sha256_hex16(b""), "e3b0c44298fc1c14");
    assert_eq!(sha256_hex16(b"abc"), "ba7816bf8f01cfea");
}

#[test]
fn s27a_transcode_dimension_boundaries() {
    let png_of = |w: u32, h: u32| -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    };
    // Exactly at the dimension cap is accepted and the long edge
    // caps at 512 with the short edge floored at one pixel.
    let webp = transcode_to_webp(&png_of(MAX_DIMENSION, 8)).expect("4096 wide is at the cap");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (512, 1)
    );
    let webp = transcode_to_webp(&png_of(8, MAX_DIMENSION)).expect("4096 tall is at the cap");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (1, 512)
    );
    // One pixel past the cap refuses before decode, naming the size.
    let err =
        transcode_to_webp(&png_of(MAX_DIMENSION + 1, 8)).expect_err("4097 wide is past the cap");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("4097") && m.contains("exceed max")),
        "{err:?}"
    );
    // The smallest image upscales to the full target square.
    let webp = transcode_to_webp(&png_of(1, 1)).expect("1x1 transcodes");
    assert_eq!(
        image::load_from_memory(&webp).unwrap().dimensions(),
        (512, 512)
    );
}

#[tokio::test]
async fn s27a_ingest_exactly_at_the_input_cap() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s27a-cap");
    // A valid PNG padded to exactly the cap: the cap is a maximum,
    // not an exclusive bound, so this ingests.
    let mut padded = tiny_png_bytes();
    padded.resize(MAX_INPUT_BYTES as usize, 0);
    let source = term15_write_source(scratch.path(), "padded.png", &padded);
    let root = scratch.path().join("media");
    let ingested = ingest_to_store(&source, &root)
        .await
        .expect("a source exactly at the cap must ingest");
    assert_eq!(ingested.hash16.len(), 16);

    // One byte more refuses on size before any sniffing.
    padded.push(0);
    let over = term15_write_source(scratch.path(), "over.png", &padded);
    let err = ingest_to_store(&over, &root)
        .await
        .expect_err("one byte past the cap must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );
}

#[tokio::test]
async fn s27a_restaurant_menu_image_doors() {
    // A menu item carries exactly one image: slot 1 only, and the
    // primary can be replaced but never cleared away.
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version)
             VALUES ('prod-s27a-menu', 'SKU-S27A-MENU', 'Menu Item', 1000, 'IDR', 'restaurant', 1)",
            [],
        )
        .unwrap();
    }
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s27a-menu");
    let png = term15_write_source(scratch.path(), "dish.png", &tiny_png_bytes());
    let jpeg = term15_write_source(scratch.path(), "dish.jpg", &tiny_jpeg_bytes());
    let root = scratch.path().join("media");

    let first = set_image_scoped(&ctx, &update, "prod-s27a-menu", 1, &png, &root)
        .await
        .unwrap();
    // An alternative slot refuses as Validation and assigns nothing.
    let err = set_image_scoped(&ctx, &update, "prod-s27a-menu", 2, &jpeg, &root)
        .await
        .expect_err("a menu item has no alternative slots");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                ..
            }
        ),
        "slot 2 on a menu item must be Validation, got {err:?}"
    );
    // Clearing the only image refuses the same way; it stands.
    let err = clear_image_scoped(&ctx, &update, "prod-s27a-menu", 1)
        .await
        .expect_err("a menu item primary cannot be cleared");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                ..
            }
        ),
        "clearing a menu primary must be Validation, got {err:?}"
    );
    let images = list_images_scoped(&ctx, &read, "prod-s27a-menu")
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].hash, first);

    // Replacement is the sanctioned way to change it.
    let second = set_image_scoped(&ctx, &update, "prod-s27a-menu", 1, &jpeg, &root)
        .await
        .unwrap();
    assert_ne!(second, first);
    let images = list_images_scoped(&ctx, &read, "prod-s27a-menu")
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].slot, 1);
    assert_eq!(images[0].hash, second);
}

#[tokio::test]
async fn s27a_clear_primary_promotes_and_list_orders_by_slot() {
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s25a_seed_image_product(&bridge, "prod-s27a-promote", "SKU-S27A-PROMOTE");
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s27a-promote");
    let png = term15_write_source(scratch.path(), "a.png", &tiny_png_bytes());
    let jpeg = term15_write_source(scratch.path(), "b.jpg", &tiny_jpeg_bytes());
    let root = scratch.path().join("media");

    // Assigned out of order; the list is always slot-ordered.
    let alt_hash = set_image_scoped(&ctx, &update, "prod-s27a-promote", 3, &jpeg, &root)
        .await
        .unwrap();
    let primary_hash = set_image_scoped(&ctx, &update, "prod-s27a-promote", 1, &png, &root)
        .await
        .unwrap();
    set_image_scoped(&ctx, &update, "prod-s27a-promote", 5, &png, &root)
        .await
        .unwrap();
    let images = list_images_scoped(&ctx, &read, "prod-s27a-promote")
        .await
        .unwrap();
    assert_eq!(
        images.iter().map(|i| i.slot).collect::<Vec<_>>(),
        vec![1, 3, 5],
        "list order is by slot, not assignment order"
    );
    assert!(images.iter().all(|i| i.position == 0));

    // Clearing the primary promotes the lowest alternative into
    // slot 1 rather than leaving the product imageless.
    clear_image_scoped(&ctx, &update, "prod-s27a-promote", 1)
        .await
        .unwrap();
    let images = list_images_scoped(&ctx, &read, "prod-s27a-promote")
        .await
        .unwrap();
    assert_eq!(
        images.iter().map(|i| i.slot).collect::<Vec<_>>(),
        vec![1, 5]
    );
    assert_eq!(
        images[0].hash, alt_hash,
        "the slot-3 alternative is promoted to primary"
    );
    assert_ne!(images[0].hash, primary_hash);

    // Clearing an already-empty alternative slot is a no-op success,
    // so a double-tap in the editor cannot fault.
    clear_image_scoped(&ctx, &update, "prod-s27a-promote", 4)
        .await
        .expect("clearing an empty slot is idempotent");
    assert_eq!(
        list_images_scoped(&ctx, &read, "prod-s27a-promote")
            .await
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn s27a_transcode_adaptive_quality_tiers_land() {
    // Deterministic mid-entropy noise (amplitude 48 around mid-gray)
    // that cannot fit the cap at the primary quality: with 2x2
    // blocks it lands at the fallback tier, per-pixel it needs the
    // floor tier. Either way the transcode succeeds under the cap
    // instead of refusing a photo a lower quality would have kept.
    let noisy_png = |block: u32| -> Vec<u8> {
        let mut state: u32 = 0x2545_F491;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let cells = (512 / block) as usize;
        let noise: Vec<u32> = (0..cells * cells * 3).map(|_| next()).collect();
        let img = image::RgbaImage::from_fn(512, 512, |x, y| {
            let cell = ((y / block) as usize * cells + (x / block) as usize) * 3;
            let chan = |i: usize| -> u8 {
                let n = noise[cell + i] % 97;
                (128i32 + n as i32 - 48).clamp(0, 255) as u8
            };
            image::Rgba([chan(0), chan(1), chan(2), 255])
        });
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    };

    // q40 encodes this past the cap; the q30 fallback lands under
    // it, and the result is larger than the floor tier would make
    // it, proving the fallback (not the floor) was the tier used.
    let webp = transcode_to_webp(&noisy_png(2)).expect("the fallback tier must land");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "fallback result over the cap: {}",
        webp.len()
    );
    assert!(
        webp.len() > 46_000,
        "expected the q30 tier size, got {} (floor tier would be smaller)",
        webp.len()
    );

    // Per-pixel noise at the same amplitude needs the floor tier.
    let webp = transcode_to_webp(&noisy_png(1)).expect("the floor tier must land");
    assert!(
        webp.len() <= SIZE_HARD_REJECT,
        "floor result over the cap: {}",
        webp.len()
    );
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
}

#[tokio::test]
async fn s27a_unsafe_store_id_is_internal_for_every_image_door() {
    // A session whose store id would escape the data directory
    // refuses as Internal at the store open on every image door —
    // never an empty list, a silent clear, or a set that reports
    // success against a database outside the data directory. The
    // session and permission gates pass first; it is the store
    // resolution behind them that faults.
    let bridge = crate::testing::TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    {
        let sessions = bridge.sessions();
        let mut sessions = sessions.write().unwrap();
        for token in [&update, &read] {
            sessions
                .get_mut(token)
                .expect("the granted session exists")
                .store_id = "../s27a-escape".into();
        }
    }
    let ctx = bridge.ctx();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s27a-escape");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let root = scratch.path().join("media");
    for (door, res) in [
        (
            "set",
            set_image_scoped(&ctx, &update, "prod-s27a-escape", 1, &source, &root)
                .await
                .map(|_| ()),
        ),
        (
            "clear",
            clear_image_scoped(&ctx, &update, "prod-s27a-escape", 1).await,
        ),
        (
            "list",
            list_images_scoped(&ctx, &read, "prod-s27a-escape")
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(&res, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {res:?}"
        );
    }
}

// ── Slice 29a: ingest fault arms behind the seams ───────────────────
//
// The remaining ingest arms are races or OS faults a real file
// cannot be made to produce on demand: the source growing past the
// cap between metadata and read, a read fault mid-stream, the temp
// write/flush/sync stages failing, the rename landing on a
// directory that appeared after the destination check, and the
// WebP encoder refusing a colour type the pipeline converts away.
// Each seam is the production code path with the fault injected at
// the boundary, and every refusal must clean up after itself.

#[test]
fn slice29a_validate_source_metadata_decision() {
    // The gate applied before open and again to the opened handle.
    assert!(validate_source_metadata(true, 0, "a.png").is_ok());
    assert!(validate_source_metadata(true, MAX_INPUT_BYTES, "a.png").is_ok());
    let err = validate_source_metadata(true, MAX_INPUT_BYTES + 1, "a.png").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );
    let err = validate_source_metadata(false, 10, "/dev/null").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
        "{err:?}"
    );
    // Regular-file refusal wins over size: a device is refused for
    // what it is, never measured.
    let err = validate_source_metadata(false, MAX_INPUT_BYTES + 1, "/dev/zero").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
        "{err:?}"
    );
    // The shared read-failure phrasing.
    let err = reading_source_error(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("reading source file")),
        "{err:?}"
    );
}

/// A reader that yields `prefix` once, then faults.
struct S29aFaultyReader {
    prefix: Option<Vec<u8>>,
}

impl tokio::io::AsyncRead for S29aFaultyReader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.prefix.take() {
            Some(bytes) => {
                let n = bytes.len().min(buf.remaining());
                buf.put_slice(&bytes[..n]);
                std::task::Poll::Ready(Ok(()))
            }
            None => {
                std::task::Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)))
            }
        }
    }
}

#[tokio::test]
async fn slice29a_read_bounded_source_grown_and_faulty() {
    // A source that grew past the cap after its metadata check is
    // refused from the bounded read, with the grown size named —
    // never buffered whole and never handed to the sniffer.
    let grown = std::io::Cursor::new(vec![0x89u8; (MAX_INPUT_BYTES as usize) + 1]);
    let mut grown = grown;
    let err = read_bounded_source(&mut grown, 10)
        .await
        .expect_err("a grown source must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.contains("exceeds") && m.contains(&(MAX_INPUT_BYTES + 1).to_string())),
        "{err:?}"
    );
    // Exactly at the cap reads whole; empty reads empty (the
    // sniffer owns that refusal, not the reader).
    let mut at_cap = std::io::Cursor::new(vec![7u8; MAX_INPUT_BYTES as usize]);
    assert_eq!(
        read_bounded_source(&mut at_cap, MAX_INPUT_BYTES)
            .await
            .unwrap()
            .len(),
        MAX_INPUT_BYTES as usize
    );
    assert!(
        read_bounded_source(&mut std::io::Cursor::new(Vec::new()), 0)
            .await
            .unwrap()
            .is_empty()
    );
    // A fault after a partial read refuses as a read failure; the
    // partial bytes are never treated as the image.
    let err = read_bounded_source(
        &mut S29aFaultyReader {
            prefix: Some(vec![0x89u8; 8]),
        },
        10,
    )
    .await
    .expect_err("a mid-read fault must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("reading source file")),
        "{err:?}"
    );
    // A fault on the first read refuses the same way.
    let err = read_bounded_source(&mut S29aFaultyReader { prefix: None }, 0)
        .await
        .expect_err("an immediate read fault must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}

/// A sink scripted to fail at one stage.
struct S29aScriptedWriter {
    fail_at: &'static str,
    written: Vec<u8>,
}

impl tokio::io::AsyncWrite for S29aScriptedWriter {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.fail_at == "write" {
            return std::task::Poll::Ready(Err(std::io::Error::from(
                std::io::ErrorKind::StorageFull,
            )));
        }
        self.written.extend_from_slice(buf);
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.fail_at == "flush" {
            return std::task::Poll::Ready(Err(std::io::Error::from(
                std::io::ErrorKind::StorageFull,
            )));
        }
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

impl TempSink for S29aScriptedWriter {
    fn sync_boxed(
        self: Box<Self>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>> {
        let fail = self.fail_at == "sync";
        Box::pin(async move {
            if fail {
                Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn slice29a_commit_temp_image_stage_failures_clean_up() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s29a-commit");
    let bytes = b"webp-bytes";
    for (stage, named) in [
        ("write", "writing temp file"),
        ("flush", "flushing temp file"),
        ("sync", "syncing temp file"),
    ] {
        let temp = scratch.path().join(format!(".tmp-{stage}"));
        std::fs::write(&temp, b"debris").unwrap();
        let dest = scratch.path().join(format!("dest-{stage}.webp"));
        let writer = S29aScriptedWriter {
            fail_at: stage,
            written: Vec::new(),
        };
        let err = commit_temp_image(Box::new(writer), &temp, &dest, bytes)
            .await
            .expect_err("a stage failure must refuse the commit");
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains(named)),
            "{stage}: {err:?}"
        );
        assert!(!temp.exists(), "{stage}: the temp file is removed");
        assert!(!dest.exists(), "{stage}: nothing is claimed stored");
    }

    // The rename stage: a directory appeared at the destination
    // after the destination check (or squats there in this direct
    // call) — the commit refuses, removes the temp, and leaves the
    // directory standing for the operator.
    let temp = scratch.path().join(".tmp-rename");
    std::fs::write(&temp, b"debris").unwrap();
    let dest_dir = scratch.path().join("dest-dir.webp");
    std::fs::create_dir_all(&dest_dir).unwrap();
    let err = commit_temp_image(
        Box::new(S29aScriptedWriter {
            fail_at: "none",
            written: Vec::new(),
        }),
        &temp,
        &dest_dir,
        bytes,
    )
    .await
    .expect_err("renaming onto a directory must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("renaming image file")),
        "{err:?}"
    );
    assert!(!temp.exists(), "the temp file is removed");
    assert!(dest_dir.is_dir(), "the squatting directory is left alone");

    // The production shape: a real temp file and its sync_all land
    // the exact bytes at the destination and strand no temp.
    let temp = scratch.path().join(".tmp-real");
    let dest = scratch.path().join("dest-real.webp");
    let file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .await
        .unwrap();
    commit_temp_image(Box::new(file), &temp, &dest, bytes)
        .await
        .expect("the real commit lands");
    assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    assert!(!temp.exists());

    // The ingest result value shape the avatar door consumes.
    let ingested = IngestedImage {
        hash16: "0123456789abcdef".into(),
        byte_len: bytes.len(),
    };
    assert_eq!(ingested.clone().hash16, ingested.hash16);
    assert!(format!("{ingested:?}").contains("IngestedImage"));
}

#[test]
fn slice29a_encode_webp_adaptive_encoder_refusal_and_cap() {
    // A colour type the transcode pipeline converts away: through
    // the seam the encoder refusal faults as Invalid naming the
    // encoder, never a panic, if a future type slips past.
    let gray =
        image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(64, 64, image::Luma([128])));
    let err =
        kasirmu_media::webp::encode_webp_adaptive(&gray).expect_err("the encoder refuses luma");
    assert!(
        matches!(&err, kasirmu_media::MediaError::InvalidImage(m) if m.contains("creating webp encoder")),
        "{err:?}"
    );
    // A plain RGB image encodes under the cap.
    let rgb = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        64,
        image::Rgb([200, 50, 50]),
    ));
    let webp = kasirmu_media::webp::encode_webp_adaptive(&rgb).expect("rgb encodes");
    assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
    assert!(webp.len() <= SIZE_HARD_REJECT);
}

// ── Slice 32b: post-open, store-commit and format-guess fault arms ──
//
// The slice-31 measurement left five refusal arms in this file:
// the opened-handle metadata fault, the post-open re-validation
// and bounded-read propagations (all races against a real file),
// the temp-commit propagation after the destination check passed
// (a write/rename fault no real directory produces on demand),
// and the format-guess closure (an in-memory cursor cannot
// fault). Each now sits behind a named seam — `read_opened_source`,
// `store_webp_bytes` with its fn-pointer temp opener, and
// `read_image_dimensions` — and the tests below drive the fault
// through the seam, asserting the refusal and that nothing is
// claimed stored.

#[tokio::test]
async fn slice32b_read_opened_source_refuses_swapped_grown_and_faulty_handles() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s32b-opened");
    let source = term15_write_source(scratch.path(), "source.png", &tiny_png_bytes());
    let file_meta = std::fs::metadata(&source).unwrap();

    // Control: a regular handle within the cap reads whole.
    let bytes = read_opened_source(
        &mut std::io::Cursor::new(tiny_png_bytes()),
        Ok(file_meta.clone()),
        &source,
    )
    .await
    .expect("a regular opened handle reads");
    assert_eq!(bytes, tiny_png_bytes());

    // The handle metadata read itself faults: refuse as a read
    // failure, and the reader is never consumed as the image.
    let err = read_opened_source(
        &mut std::io::Cursor::new(tiny_png_bytes()),
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        &source,
    )
    .await
    .expect_err("a faulted handle metadata read must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("reading source file")),
        "{err:?}"
    );

    // The path was swapped for a directory between the pre-open
    // check and the open: the opened handle is not a regular
    // file, however valid the bytes behind it look.
    let dir_meta = std::fs::metadata(scratch.path()).unwrap();
    let err = read_opened_source(
        &mut std::io::Cursor::new(tiny_png_bytes()),
        Ok(dir_meta),
        &source,
    )
    .await
    .expect_err("a swapped-in directory handle must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("regular file")),
        "{err:?}"
    );

    // The path was swapped for an oversize file: refused from
    // the opened metadata, before the bounded read.
    let sparse = scratch.path().join("sparse.png");
    {
        let file = std::fs::File::create(&sparse).unwrap();
        file.set_len(MAX_INPUT_BYTES + 1).unwrap();
    }
    let sparse_meta = std::fs::metadata(&sparse).unwrap();
    let err = read_opened_source(
        &mut std::io::Cursor::new(tiny_png_bytes()),
        Ok(sparse_meta),
        &source,
    )
    .await
    .expect_err("a swapped-in oversize handle must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );

    // The handle grew past the cap after its metadata was read:
    // the bounded read refuses with the grown size, never
    // buffering the whole source for the sniffer.
    let err = read_opened_source(
        &mut std::io::Cursor::new(vec![0x89u8; (MAX_INPUT_BYTES as usize) + 1]),
        Ok(file_meta.clone()),
        &source,
    )
    .await
    .expect_err("a grown opened handle must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds")),
        "{err:?}"
    );

    // A read fault mid-stream: the partial bytes are never
    // treated as the image.
    let err = read_opened_source(
        &mut S29aFaultyReader {
            prefix: Some(vec![0x89u8; 8]),
        },
        Ok(file_meta),
        &source,
    )
    .await
    .expect_err("a mid-read fault on the opened handle must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("reading source file")),
        "{err:?}"
    );
}

/// A temp opener that creates the temp file, then turns the
/// store directory read-only: the write, flush and sync land,
/// but the rename faults — the commit-stage failure a
/// permission or mount change between the destination check
/// and the rename produces in production. (There is no
/// `/dev/full` on macOS to fault the write itself.)
#[cfg(unix)]
fn s32b_open_then_lock_parent(
    temp_path: &Path,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<tokio::fs::File>> + Send>> {
    use std::os::unix::fs::PermissionsExt;
    let temp_path = temp_path.to_owned();
    Box::pin(async move {
        let file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .await?;
        if let Some(parent) = temp_path.parent() {
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o555))?;
        }
        Ok(file)
    })
}

/// A temp opener that refuses outright.
fn s32b_open_refused(
    _temp_path: &Path,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<tokio::fs::File>> + Send>> {
    Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)) })
}

#[tokio::test]
async fn slice32b_store_webp_bytes_commit_fault_claims_nothing_stored() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-images-s32b-store");
    let parent = scratch.path().join("images");
    std::fs::create_dir_all(&parent).unwrap();
    let hash = "0123456789abcdef";
    let dest = parent.join(format!("{hash}.webp"));

    // Control: the production opener stores the exact bytes,
    // and a second store is the dedupe hit that leaves them.
    store_webp_bytes(&parent, &dest, hash, b"webp-bytes", open_temp_file)
        .await
        .expect("the store lands");
    assert_eq!(std::fs::read(&dest).unwrap(), b"webp-bytes");
    store_webp_bytes(&parent, &dest, hash, b"other-bytes", s32b_open_refused)
        .await
        .expect("a dedupe hit never opens a temp file");
    assert_eq!(std::fs::read(&dest).unwrap(), b"webp-bytes");
    std::fs::remove_file(&dest).unwrap();

    // A refused temp creation faults as Internal naming the
    // stage, strands nothing, and claims nothing stored.
    let err = store_webp_bytes(&parent, &dest, hash, b"webp-bytes", s32b_open_refused)
        .await
        .expect_err("a refused temp creation must refuse the store");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("creating temp file")),
        "{err:?}"
    );
    assert!(!dest.exists(), "nothing is claimed stored");
    assert_eq!(
        std::fs::read_dir(&parent).unwrap().count(),
        0,
        "a refused temp creation strands nothing"
    );

    // The commit itself faults (the rename is refused after
    // the temp write landed): the store refuses as Internal
    // naming the rename stage instead of handing back a hash
    // for bytes that are not stored.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let err = store_webp_bytes(
            &parent,
            &dest,
            hash,
            b"webp-bytes",
            s32b_open_then_lock_parent,
        )
        .await
        .expect_err("a faulted commit must refuse the store");
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("renaming image file")),
            "{err:?}"
        );
        assert!(!dest.exists(), "a faulted commit stores nothing");
        // The temp cleanup was refused by the same read-only
        // directory, so exactly the one temp file remains for
        // the operator; remove it and the store is clean.
        let stranded: Vec<_> = std::fs::read_dir(&parent)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(
            stranded.len(),
            1,
            "only the temp file remains: {stranded:?}"
        );
        std::fs::remove_file(&stranded[0]).unwrap();
    }
}

/// A reader whose every read faults, for the format guess.
struct S32bFaultyReader;

impl std::io::Read for S32bFaultyReader {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    }
}

impl std::io::BufRead for S32bFaultyReader {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    }

    fn consume(&mut self, _amt: usize) {}
}

impl std::io::Seek for S32bFaultyReader {
    fn seek(&mut self, _pos: std::io::SeekFrom) -> std::io::Result<u64> {
        Ok(0)
    }
}

#[test]
fn slice32b_read_image_dimensions_format_and_dimension_faults() {
    // Control: a real header yields its declared dimensions.
    assert_eq!(
        kasirmu_media::webp::read_image_dimensions(&mut std::io::Cursor::new(tiny_png_bytes()))
            .unwrap(),
        (64, 64)
    );
    // A faulting reader refuses at the format guess, as Invalid
    // naming that stage — never a panic, never a guessed size.
    let err = kasirmu_media::webp::read_image_dimensions(&mut S32bFaultyReader)
        .expect_err("a faulting reader must refuse at the format guess");
    assert!(
        matches!(&err, kasirmu_media::MediaError::InvalidImage(m) if m.contains("reading image format")),
        "{err:?}"
    );
    // Bytes with no recognisable header refuse at the dimension
    // read, the next stage, with its own phrasing.
    let err = kasirmu_media::webp::read_image_dimensions(&mut std::io::Cursor::new(vec![0u8; 512]))
        .expect_err("garbage bytes must refuse at the dimension read");
    assert!(
        matches!(&err, kasirmu_media::MediaError::InvalidImage(m) if m.contains("reading image dimensions")),
        "{err:?}"
    );
}

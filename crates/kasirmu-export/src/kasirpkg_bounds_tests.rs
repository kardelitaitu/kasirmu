//! Bounded-import tests (H4 of the 2026-12-26 security remediation).
//!
//! Separate sibling module rather than extra cases in `kasirpkg_tests.rs`:
//! that file is shared ground in this worktree, and these fixtures build
//! archives directly (compressed payloads that deliberately never come from
//! `export_kasirpkg`) instead of circling the public round-trip.
//!
//! Every case here is about a REFUSAL at a named bound, so each one checks
//! the typed variant and the numbers it carries rather than a bare
//! `is_err()` — a regression that turned a bound into a generic
//! `Internal` would otherwise still pass.

use super::*;

// ── Fixtures ──────────────────────────────────────────────────────────

fn payload_with_products(rows: usize) -> KasirpkgPayload {
    KasirpkgPayload {
        products: (0..rows)
            .map(|i| serde_json::json!({"sku": format!("SKU-{i:04}")}))
            .collect(),
        categories: vec![],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    }
}

fn valid_v2_archive(rows: usize) -> Vec<u8> {
    export_kasirpkg(
        "password",
        "Kopi Senja",
        "0.0.43",
        vec!["products".to_owned()],
        HashMap::new(),
        &payload_with_products(rows),
    )
    .expect("a small payload must export")
}

/// Build a complete envelope around an arbitrary plaintext payload.
///
/// `version` 1 leaves the header out of the AAD (the pre-B47 shape), 2
/// binds it in (what export writes). This is how the tests reach the
/// decoder with a payload export_kasirpkg would never produce.
fn archive_around(password: &str, version: u32, plaintext: &[u8]) -> Vec<u8> {
    let compressed =
        zstd::encode_all(std::io::Cursor::new(plaintext), 3).expect("zstd compress fixture");
    archive_with_compressed(password, version, &compressed)
}

/// The same envelope around bytes that are ALREADY the compressed form,
/// so a test can hand the decoder something that is not a zstd frame at
/// all (archive_around would happily compress it into one).
fn archive_with_compressed(password: &str, version: u32, compressed: &[u8]) -> Vec<u8> {
    let salt = [11u8; SALT_LEN];
    let nonce_bytes = [5u8; NONCE_LEN];

    let mut key = [0u8; KEY_LEN];
    Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(
            ARGON_MEMORY,
            ARGON_ITERATIONS,
            ARGON_PARALLELISM,
            Some(KEY_LEN),
        )
        .expect("valid argon2 params"),
    )
    .hash_password_into(password.as_bytes(), &salt, &mut key)
    .expect("argon2 derive");

    let header = KasirpkgHeader {
        version,
        store_name: "Kopi Senja".to_owned(),
        app_version: "0.0.43".to_owned(),
        created_at: "2026-12-26T00:00:00Z".to_owned(),
        data_types: vec!["products".to_owned()],
        salt: hex::encode(salt),
        nonce: hex::encode(nonce_bytes),
        features: HashMap::new(),
        // The fixture's own verdict; import re-derives it from `version`.
        header_authenticated: version >= 2,
    };
    let header_json = serde_json::to_vec(&header).expect("serialize fixture header");
    assert!(header_json.len() <= HEADER_LEN, "fixture header must fit");

    let mut padded = vec![b' '; HEADER_LEN];
    padded[..header_json.len()].copy_from_slice(&header_json);

    let cipher = Aes256Gcm::new_from_slice(&key).expect("aes key");
    let aad: &[u8] = if version == 1 { &[] } else { &padded };
    let ciphertext = cipher
        .encrypt(
            &aes_gcm::aead::array::Array::from(nonce_bytes),
            Payload {
                msg: compressed,
                aad,
            },
        )
        .expect("encrypt fixture");

    let mut out = padded;
    out.extend_from_slice(&ciphertext);
    out
}

/// Assert the error is the typed refusal for `name_fragment` at `cap`.
///
/// Returns `(actual, cap)` so the caller can pin what was measured.
fn expect_limit(err: ExportError, name_fragment: &str, cap: u64) -> (u64, u64) {
    match err {
        ExportError::PackageLimitExceeded {
            limit,
            actual,
            cap: got,
        } => {
            assert!(
                limit.contains(name_fragment),
                "the error must name the bound it hit, expected {name_fragment:?} in {limit:?}"
            );
            assert_eq!(got, cap, "the error must carry the configured cap");
            (actual, got)
        }
        other => panic!("expected PackageLimitExceeded, got {other:?}"),
    }
}

// ── The documented bounds ─────────────────────────────────────────────

#[test]
fn the_import_bounds_are_the_documented_ones() {
    // Pinned deliberately: 64 MiB compressed, 256 MiB decompressed,
    // 1,000,000 rows per collection. Moving a bound is a decision, and this
    // test is where it becomes visible.
    assert_eq!(MAX_COMPRESSED_PACKAGE_BYTES, 64 * 1024 * 1024);
    assert_eq!(MAX_DECOMPRESSED_BYTES, 256 * 1024 * 1024);
    assert_eq!(MAX_ROWS_PER_COLLECTION, 1_000_000);
    assert_eq!(MAX_PAYLOAD_NODES, 16_777_216);

    let defaults = ImportLimits::default();
    assert_eq!(defaults.compressed_bytes, MAX_COMPRESSED_PACKAGE_BYTES);
    assert_eq!(defaults.decompressed_bytes, MAX_DECOMPRESSED_BYTES);
    assert_eq!(defaults.rows_per_collection, MAX_ROWS_PER_COLLECTION);
}

// ── Zip bomb ──────────────────────────────────────────────────────────

#[test]
fn a_package_that_expands_past_the_decompressed_cap_is_refused_at_the_cap() {
    // 16 MiB of one repeated byte compresses to a few KiB — the shape of a
    // bomb. The cap is lowered to 1 MiB so the fixture stays cheap; the
    // refusal itself runs the same code the 256 MiB production cap runs.
    let bomb = vec![b'x'; 16 * 1024 * 1024];
    let archive = archive_around("password", FORMAT_VERSION, &bomb);
    assert!(
        archive.len() < 1024 * 1024,
        "the fixture must be small on disk ({} bytes) to be a bomb at all",
        archive.len()
    );

    let cap = 1024 * 1024;
    let limits = ImportLimits {
        decompressed_bytes: cap,
        ..ImportLimits::default()
    };

    let err = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect_err("a 16x expansion must not import");
    let (actual, got) = expect_limit(err, "decompressed", cap);
    assert_eq!(got, cap);

    // The refusal happened within one read chunk of the cap. If the decoder
    // had materialised the whole 16 MiB first and checked afterwards, this
    // number would be ~16 MiB.
    assert!(actual > cap, "the crossing must be detected: {actual}");
    assert!(
        actual <= cap + 64 * 1024,
        "the refusal must land at the cap, not after the payload: {actual} bytes"
    );
}

#[test]
fn the_decompressed_cap_is_inclusive() {
    // A payload of exactly the cap is legal; one byte more is not. This is
    // the boundary the take(cap + 1) reader exists to make decidable.
    let payload = vec![b'x'; 1024];
    let compressed = zstd::encode_all(std::io::Cursor::new(&payload), 3).expect("compress");

    let decoded = decompress_bounded(&compressed, 1024).expect("exactly at the cap must decode");
    assert_eq!(decoded.len(), 1024);

    let err = decompress_bounded(&compressed, 1023).expect_err("one byte over must be refused");
    let (actual, cap) = expect_limit(err, "decompressed", 1023);
    assert_eq!(cap, 1023);
    assert!(
        actual > 1023 && actual <= 1023 + 64 * 1024,
        "the crossing must be measured at the cap: {actual}"
    );
}

// ── Compressed cap, before any decoding ───────────────────────────────

#[test]
fn a_file_larger_than_the_compressed_cap_is_refused_before_it_is_read() {
    // The metadata check the desktop/tablet import doors run before
    // fs::read.
    let err = check_package_size(MAX_COMPRESSED_PACKAGE_BYTES + 1)
        .expect_err("one byte past the compressed cap must be refused");
    let (actual, cap) = expect_limit(err, "compressed", MAX_COMPRESSED_PACKAGE_BYTES);
    assert_eq!(actual, MAX_COMPRESSED_PACKAGE_BYTES + 1);
    assert_eq!(cap, MAX_COMPRESSED_PACKAGE_BYTES);

    // The bound is inclusive: a file exactly at the cap is accepted.
    assert!(check_package_size(MAX_COMPRESSED_PACKAGE_BYTES).is_ok());
    assert!(check_package_size(0).is_ok());

    // And the parser applies the same rule to an in-memory buffer: this
    // junk could never be a valid archive, so a size error here proves the
    // cap fired before the header parse or the decoder.
    let oversized = vec![0u8; 2048];
    let limits = ImportLimits {
        compressed_bytes: 1024,
        ..ImportLimits::default()
    };
    let err = import_kasirpkg_with_limits(&oversized, "password", limits)
        .expect_err("a file past the compressed cap must not reach the decoder");
    let (actual, cap) = expect_limit(err, "compressed", 1024);
    assert_eq!(actual, 2048);
    assert_eq!(cap, 1024);
}

// ── Valid packages still import (both formats) ────────────────────────

#[test]
fn a_valid_v2_package_still_imports_under_the_bounds() {
    let archive = valid_v2_archive(3);
    let (header, payload) =
        import_kasirpkg(&archive, "password").expect("a small v2 package must import");
    assert_eq!(header.version, FORMAT_VERSION);
    assert_eq!(payload.products.len(), 3);
    assert_eq!(payload.products[0]["sku"], "SKU-0000");
}

#[test]
fn a_valid_v1_package_still_imports_under_the_bounds() {
    // v1 and v2 share this path; the only difference is the AAD, which is
    // why a v1 fixture has to be built rather than exported.
    let json = serde_json::to_vec(&payload_with_products(2)).expect("serialize payload");
    let archive = archive_around("password", 1, &json);

    let (header, payload) =
        import_kasirpkg(&archive, "password").expect("a small v1 package must import");
    assert_eq!(header.version, 1);
    assert_eq!(payload.products.len(), 2);
    assert!(
        import_kasirpkg(&archive, "not-the-password").is_err(),
        "v1 compat must still reject a wrong password"
    );
}

// ── Corrupt / truncated: typed errors, never a panic ──────────────────

#[test]
fn a_truncated_archive_is_a_typed_error_not_a_panic() {
    let archive = valid_v2_archive(1);

    // Header intact, ciphertext cut to a few bytes: AES-GCM cannot verify.
    let err = import_kasirpkg(&archive[..HEADER_LEN + 8], "password")
        .expect_err("a truncated ciphertext must not import");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");

    // No ciphertext at all.
    let err = import_kasirpkg(&archive[..HEADER_LEN], "password")
        .expect_err("a header-only file must not import");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");

    // Shorter than the header block.
    let err = import_kasirpkg(&archive[..100], "password")
        .expect_err("a file shorter than the header must not import");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");

    // Flipped byte inside the ciphertext: valid length, failed tag.
    let mut corrupt = archive.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;
    assert!(import_kasirpkg(&corrupt, "password").is_err());
}

#[test]
fn a_package_whose_payload_is_not_zstd_is_a_typed_error_not_a_panic() {
    // Authentic envelope (the tag verifies), garbage payload: the failure
    // must come from the decoder as a typed error.
    let archive = archive_with_compressed("password", FORMAT_VERSION, b"this is not a zstd frame");
    let err = import_kasirpkg(&archive, "password").expect_err("garbage payload must not import");
    match err {
        ExportError::Internal(msg) => {
            assert!(msg.contains("zstd"), "the error should name zstd: {msg}");
        }
        other => panic!("expected ExportError::Internal, got {other:?}"),
    }
}

// ── Row cap after parsing ─────────────────────────────────────────────

#[test]
fn a_package_over_the_row_cap_is_refused_by_name() {
    let archive = valid_v2_archive(3);
    let limits = ImportLimits {
        rows_per_collection: 2,
        ..ImportLimits::default()
    };

    let err = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect_err("three rows past a two-row cap must not import");
    let (actual, cap) = expect_limit(err, "products", 2);
    assert_eq!(actual, 3);
    assert_eq!(cap, 2);
}

#[test]
fn a_package_at_the_row_cap_still_imports() {
    let archive = valid_v2_archive(2);
    let limits = ImportLimits {
        rows_per_collection: 2,
        ..ImportLimits::default()
    };

    let (_header, payload) = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect("exactly at the row cap must import");
    assert_eq!(payload.products.len(), 2);
}

// ── Bounded deserialisation: refusal DURING parse, not after ───────

/// `{"products":[null,null,…],"categories":[]}` with `rows` nulls —
/// the minimal-row amplification shape: ~5 decompressed bytes buy a
/// full `serde_json::Value` each if the parser materialises first
/// and counts afterwards.
fn null_products_json(rows: usize) -> Vec<u8> {
    let mut json = String::from("{\"products\":[");
    for i in 0..rows {
        if i > 0 {
            json.push(',');
        }
        json.push_str("null");
    }
    json.push_str("],\"categories\":[]}");
    json.into_bytes()
}

#[test]
fn a_hundred_thousand_null_rows_are_refused_during_parse_at_the_cap() {
    // Small row cap, huge collection: the refusal must land at
    // cap + 1, proving the parser stopped at the bound instead of
    // materialising all 100,000 Values and counting afterwards
    // (which would report actual = 100,000).
    let archive = archive_around("password", FORMAT_VERSION, &null_products_json(100_000));
    let limits = ImportLimits {
        rows_per_collection: 10,
        ..ImportLimits::default()
    };

    let err = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect_err("100,000 null rows past a 10-row cap must not import");
    let (actual, cap) = expect_limit(err, "products", 10);
    assert_eq!(
        actual, 11,
        "the parser must refuse at cap + 1, not after materialising the collection"
    );
    assert_eq!(cap, 10);
}

#[test]
fn nested_sale_lines_are_budgeted_during_parse() {
    // One sale row is inside the row cap; its 100,000 nested lines
    // are not. The lines budget is the same per-collection cap,
    // shared across every sale in the package.
    let mut json = String::from("{\"products\":[],\"categories\":[],\"sales\":[{\"lines\":[");
    for i in 0..100_000 {
        if i > 0 {
            json.push(',');
        }
        json.push_str("null");
    }
    json.push_str("]}]}");
    let archive = archive_around("password", FORMAT_VERSION, json.as_bytes());
    let limits = ImportLimits {
        rows_per_collection: 10,
        ..ImportLimits::default()
    };

    let err = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect_err("100,000 nested sale lines past a 10-line budget must not import");
    let (actual, cap) = expect_limit(err, "sale lines", 10);
    assert_eq!(actual, 11, "the lines refusal must land at cap + 1");
    assert_eq!(cap, 10);
}

#[test]
fn a_single_row_cannot_amplify_past_the_node_budget() {
    // One product row holding a 100,000-null nested array: inside
    // every row cap, so only a total JSON node budget stops the
    // amplification. The budget scales with the decompressed cap
    // (one node per 16 decompressed bytes), so a 1 MiB decompressed
    // cap budgets 65,536 nodes and the ~500 KiB payload below —
    // comfortably inside the byte cap — is refused on nodes.
    let mut json = String::from("{\"products\":[[");
    for i in 0..100_000 {
        if i > 0 {
            json.push(',');
        }
        json.push_str("null");
    }
    json.push_str("]],\"categories\":[]}");
    let archive = archive_around("password", FORMAT_VERSION, json.as_bytes());
    let limits = ImportLimits {
        decompressed_bytes: 1024 * 1024,
        ..ImportLimits::default()
    };

    let err = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect_err("100,000 nested nulls past the node budget must not import");
    let (actual, cap) = expect_limit(err, "nodes", 65_536);
    assert_eq!(actual, 65_537, "the node refusal must land at cap + 1");
    assert_eq!(cap, 65_536);
}

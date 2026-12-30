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

// ── Bounded deserialisation: value fidelity and malformed shapes ────
//
// The budgeted parser is a hand-written Visitor stack, so every JSON
// value kind a real row can carry has its own arm. These cases pin
// that each arm round-trips the value unchanged (a parser that
// quietly turned a float or a negative into null would corrupt a
// restored catalogue while reporting success), and that malformed
// shapes are refused as typed errors naming the expected shape
// rather than panicking or importing a half-read payload.

#[test]
fn every_json_scalar_kind_survives_the_bounded_parser_unchanged() {
    // Raw JSON, not a serialized payload: the escaped string below
    // must arrive through the owned-string arm (serde_json cannot
    // borrow a string it had to unescape), and the float/negative/
    // bool/null arms only exist if a fixture actually carries them.
    let json = br#"{"products":[{"sku":"A-1","active":true,"retired":false,"stock":-7,"price":12.5,"note":null,"label":"caf\u00e9\nline","tags":["x",1]}],"categories":[]}"#;
    let archive = archive_around("password", FORMAT_VERSION, json);

    let (_header, payload) =
        import_kasirpkg(&archive, "password").expect("a scalar-rich row must import");
    let row = &payload.products[0];
    assert_eq!(row["active"], serde_json::json!(true));
    assert_eq!(row["retired"], serde_json::json!(false));
    assert_eq!(row["stock"], serde_json::json!(-7));
    assert_eq!(row["price"], serde_json::json!(12.5));
    assert_eq!(row["note"], serde_json::Value::Null);
    assert_eq!(row["label"], serde_json::json!("café\nline"));
    assert_eq!(row["tags"], serde_json::json!(["x", 1]));
}

#[test]
fn malformed_payload_shapes_are_refused_by_name_not_imported() {
    // Each shape breaks a different Visitor's contract: the payload
    // itself not an object, a required collection not an array, an
    // optional collection neither array nor null, and duplicate
    // arms (required and optional) that must not overwrite the
    // first copy a restore would have read.
    let cases: &[(&[u8], &str)] = &[
        (br#"[]"#, "a kasirpkg payload object"),
        (
            br#"{"products":{},"categories":[]}"#,
            "a collection of rows",
        ),
        (
            // A non-null optional arm delegates to the collection
            // visitor, so its refusal names that shape.
            br#"{"products":[],"categories":[],"sales":42}"#,
            "a collection of rows",
        ),
        (
            br#"{"products":[],"products":[],"categories":[]}"#,
            "duplicate field `products`",
        ),
        (
            br#"{"products":[],"categories":[],"sales":null,"sales":[]}"#,
            "duplicate field `sales`",
        ),
    ];
    for (json, expected) in cases {
        let archive = archive_around("password", FORMAT_VERSION, json);
        let err = import_kasirpkg(&archive, "password")
            .expect_err("a malformed payload shape must not import");
        match err {
            ExportError::Internal(msg) => assert!(
                msg.contains(expected),
                "the refusal must name the expected shape {expected:?}, got {msg:?}"
            ),
            other => panic!("expected ExportError::Internal, got {other:?}"),
        }
    }
}

#[test]
fn a_null_optional_collection_and_an_unknown_arm_import_as_absent() {
    // `sales: null` is how a package with no sales arm can arrive
    // from a writer that emits every key; it must read as absent,
    // not as a malformed collection. An unknown top-level arm is
    // skipped unmaterialised so a newer writer's extra collection
    // does not brick an older reader.
    let json = br#"{"products":[],"categories":[],"sales":null,"future_arm":{"nested":[1,2,3]}}"#;
    let archive = archive_around("password", FORMAT_VERSION, json);

    let (_header, payload) =
        import_kasirpkg(&archive, "password").expect("null optional + unknown arm must import");
    assert_eq!(payload.sales, None);
    assert!(payload.products.is_empty());
}

#[test]
fn an_unknown_arm_with_an_unmaterialisable_value_imports_as_absent() {
    // Regression pin for Fuzz Nightly run 52735058408: invalid
    // UTF-8 inside a string under an unknown payload arm crashed
    // the kasirpkg_import oracle, whose whole-payload `Value`
    // re-parse refused what production skips. The contract: an
    // unknown arm is skipped unmaterialised, so values only the
    // ignored-any skip tolerates — invalid UTF-8, a number outside
    // `f64` range, a lone-surrogate escape, deep nesting — import
    // as absent and never reach the payload. The same values
    // inside a known collection refuse (rows are materialised;
    // pinned by the float-overflow corpus seed and shape tests).
    let deep = format!("{}5e1000{}", "[".repeat(500), "]".repeat(500));
    let cases: Vec<Vec<u8>> = vec![
        b"{\"products\":[],\"p(oducts\":[{\"sku\":\"\xffA\"}],\"categories\":[]}".to_vec(),
        br#"{"products":[],"categories":[],"future":5e1000}"#.to_vec(),
        br#"{"products":[],"categories":[],"future":"\ud800"}"#.to_vec(),
        format!(r#"{{"products":[],"categories":[],"future":{deep}}}"#).into_bytes(),
    ];
    for json in &cases {
        let archive = archive_around("password", FORMAT_VERSION, json);
        let (_header, payload) = import_kasirpkg(&archive, "password")
            .expect("unknown arm with unmaterialisable value must import as absent");
        assert!(payload.products.is_empty());
        assert!(payload.categories.is_empty());
        assert_eq!(payload.sales, None);
    }
}

#[test]
fn sale_lines_exactly_at_the_budget_import() {
    // The lines budget is inclusive like every other bound here:
    // the parser peeks for a crossing line at the cap, finds the
    // array ended, and accepts. One more line is the refusal the
    // nested-lines case above already pins.
    let json = br#"{"products":[],"categories":[],"sales":[{"lines":[{"sku":"A"},{"sku":"B"}]}]}"#;
    let archive = archive_around("password", FORMAT_VERSION, json);
    let limits = ImportLimits {
        rows_per_collection: 2,
        ..ImportLimits::default()
    };

    let (_header, payload) = import_kasirpkg_with_limits(&archive, "password", limits)
        .expect("exactly at the sale-lines budget must import");
    let sales = payload.sales.expect("the sales arm must be present");
    assert_eq!(sales[0]["lines"].as_array().map(Vec::len), Some(2));
}

#[test]
fn the_post_parse_row_count_check_refuses_by_collection_name() {
    // Belt-and-braces invariant behind the budgeted parser: if the
    // parser ever regressed and let an over-cap collection through,
    // this check is the refusal that still fires, naming the
    // collection that crossed.
    let mut payload = payload_with_products(1);
    payload.settings = Some(vec![
        serde_json::json!({"key": "a"}),
        serde_json::json!({"key": "b"}),
    ]);

    let err = check_row_counts(&payload, 1).expect_err("two settings rows past a one-row cap");
    let (actual, cap) = expect_limit(err, "settings", 1);
    assert_eq!(actual, 2);
    assert_eq!(cap, 1);
    assert!(check_row_counts(&payload, 2).is_ok(), "at the cap is legal");
}

#[cfg(feature = "fuzz")]
#[test]
fn the_fuzz_seam_opens_a_fixed_key_package_and_refuses_garbage() {
    // The fuzz harness builds envelopes encrypted to the fixed key;
    // the seam must run the same import path (header, AAD, bounded
    // decode, budgeted parse) and return the payload, while bytes
    // that are not a package at all refuse as a typed error.
    let payload = payload_with_products(2);
    let json = serde_json::to_vec(&payload).expect("serialize payload");
    let compressed = zstd::encode_all(std::io::Cursor::new(&json), 3).expect("compress fixture");

    let header = KasirpkgHeader {
        version: FORMAT_VERSION,
        store_name: "Kopi Senja".to_owned(),
        app_version: "0.0.43".to_owned(),
        created_at: "2026-12-30T00:00:00Z".to_owned(),
        data_types: vec!["products".to_owned()],
        salt: hex::encode([11u8; SALT_LEN]),
        nonce: hex::encode([5u8; NONCE_LEN]),
        features: HashMap::new(),
        header_authenticated: true,
    };
    let header_json = serde_json::to_vec(&header).expect("serialize fixture header");
    let mut padded = vec![b' '; HEADER_LEN];
    padded[..header_json.len()].copy_from_slice(&header_json);

    let cipher = Aes256Gcm::new_from_slice(&FUZZ_KASIRPKG_KEY).expect("aes key");
    let ciphertext = cipher
        .encrypt(
            &aes_gcm::aead::array::Array::from([5u8; NONCE_LEN]),
            Payload {
                msg: compressed.as_ref(),
                aad: &padded,
            },
        )
        .expect("encrypt fixture");
    let mut archive = padded;
    archive.extend_from_slice(&ciphertext);

    let (got_header, got_payload) =
        fuzz_import_kasirpkg(&archive).expect("a fixed-key package must open through the seam");
    assert_eq!(got_header.store_name, "Kopi Senja");
    assert!(got_header.header_authenticated);
    assert_eq!(got_payload.products.len(), 2);
    assert!(
        fuzz_import_kasirpkg(b"not a package").is_err(),
        "garbage must refuse, not panic"
    );
}

#[test]
fn the_bounded_visitors_name_the_shape_they_expect() {
    // These strings are what an operator reads when a package is
    // refused for shape; pin them so a refactor cannot turn a
    // named refusal into a generic one. Two of the four are only
    // reachable through serde's invalid-type reporting, so they
    // are pinned at the visitor rather than through a package.
    fn budget() -> Rc<ParseBudget> {
        Rc::new(ParseBudget {
            rows_cap: 1,
            node_cap: 1,
            nodes: Cell::new(0),
            sale_lines: Cell::new(0),
            limit_error: RefCell::new(None),
        })
    }
    macro_rules! expecting {
        ($visitor:expr) => {{
            struct Shown<V>(V);
            impl<V> std::fmt::Display for Shown<V>
            where
                V: for<'de> Visitor<'de>,
            {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    self.0.expecting(f)
                }
            }
            Shown($visitor).to_string()
        }};
    }

    assert_eq!(
        expecting!(BoundedValueVisitor {
            budget: budget(),
            context: ValueContext::Generic,
        }),
        "any JSON value"
    );
    assert_eq!(
        expecting!(CollectionVisitor {
            budget: budget(),
            name: "products",
            sales: false,
        }),
        "a collection of rows"
    );
    assert_eq!(
        expecting!(OptionalCollectionVisitor {
            budget: budget(),
            name: "sales",
            sales: true,
        }),
        "an optional collection of rows"
    );
    assert_eq!(
        expecting!(PayloadVisitor { budget: budget() }),
        "a kasirpkg payload object"
    );
}

#[test]
fn an_optional_collection_reads_none_and_unit_both_as_absent() {
    // serde drives an absent optional arm through visit_none and
    // an explicit null through visit_unit depending on the
    // deserializer; both must mean the same absent collection.
    fn visitor() -> OptionalCollectionVisitor {
        OptionalCollectionVisitor {
            budget: Rc::new(ParseBudget {
                rows_cap: 1,
                node_cap: 1,
                nodes: Cell::new(0),
                sale_lines: Cell::new(0),
                limit_error: RefCell::new(None),
            }),
            name: "sales",
            sales: true,
        }
    }
    assert_eq!(
        visitor()
            .visit_none::<serde_json::Error>()
            .expect("visit_none is absent"),
        None
    );
    assert_eq!(
        visitor()
            .visit_unit::<serde_json::Error>()
            .expect("visit_unit is absent"),
        None
    );
}

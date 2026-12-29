//! Fuzz target for encrypted `.kasirpkg` import
//! (`kasirmu_core::kasirpkg::import_kasirpkg`).
//!
//! The import path is: 512-byte JSON header -> version/AAD rule ->
//! salt/nonce hex -> Argon2id -> AES-256-GCM decrypt -> bounded zstd
//! decode -> payload JSON -> per-collection row caps. Fuzzing the raw
//! file bytes alone can only reach the header: arbitrary ciphertext
//! fails the GCM tag, so the zstd decoder and row caps — the bounds
//! that stop a crafted package expanding without limit — would never
//! execute, and every header-valid input would pay a full Argon2id
//! derivation (~19 MiB, 2 iterations).
//!
//! So this target drives the feature-gated seam
//! `kasirmu_core::kasirpkg::fuzz_import_kasirpkg` (the same import
//! code with a fixed key and small limits: 256 KiB compressed /
//! 256 KiB decompressed / 4096 rows) and builds envelopes around
//! arbitrary inner bytes, the same trick the bounded-import tests
//! use. Input grammar:
//!
//! * mode 0: the rest is a raw package, fed to the seam as-is
//!   (header parse, version, salt/nonce, tag failure, size cap).
//! * mode 1: the rest is plaintext; the harness zstd-compresses and
//!   encrypts it into a valid envelope (payload JSON + row caps).
//! * mode 2: the rest is already the compressed form; the harness
//!   encrypts it as-is (arbitrary zstd frames, expansion bombs).
//!
//! Byte 1 picks the format version written into the header (1 = no
//! AAD, 2 = header bound as AAD, anything else = unsupported-version
//! refusal). The header the harness writes is otherwise well-formed;
//! mode 0 is where header mutations live.
//!
//! Requires the `kasirmu-core-fuzz` feature (which enables
//! kasirmu-core's `fuzz` seam):
//!   `cargo fuzz run --features kasirmu-core-fuzz kasirpkg_import`
//! Seed corpus: `corpus/kasirpkg_import/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
use aead::{Aead, KeyInit, Payload};
#[cfg(feature = "kasirmu-core-fuzz")]
use aes_gcm::Aes256Gcm;
#[cfg(feature = "kasirmu-core-fuzz")]
use kasirmu_core::kasirpkg::{FUZZ_KASIRPKG_KEY, fuzz_import_kasirpkg};

/// The fixed 512-byte header block length of the format.
#[cfg(feature = "kasirmu-core-fuzz")]
const HEADER_LEN: usize = 512;

/// Wrap `compressed` in a well-formed envelope of the given format
/// version, encrypted to the seam's fixed key.
#[cfg(feature = "kasirmu-core-fuzz")]
fn envelope(version: u32, compressed: &[u8]) -> Vec<u8> {
    let header = serde_json::json!({
        "version": version,
        "store_name": "Fuzz Store",
        "app_version": "0.0.43",
        "created_at": "2026-12-26T00:00:00Z",
        "data_types": ["products"],
        // 16-byte salt / 12-byte nonce, hex — the lengths import demands.
        "salt": "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        "nonce": "050505050505050505050505",
        "features": {},
    });
    let header_json = serde_json::to_vec(&header).expect("fixture header serializes");
    assert!(header_json.len() <= HEADER_LEN, "fixture header must fit");
    let mut padded = vec![b' '; HEADER_LEN];
    padded[..header_json.len()].copy_from_slice(&header_json);

    let cipher = Aes256Gcm::new_from_slice(&FUZZ_KASIRPKG_KEY).expect("fixed key length");
    let aad: &[u8] = if version == 1 { &[] } else { &padded };
    let nonce = aes_gcm::aead::array::Array::from([5u8; 12]);
    let ciphertext = cipher
        .encrypt(
            &nonce,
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

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    // The seam's compressed cap is 256 KiB; cap the harness input
    // below it so mode 1/2 envelopes stay admissible and the inner
    // bounds (decompressed size, row count) are what refuse.
    if data.len() < 2 || data.len() > 128 * 1024 {
        return;
    }
    let (mode, version_byte, rest) = (data[0] % 3, data[1], &data[2..]);
    let version = match version_byte % 4 {
        0 => 1,
        1 => 2,
        2 => 0,
        _ => u32::from(version_byte),
    };
    let package = match mode {
        0 => rest.to_vec(),
        1 => {
            let compressed = match zstd::encode_all(std::io::Cursor::new(rest), 3) {
                Ok(c) => c,
                Err(_) => return,
            };
            envelope(version, &compressed)
        }
        _ => envelope(version, rest),
    };

    // Any input either imports cleanly or fails with a typed error;
    // a panic anywhere in header/zstd/row-cap handling is the bug.
    if let Ok((header, payload)) = fuzz_import_kasirpkg(&package) {
        // The seam's small limits are part of its contract: an Ok
        // result must respect them, and the header verdict must be
        // derived from the version, never claimed by the file.
        // Every collection the seam caps, not just the two required
        // ones: sales/customers/users/settings crossing the cap on an
        // Ok result is the same bug as products crossing it, and the
        // shared sale-lines budget is part of the same contract.
        assert!(payload.products.len() <= 4096, "row cap crossed on Ok");
        assert!(payload.categories.len() <= 4096, "row cap crossed on Ok");
        for (collection, rows) in [
            ("sales", &payload.sales),
            ("customers", &payload.customers),
            ("users", &payload.users),
            ("settings", &payload.settings),
        ] {
            assert!(
                rows.as_ref().map_or(0, Vec::len) <= 4096,
                "{collection} row cap crossed on Ok"
            );
        }
        let sale_lines: usize = payload
            .sales
            .iter()
            .flatten()
            .filter_map(|sale| sale.get("lines").and_then(|lines| lines.as_array()))
            .map(Vec::len)
            .sum();
        assert!(sale_lines <= 4096, "sale-lines budget crossed on Ok");
        assert_eq!(
            header.header_authenticated,
            header.version >= 2,
            "header_authenticated must derive from the format version"
        );
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz kasirpkg_import
});

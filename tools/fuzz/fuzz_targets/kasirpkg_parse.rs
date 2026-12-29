//! Fuzz target for `.kasirpkg` archive parsing (PLG-01/PLG-06 boundary).
//!
//! Feeds arbitrary bytes to `KasirpkArchive::from_bytes` — the same entry
//! classification, manifest validation, and resource-limit enforcement that
//! a future package installer would run over an untrusted archive. The
//! parser must:
//!
//!   * never panic on any byte sequence (traversal names, absurd sizes,
//!     compression-ratio bombs, malformed zip headers),
//!   * reject path-traversal entries, and
//!   * enforce the archive resource limits (entry count, compressed /
//!     uncompressed sizes, compression ratio).
//!
//! A panic here is a real bug in the hardened parser — the fuzz gate in
//! CI uploads the crashing input as an artifact.
//!
//! This target requires the `kasirmu-plugin-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-plugin-fuzz kasirpkg_parse`

#![no_main]

use libfuzzer_sys::fuzz_target;

// When kasirmu-plugin-fuzz feature is not enabled, compile a no-op stub so the
// binary still links cleanly without pulling in kasirmu-plugin's C deps.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fuzz_target!(|data: &[u8]| {
    // `from_bytes` runs the full parse: zip open, entry classification,
    // resource-limit checks, and manifest.json validation. Errors are the
    // expected outcome for most inputs. An Ok result is the stronger
    // claim and the oracle checks it: discarding the result would let a
    // parser that accepts traversal names, oversized entries, or a
    // second manifest pass this target forever, as long as it never
    // panicked. Every invariant below is one the parser documents
    // (PLG-01 entry-name sanitisation, PLG-06 resource limits, single
    // manifest with a usable identity).
    use kasirmu_plugin::package::KasirpkEntry;
    let Ok(archive) = kasirmu_plugin::package::KasirpkArchive::from_bytes(data, "fuzz.kasirpkg")
    else {
        return;
    };

    assert!(archive.len() <= 512, "entry-count cap crossed on Ok");
    let manifest = archive.manifest().expect("Ok archive carries a manifest");
    let manifest = manifest.as_object().expect("manifest is a JSON object");
    for field in ["id", "name", "version"] {
        let value = manifest
            .get(field)
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("manifest field {field} is a string on Ok"));
        assert!(!value.trim().is_empty(), "manifest field {field} non-blank");
    }

    let mut folded_names = std::collections::HashSet::new();
    let mut manifest_entries = 0usize;
    let mut total_uncompressed = 0u64;
    for (name, entry) in archive.entries() {
        assert!(!name.contains('\\'), "stored name normalised: {name:?}");
        assert!(!name.starts_with('/'), "no absolute entry: {name:?}");
        for component in name.split('/') {
            assert!(
                !matches!(component, "" | "." | ".."),
                "no empty/dot/dotdot component: {name:?}"
            );
            assert!(
                !component.ends_with('.') && !component.ends_with(' '),
                "no Windows-rewritten component: {name:?}"
            );
            assert!(!component.contains(':'), "no ADS colon: {name:?}");
        }
        assert!(
            !name.chars().any(|c| {
                c.is_control()
                    || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            }),
            "no Windows-illegal/control/bidi character: {name:?}"
        );
        assert!(
            folded_names.insert(name.to_lowercase()),
            "no case-folded duplicate entry: {name:?}"
        );

        let filename = name.rsplit('/').next().unwrap_or(name);
        match entry {
            KasirpkEntry::Manifest(_) => {
                manifest_entries += 1;
                assert_eq!(filename, "manifest.json");
            }
            KasirpkEntry::Script(script) => {
                assert_eq!(script, filename);
                assert!(
                    filename.ends_with(".lua"),
                    "script classification: {name:?}"
                );
            }
            KasirpkEntry::Migration(migration) => {
                assert_eq!(migration, filename);
                assert!(
                    filename.ends_with(".sql"),
                    "migration classification: {name:?}"
                );
            }
            KasirpkEntry::Other(other) => {
                assert_eq!(other, filename);
                assert!(
                    !filename.ends_with(".lua") && !filename.ends_with(".sql"),
                    "other classification: {name:?}"
                );
            }
        }

        let contents = archive
            .read_entry_exact(name)
            .unwrap_or_else(|| panic!("listed entry readable by exact name: {name:?}"));
        assert!(
            contents.len() as u64 <= 16 * 1024 * 1024,
            "per-entry uncompressed cap crossed on Ok: {name:?}"
        );
        total_uncompressed += contents.len() as u64;
    }
    assert_eq!(manifest_entries, 1, "exactly one manifest entry on Ok");
    assert!(
        total_uncompressed <= 64 * 1024 * 1024,
        "total uncompressed cap crossed on Ok"
    );
});

#[cfg(not(feature = "kasirmu-plugin-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-plugin-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-plugin-fuzz kasirpkg_parse
});

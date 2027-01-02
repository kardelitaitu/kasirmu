//! Fuzz target for restore-candidate validation
//! (`kasirmu_core::db::recovery::validate_candidate`).
//!
//! A restore replaces the only copy of a merchant data set, and the candidate
//! file is untrusted: it may be truncated, corrupt, oversize, or carry
//! planted schema (triggers/views) that would run against the live database
//! after promotion. The gate must, for arbitrary bytes, satisfy an exact
//! oracle — not merely avoid panicking:
//!
//!   * the full report (verdict, reason, candidate schema, build schema) is
//!     deterministic across repeated judging of the same bytes;
//!   * judging is read-only: candidate bytes are unchanged and no
//!     `-wal`/`-shm`/`-journal` sidecar appears beside it;
//!   * a file without the SQLite header (or shorter than the 100-byte
//!     header) is exactly `Corrupt` with no candidate schema — never
//!     restorable, never `NewerThanThisBuild`;
//!   * a header whose page-size, file-format-version, payload-fraction or
//!     text-encoding fields are outside the SQLite format's legal values is
//!     exactly `Corrupt` with no candidate schema;
//!   * verdict and schema dates agree: `Acceptable` means the candidate's
//!     newest dated migration is dated exactly as this build's,
//!     `OlderButAcceptable` means it carries none or an older date, and
//!     `NewerThanThisBuild` means it carries a date at or after this
//!     build's (the same-date unknown-migration arm included);
//!   * a header whose page-size, file-format-version, payload-fraction or
//!     text-encoding fields are outside the SQLite format's legal values is
//!     exactly `Corrupt` with no candidate schema;
//!   * the reason names the schema it judged: the candidate's for a dated
//!     older/newer verdict, this build's for an acceptable one;
//!   * `into_result` accepts exactly the restorable verdicts, and its
//!     refusal carries the report's reason verbatim; and
//!   * the candidate is always hashable for the prepare/boot pin, as a
//!     deterministic 64-char lowercase hex SHA-256 of the file's bytes
//!     (same bytes at another path hash alike, one flipped byte does not),
//!     whatever the verdict.
//!
//! This target requires the `kasirmu-core-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-core-fuzz restore_candidate`

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    use kasirmu_core::db::recovery::{CandidateVerdict, candidate_sha256, validate_candidate};
    use std::sync::atomic::{AtomicU64, Ordering};

    // The `YYYYMMDD` key of a date-shaped migration id, mirroring the
    // production gate's comparison key.
    fn date_key(id: &str) -> Option<u32> {
        let prefix = id.get(..8)?;
        if prefix.bytes().all(|b| b.is_ascii_digit()) {
            prefix.parse().ok()
        } else {
            None
        }
    }

    // Bound the work per iteration: integrity_check over a crafted file is
    // the expensive part, and the production size cap is far above this.
    if data.len() > 256 * 1024 {
        return;
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "kasirmu-fuzz-restore-{}-{}.db",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let sidecars: Vec<std::path::PathBuf> = ["-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| {
            let mut name = path.clone().into_os_string();
            name.push(suffix);
            std::path::PathBuf::from(name)
        })
        .collect();
    for sidecar in &sidecars {
        let _ = std::fs::remove_file(sidecar);
    }
    if std::fs::write(&path, data).is_err() {
        return;
    }

    let first = validate_candidate(&path);
    let second = validate_candidate(&path);

    // Determinism of the whole report, not just the verdict.
    assert_eq!(
        first.verdict, second.verdict,
        "verdict must be deterministic"
    );
    assert_eq!(first.reason, second.reason, "reason must be deterministic");
    assert_eq!(
        first.candidate_schema, second.candidate_schema,
        "candidate schema must be deterministic"
    );
    assert_eq!(
        first.build_schema, second.build_schema,
        "build schema must be deterministic"
    );
    assert!(!first.reason.is_empty(), "every verdict carries a reason");
    if let Some(build) = &first.build_schema {
        assert!(
            date_key(build).is_some(),
            "build schema {build:?} must be date-shaped"
        );
    }
    if let Some(candidate) = &first.candidate_schema {
        assert!(
            date_key(candidate).is_some(),
            "candidate schema {candidate:?} must be date-shaped"
        );
    }

    // Read-only judging: bytes unchanged, no sidecars created.
    assert_eq!(
        std::fs::read(&path).unwrap(),
        data,
        "validation must not modify the candidate"
    );
    for sidecar in &sidecars {
        assert!(
            !sidecar.exists(),
            "validation must not create sidecar {sidecar:?}"
        );
    }

    // Header oracle: no SQLite header (or a truncated one) is exactly
    // Corrupt and reports no candidate schema.
    let has_header = data.len() >= 100 && &data[..16] == b"SQLite format 3\0";
    if !has_header {
        assert_eq!(
            first.verdict,
            CandidateVerdict::Corrupt,
            "a candidate without a complete SQLite header must be Corrupt"
        );
        assert_eq!(
            first.candidate_schema, None,
            "a headerless candidate reports no schema"
        );
    }

    // Header-field oracle: fields the SQLite format fixes to a small legal
    // set must refuse as Corrupt outside it — a candidate SQLite itself
    // calls "not a database" (or malformed) is never restorable and never
    // newer. Text encoding 0 is tolerated by SQLite, so only values past
    // the defined 1..=3 encodings refuse here.
    if has_header {
        let page_size_field = u16::from_be_bytes([data[16], data[17]]);
        let page_size_legal = page_size_field == 1
            || (512..=32768).contains(&page_size_field) && page_size_field.is_power_of_two();
        let encoding = u32::from_be_bytes([data[56], data[57], data[58], data[59]]);
        let header_legal = page_size_legal
            && matches!(data[18], 1 | 2)
            && matches!(data[19], 1 | 2)
            && data[21] == 64
            && data[22] == 32
            && data[23] == 32
            && encoding <= 3;
        if !header_legal {
            assert_eq!(
                first.verdict,
                CandidateVerdict::Corrupt,
                "a candidate with illegal SQLite header fields must be Corrupt"
            );
            assert_eq!(
                first.candidate_schema, None,
                "an illegal-header candidate reports no schema"
            );
        }
    }

    // Verdict/schema agreement.
    let candidate_key = first.candidate_schema.as_deref().and_then(date_key);
    let build_key = first.build_schema.as_deref().and_then(date_key);
    match first.verdict {
        CandidateVerdict::Acceptable => {
            assert!(has_header, "an acceptable candidate has a SQLite header");
            assert!(
                data.len() >= 512,
                "an acceptable candidate holds at least one page"
            );
            match (candidate_key, build_key) {
                (Some(candidate), Some(build)) => assert_eq!(
                    candidate, build,
                    "Acceptable means candidate date equals build date"
                ),
                (Some(_), None) => {}
                _ => panic!("Acceptable requires a dated candidate schema"),
            }
        }
        CandidateVerdict::OlderButAcceptable => {
            assert!(has_header, "a restorable candidate has a SQLite header");
            assert!(
                data.len() >= 512,
                "a restorable candidate holds at least one page"
            );
            match (candidate_key, build_key) {
                (None, _) => {}
                (Some(candidate), Some(build)) => assert!(
                    candidate < build,
                    "OlderButAcceptable means candidate date is before build date"
                ),
                (Some(_), None) => {
                    panic!("OlderButAcceptable with a dated candidate requires a build date")
                }
            }
        }
        CandidateVerdict::NewerThanThisBuild => {
            assert!(has_header, "a newer candidate was readable SQLite");
            match (candidate_key, build_key) {
                (Some(candidate), Some(build)) => assert!(
                    candidate >= build,
                    "NewerThanThisBuild means candidate date is at or after build date"
                ),
                _ => panic!("NewerThanThisBuild requires dated candidate and build schemas"),
            }
        }
        CandidateVerdict::Corrupt => {
            assert_eq!(
                first.candidate_schema, None,
                "a corrupt candidate reports no schema"
            );
        }
    }

    // Reason fidelity: the explanation names the schema it judged, so an
    // operator reading the refusal sees the same candidate the verdict was
    // computed from — never a stale or fabricated id.
    match first.verdict {
        CandidateVerdict::NewerThanThisBuild | CandidateVerdict::OlderButAcceptable => {
            if let Some(candidate) = &first.candidate_schema {
                assert!(
                    first.reason.contains(candidate.as_str()),
                    "reason {:?} must name candidate schema {candidate:?}",
                    first.reason
                );
            }
        }
        CandidateVerdict::Acceptable => {
            if let Some(build) = &first.build_schema {
                assert!(
                    first.reason.contains(build.as_str()),
                    "reason {:?} must name build schema {build:?}",
                    first.reason
                );
            }
        }
        CandidateVerdict::Corrupt => {}
    }

    // into_result accepts exactly the restorable verdicts, and its refusal
    // carries the report's reason verbatim.
    match first.clone().into_result(&path) {
        Ok(report) => {
            assert!(
                first.verdict.is_restorable(),
                "into_result accepted a refusal"
            );
            assert_eq!(report.verdict, first.verdict);
            assert_eq!(report.reason, first.reason);
            assert_eq!(report.candidate_schema, first.candidate_schema);
        }
        Err(error) => {
            assert!(
                !first.verdict.is_restorable(),
                "into_result refused a restorable candidate"
            );
            assert!(
                error.to_string().contains(&first.reason),
                "refusal {error} must carry the report reason {:?}",
                first.reason
            );
        }
    }

    // Hash pin: always available for a regular file under the size cap,
    // deterministic, and exactly 64 lowercase hex chars.
    let hash = candidate_sha256(&path).expect("a candidate under the cap must be hashable");
    assert_eq!(hash.len(), 64, "SHA-256 hex is 64 chars: {hash:?}");
    assert!(
        hash.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "SHA-256 hex is lowercase: {hash:?}"
    );
    assert_eq!(
        candidate_sha256(&path).unwrap(),
        hash,
        "candidate hash must be deterministic"
    );

    // Hash fidelity: the pin is over the bytes, not the path or the
    // verdict — identical bytes elsewhere hash alike, and flipping one
    // byte changes the pin (the prepare/boot swap defence).
    let copy_path = std::env::temp_dir().join(format!(
        "kasirmu-fuzz-restore-copy-{}-{}.db",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    if std::fs::write(&copy_path, data).is_ok() {
        assert_eq!(
            candidate_sha256(&copy_path).unwrap(),
            hash,
            "identical bytes at another path must hash alike"
        );
        if !data.is_empty() {
            let mut flipped = data.to_vec();
            let last = flipped.len() - 1;
            flipped[last] ^= 0xff;
            if std::fs::write(&copy_path, &flipped).is_ok() {
                assert_ne!(
                    candidate_sha256(&copy_path).unwrap(),
                    hash,
                    "one flipped byte must change the candidate hash"
                );
            }
        }
        let _ = std::fs::remove_file(&copy_path);
    }

    let _ = std::fs::remove_file(&path);
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz restore_candidate
});

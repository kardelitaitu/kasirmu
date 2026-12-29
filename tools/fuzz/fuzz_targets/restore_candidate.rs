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
//!   * verdict and schema dates agree: `Acceptable` means the candidate's
//!     newest dated migration is dated exactly as this build's,
//!     `OlderButAcceptable` means it carries none or an older date, and
//!     `NewerThanThisBuild` means it carries a date at or after this
//!     build's (the same-date unknown-migration arm included);
//!   * `into_result` accepts exactly the restorable verdicts; and
//!   * the candidate is always hashable for the prepare/boot pin, as a
//!     deterministic 64-char lowercase hex SHA-256, whatever the verdict.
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

    // into_result accepts exactly the restorable verdicts.
    assert_eq!(
        first.clone().into_result(&path).is_ok(),
        first.verdict.is_restorable(),
        "into_result must agree with is_restorable"
    );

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

    let _ = std::fs::remove_file(&path);
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz restore_candidate
});

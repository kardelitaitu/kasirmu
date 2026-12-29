//! Fuzz target for restore-candidate validation
//! (`kasirmu_core::db::recovery::validate_candidate`).
//!
//! A restore replaces the only copy of a merchant data set, and the candidate
//! file is untrusted: it may be truncated, corrupt, oversize, or carry
//! planted schema (triggers/views) that would run against the live database
//! after promotion. The gate must, for arbitrary bytes:
//!
//!   * never panic (crafted SQLite pages reach `integrity_check` and the
//!     schema audit),
//!   * never modify the candidate file (judging is read-only), and
//!   * answer deterministically — the same bytes get the same verdict, and
//!     a restorable verdict implies the candidate can be hashed for the
//!     prepare/boot pin.
//!
//! This target requires the `kasirmu-core-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-core-fuzz restore_candidate`

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    use kasirmu_core::db::recovery::{candidate_sha256, validate_candidate};
    use std::sync::atomic::{AtomicU64, Ordering};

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
    if std::fs::write(&path, data).is_err() {
        return;
    }
    let first = validate_candidate(&path);
    let second = validate_candidate(&path);
    assert_eq!(
        first.verdict, second.verdict,
        "verdict must be deterministic"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        data,
        "validation must not modify the candidate"
    );
    if first.verdict.is_restorable() {
        assert!(
            candidate_sha256(&path).is_ok(),
            "a restorable candidate must be hashable for the prepare/boot pin"
        );
    }
    let _ = std::fs::remove_file(&path);
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz restore_candidate
});

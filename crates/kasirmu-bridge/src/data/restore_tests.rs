//! Parser-bound tests for the restore surface (`restore.rs`).

use super::*;

/// Parser bound: restore_status reads the request JSON with the same 64 KiB
/// cap as the boot consumers; oversize is pending-but-unreadable, never
/// buffered whole and never reported as nothing pending.
#[tokio::test]
async fn restore_status_refuses_an_oversize_request() {
    let dir = kasirmu_test_support::tempdir();
    let live = dir.path().join("kasir.db");
    std::fs::write(&live, b"live").unwrap();
    let pad = "x".repeat(128 * 1024);
    std::fs::write(
        restore_request_path(&live),
        format!(
            "{{\"candidate_path\":\"/data/kasirmu/c.db\",\"requested_at\":\"t\",\"verdict\":\"Acceptable\",\"candidate_schema\":null,\"confirmed_store_name\":\"s\",\"candidate_sha256\":\"h\",\"pad\":\"{pad}\"}}"
        ),
    )
    .unwrap();
    let status = restore_status(&live).await.unwrap();
    assert!(status.pending);
    assert!(status.candidate_path.is_none());
    let error = status.error.expect("oversize must be reported");
    assert!(
        error.contains("exceeds the maximum restore-request size"),
        "got: {error}"
    );
}

/// Slice 30c: the candidate metadata fallback. A stat that faults
/// (the generation rotated away between the existence check and the
/// stat) answers `(0, None)` so the list still shows every other
/// generation; a present file answers its real size and stamp.
#[test]
fn s30c_candidate_size_and_modified_faults_open_and_reads_present_files() {
    let dir = kasirmu_test_support::tempdir();
    let missing = dir.path().join("kasir.backup.db");
    assert_eq!(
        candidate_size_and_modified(&missing),
        (0, None),
        "a vanished candidate reports no size and no stamp, never an error"
    );

    let present = dir.path().join("present.backup.db");
    std::fs::write(&present, b"candidate-bytes").unwrap();
    let (size, modified) = candidate_size_and_modified(&present);
    assert_eq!(size, 15, "a present candidate reports its real size");
    assert!(modified.is_some(), "a present candidate reports its stamp");
}

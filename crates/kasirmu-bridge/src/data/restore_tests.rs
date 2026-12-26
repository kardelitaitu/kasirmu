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
            "{{\"candidate_path\":\"/tmp/c.db\",\"requested_at\":\"t\",\"verdict\":\"Acceptable\",\"candidate_schema\":null,\"confirmed_store_name\":\"s\",\"candidate_sha256\":\"h\",\"pad\":\"{pad}\"}}"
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

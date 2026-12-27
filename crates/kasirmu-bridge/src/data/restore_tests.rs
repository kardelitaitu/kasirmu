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

// ── Slice 34c: restore fault doors ──────────────────────────────────
//
// The slice33 ranking left data/restore.rs at two uncovered lines:
// the restore-request encode mapping (a plain string payload cannot
// fail to serialize, so the arm was unreachable through either
// writer) and the bounded reader's open/read fault mapping (the
// status door stats first, so only a vanish-between-stat-and-open
// race reaches it). An encode fault swallowed as empty bytes would
// queue a request the boot path misreads; a read fault swallowed
// as empty would report a pending restore as unreadable JSON
// instead of naming the file it could not read.

#[test]
fn s34c_encode_restore_request_fault_is_internal_and_success_round_trips() {
    struct Unencodable;
    impl serde::Serialize for Unencodable {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("s34c deliberate encode fault"))
        }
    }

    let err = encode_restore_request(&Unencodable)
        .expect_err("an encode fault must refuse, never queue empty bytes");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("encoding the restore request")),
        "encode fault must be Internal naming the encoding: {err:?}"
    );

    // Control: a real request encodes to the JSON the boot path reads.
    let request = RestoreRequest {
        candidate_path: "/data/kasir.backup.db".into(),
        requested_at: "2026-12-27T00:00:00.000Z".into(),
        verdict: "Acceptable".into(),
        candidate_schema: None,
        confirmed_store_name: "Store".into(),
        candidate_sha256: "abc123".into(),
    };
    let bytes = encode_restore_request(&request).expect("a plain request encodes");
    let decoded: RestoreRequest = serde_json::from_slice(&bytes).expect("round-trip");
    assert_eq!(decoded.candidate_path, "/data/kasir.backup.db");
    assert_eq!(decoded.confirmed_store_name, "Store");
}

#[test]
fn s34c_bounded_restore_read_names_a_vanished_request_file() {
    let dir = kasirmu_test_support::tempdir();
    let missing = dir.path().join("kasir.db.restore-request.json");
    let err = read_restore_request_bounded(&missing)
        .expect_err("a vanished request file must refuse, never read as empty");
    assert!(
        err.contains("reading") && err.contains("kasir.db.restore-request.json"),
        "the fault must name the file it could not read: {err}"
    );

    // Control: a present request reads back byte-for-byte.
    std::fs::write(&missing, b"{\"candidate_path\":\"/data/c.db\"}").unwrap();
    assert_eq!(
        read_restore_request_bounded(&missing).unwrap(),
        b"{\"candidate_path\":\"/data/c.db\"}"
    );
}

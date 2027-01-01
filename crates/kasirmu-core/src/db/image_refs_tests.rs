//! Tests for image_refs Store methods (spec 0046b §3.7).
//!
//! Covers refcount maintenance, missing-hash computation, GC, push-queue
//! operations, and the backoff/dead-letter logic.

use super::*;
use crate::migrations;

fn fresh_db() -> rusqlite::Connection {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "busy_timeout", "5000").unwrap();
    migrations::run(&mut conn).unwrap();
    conn
}

// ── Image refs ───────────────────────────────────────────────────────

#[test]
fn ref_image_inserts_new_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "abc123abc123abc1", 1024)
        .unwrap();
    assert!(
        store
            .image_ref_exists("tenant-a", "abc123abc123abc1")
            .unwrap()
    );
}

#[test]
fn ref_image_increments_refcount_on_duplicate() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "abc123abc123abc1", 1024)
        .unwrap();
    store
        .ref_image("tenant-a", "abc123abc123abc1", 2048)
        .unwrap();
    // refcount should be 2
    assert!(
        store
            .image_ref_exists("tenant-a", "abc123abc123abc1")
            .unwrap()
    );
    // bytes should be updated to the latest value
    let bytes: i64 = conn
        .query_row(
            "SELECT bytes FROM image_refs WHERE tenant_id = 'tenant-a' AND hash = 'abc123abc123abc1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bytes, 2048);
}

#[test]
fn unref_image_decrements_refcount() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "abc123abc123abc1", 1024)
        .unwrap();
    store.unref_image("tenant-a", "abc123abc123abc1").unwrap();
    // refcount went to 0 — still exists but refcount=0
    assert!(
        !store
            .image_ref_exists("tenant-a", "abc123abc123abc1")
            .unwrap()
    );
}

#[test]
fn unref_image_idempotent_when_nonexistent() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let affected = store.unref_image("tenant-a", "nonexistent").unwrap();
    assert_eq!(affected, 0);
}

#[test]
fn missing_hashes_returns_absent_hashes() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "1111111111111111", 100)
        .unwrap();
    store
        .ref_image("tenant-a", "2222222222222222", 200)
        .unwrap();
    let candidates = [
        "1111111111111111",
        "3333333333333333",
        "2222222222222222",
        "4444444444444444",
    ];
    let missing = store.missing_hashes("tenant-a", &candidates).unwrap();
    assert_eq!(missing.len(), 2);
    assert!(missing.contains(&"3333333333333333"));
    assert!(missing.contains(&"4444444444444444"));
}

/// The batched `image_refs_present` must agree with the per-hash
/// `image_ref_exists` on EVERY hash — present, absent, zero-refcount (a row
/// that exists but is not active), other-tenant, and repeated — and must
/// answer in the CALLER'S order. This is the equivalence the pack handler
/// depends on when it replaces N `image_ref_exists` calls with one batched
/// call: if the two ever disagree, a pack silently gains or loses a frame.
#[test]
fn image_refs_present_matches_image_ref_exists_for_a_mixed_list() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "0000000000000101", 100)
        .unwrap();
    store
        .ref_image("tenant-a", "0000000000000102", 200)
        .unwrap();
    // refcount is now 0 — the ROW still exists with refcount = 0 until GC,
    // so a batched query that dropped its `refcount > 0` filter would report
    // a stale row as referenced.
    store
        .ref_image("tenant-a", "0000000000000301", 100)
        .unwrap();
    store.unref_image("tenant-a", "0000000000000301").unwrap();
    // A different tenant's active ref must not leak through the filter.
    store
        .ref_image("tenant-b", "0000000000000401", 100)
        .unwrap();
    let candidates = [
        "0000000000000101",
        "0000000000000201",
        "0000000000000102",
        "0000000000000301",
        "0000000000000401",
        "0000000000000202",
        "0000000000000101", // repeated on purpose
    ];
    let expected: Vec<bool> = candidates
        .iter()
        .map(|h| store.image_ref_exists("tenant-a", h).unwrap())
        .collect();
    let got = store.image_refs_present("tenant-a", &candidates).unwrap();
    assert_eq!(
        got, expected,
        "batched answer must equal the per-hash answer, in caller order"
    );
    assert_eq!(
        got,
        vec![true, false, true, false, false, false, true],
        "and that answer must be the literal one, not merely self-consistent"
    );
}

/// An empty list never opens a transaction and never answers for anybody.
#[test]
fn image_refs_present_empty_list_is_empty() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    assert_eq!(
        store.image_refs_present("tenant-a", &[]).unwrap(),
        [] as [bool; 0]
    );
}

/// The chunking, pinned across the boundary: `IMAGE_REFS_IN_CHUNK + 100`
/// candidates force exactly 2 chunks, with present and absent hashes
/// INTERLEAVED on both sides of it. A `present` set that only kept the last
/// chunk's rows would lose every `true` from the first chunk; a chunk that
/// lost the tenant filter would report `tenant-b`'s rows as present.
#[test]
fn image_refs_present_survives_a_list_longer_than_the_chunk() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let total = IMAGE_REFS_IN_CHUNK + 100;
    let candidates: Vec<String> = (0..total)
        .map(|i| {
            // Hash16-shaped candidates: the setters refuse anything else.
            format!("{i:016x}")
        })
        .collect();
    for (i, hash) in candidates.iter().enumerate() {
        if i % 5 == 0 {
            store.ref_image("tenant-b", hash, 100).unwrap();
        } else {
            store.ref_image("tenant-a", hash, 100).unwrap();
        }
    }
    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    let got = store.image_refs_present("tenant-a", &refs).unwrap();
    let expected: Vec<bool> = (0..total).map(|i| i % 5 != 0).collect();
    assert_eq!(got.len(), total);
    assert_eq!(
        got, expected,
        "present-set union across all chunks, in candidate order"
    );
}
#[test]
fn gc_images_deletes_old_zero_refcount_rows() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    // Insert a row and unref it (refcount → 0)
    store
        .ref_image("tenant-a", "5555555555555555", 100)
        .unwrap();
    store.unref_image("tenant-a", "5555555555555555").unwrap();
    // GC with grace=0 should delete it
    let deleted = store.gc_images("tenant-a", 0).unwrap();
    assert_eq!(deleted, vec!["5555555555555555"]);
}

#[test]
fn image_bytes_used_sums_active_refs() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "6666666666666661", 1000)
        .unwrap();
    store
        .ref_image("tenant-a", "6666666666666662", 2000)
        .unwrap();
    store
        .ref_image("tenant-b", "6666666666666663", 4000)
        .unwrap(); // different tenant
    let bytes = store.image_bytes_used("tenant-a").unwrap();
    assert_eq!(bytes, 3000);
}

// ── Push queue ───────────────────────────────────────────────────────

#[test]
fn enqueue_image_push_inserts_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].0, "7777777777777777");
    assert_eq!(batch[0].1, 500);
    assert_eq!(batch[0].2, 0);
}

#[test]
fn push_queue_ignores_duplicate_enqueue() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    store.enqueue_image_push("7777777777777777", 999).unwrap(); // ignored
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].1, 500); // original size preserved
}

#[test]
fn mark_push_success_deletes_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    store.mark_push_attempt("7777777777777777", true).unwrap();
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch, []);
}

#[test]
fn mark_push_failure_bumps_attempts() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    store.mark_push_attempt("7777777777777777", false).unwrap();
    // The row is still queued, but scheduled into the future (backoff), so
    // it must not be due yet. Verify attempts directly.
    let (attempts,): (i32,) = conn
        .query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = '7777777777777777'",
            [],
            |r| Ok((r.get(0)?,)),
        )
        .unwrap();
    assert_eq!(attempts, 1);

    // The backoff is AWS full-jitter lower-bounded at 1 second:
    // `uniform(1, min(30min, 60s * 2^attempts))`. A failed attempt therefore
    // always schedules the row strictly after it was enqueued and out of
    // the immediate due window `peek_push_batch` selects from. (The draw
    // used to include zero, which made an unconditional empty-batch
    // assertion fail on roughly one run in sixty, measured 1/60.)
    let scheduled = {
        let (next,): (String,) = conn
            .query_row(
                "SELECT next_attempt_at FROM image_push_queue WHERE hash = '7777777777777777'",
                [],
                |r| Ok((r.get(0)?,)),
            )
            .unwrap();
        next
    };
    let (enqueued,): (String,) = conn
        .query_row(
            "SELECT enqueued_at FROM image_push_queue WHERE hash = '7777777777777777'",
            [],
            |r| Ok((r.get(0)?,)),
        )
        .unwrap();
    assert!(
        scheduled.as_str() > enqueued.as_str(),
        "a failed attempt must schedule the row strictly AFTER it was \
         enqueued (got next={scheduled} enqueued={enqueued})"
    );
    let batch = store.peek_push_batch(10).unwrap();
    assert!(
        batch.is_empty(),
        "a future next_attempt_at must keep the row out of the due batch"
    );
}

#[test]
fn push_queue_dead_letters_after_8_attempts() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    // Simulate 8 failed attempts
    for _ in 0..8 {
        store.mark_push_attempt("7777777777777777", false).unwrap();
    }
    let batch = store.peek_push_batch(10).unwrap();
    assert!(batch.is_empty(), "dead-lettered entry should be removed");
}

#[test]
fn mark_push_failure_on_absent_hash_is_a_noop() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    // No row was ever enqueued: the bump matches nothing and must not
    // error or invent a queue entry.
    store.mark_push_attempt("7777777777777777", false).unwrap();
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch, []);
}

#[test]
fn mark_push_failure_dead_letters_on_the_ninth_attempt() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    // Eight failures take the counter to 8; the row is still queued
    // (backed off, so not due), not yet dead-lettered.
    for _ in 0..8 {
        store.mark_push_attempt("7777777777777777", false).unwrap();
    }
    let attempts: i64 = conn
        .query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = '7777777777777777'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 8);
    // The ninth failure would take it past 8: dead-letter (delete).
    store.mark_push_attempt("7777777777777777", false).unwrap();
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM image_push_queue WHERE hash = '7777777777777777'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "the ninth failure must dead-letter the entry");
}

#[test]
fn clear_push_entry_removes_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("7777777777777777", 500).unwrap();
    store.clear_push_entry("7777777777777777").unwrap();
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch, []);
}

// `── Dynamic `IN (…)` chunking ────────────────────────

/// The chunk size is a CHUNK SIZE, never a threshold that switches the filter
/// off: a candidate list longer than `IMAGE_REFS_IN_CHUNK` must be
/// read in MORE chunks, and the union of the per-chunk hits must equal what
/// one query over the whole list returns — no chunk skipped, none bleeding
/// into another, tenant scoping intact on every chunk.
///
/// The fixture interleaves present and absent hashes on BOTH sides of the
/// chunk boundary (`IMAGE_REFS_IN_CHUNK + 100` candidates → exactly
/// 2 chunks), so a present hash from the FIRST chunk must still be excluded
/// after the SECOND chunk ran (accumulator = union, not last chunk), and the
/// result must come back in the caller's candidate order (the statement has no
/// ORDER BY and never had one — ordering is the caller's list, not the
/// query's). Absent hashes carry an active `tenant-b` ref so a chunk
/// that dropped the tenant filter would wrongly report them present. A
/// placeholder-numbering regression (the `?1` tenant-id collision
/// class) becomes a parameter-count error or a wrong set, which fails HERE
/// instead of being swallowed by the route handlers' `unwrap_or_default()`
/// into an empty nudge.
#[test]
fn missing_hashes_survives_a_list_longer_than_the_chunk() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let total = IMAGE_REFS_IN_CHUNK + 100; // forces exactly 2 chunks
    let candidates: Vec<String> = (0..total)
        .map(|i| {
            // Hash16-shaped candidates: the setters refuse anything else.
            format!("{i:016x}")
        })
        .collect();
    for (i, hash) in candidates.iter().enumerate() {
        if i % 5 == 0 {
            store.ref_image("tenant-b", hash, 100).unwrap();
        } else {
            store.ref_image("tenant-a", hash, 100).unwrap();
        }
    }
    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    let missing = store.missing_hashes("tenant-a", &refs).unwrap();
    let expected: Vec<String> = candidates
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 5 == 0)
        .map(|(_, h)| h.clone())
        .collect();
    assert_eq!(missing.len(), expected.len());
    let missing: Vec<String> = missing.into_iter().map(str::to_owned).collect();
    assert_eq!(
        missing, expected,
        "result is the candidate-ordered union across all chunks, not the last chunk"
    );
}

/// Mirrors the compile-time `const _: () = assert!(…)` in
/// `image_refs.rs` so raising the chunk past the historical ceiling
/// fails a test run too, not only a build.
// The operands are constants by design; clippy's `const { assert!(..) }` form
// would abort the build, which is the single signal this test duplicates. The
// level has to sit on the function: as a statement attribute on `assert!`
// itself rustc reports `unused_attribute`.
#[allow(clippy::assertions_on_constants)]
#[test]
fn image_refs_in_chunk_stays_under_the_sqlite_ceiling() {
    // SQLITE_MAX_VARIABLE_NUMBER: 32 766 on the bundled 3.4x, 999 pre-3.32.
    assert_eq!(SQLITE_MAX_VARIABLES, 999);
    assert!(IMAGE_REFS_IN_CHUNK + IMAGE_REFS_LEAD_PARAMS < SQLITE_MAX_VARIABLES);
}

#[test]
fn mark_push_attempt_propagates_db_error_when_reading_attempts() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("8888888888888888", 1024).unwrap();

    // Corrupt the attempts column with a blob so reading i32 fails
    conn.execute(
        "UPDATE image_push_queue SET attempts = X'FFFF' WHERE hash = '8888888888888888'",
        [],
    )
    .unwrap();

    let err = store
        .mark_push_attempt("8888888888888888", false)
        .expect_err("database error reading attempts must propagate, not fallback to (0,)");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}
/// **IMG-01.** The image file store is content-addressed in ONE shared
/// directory while refcounts are per tenant, so the GC has to ask whether
/// ANOTHER tenant still holds an active reference before it deletes a file.
#[test]
fn image_hash_still_referenced_sees_another_tenants_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "9999999999999999", 100)
        .unwrap();
    store
        .ref_image("tenant-b", "9999999999999999", 100)
        .unwrap();

    // Tenant A retires its last product: its row hits zero, tenant B's does not.
    store.unref_image("tenant-a", "9999999999999999").unwrap();
    assert!(
        store
            .image_hash_still_referenced("9999999999999999")
            .unwrap(),
        "tenant B's active reference must keep the shared file alive"
    );

    // Only when the LAST tenant lets go may the file be reclaimed.
    store.unref_image("tenant-b", "9999999999999999").unwrap();
    assert!(
        !store
            .image_hash_still_referenced("9999999999999999")
            .unwrap(),
        "no active reference left anywhere means the file is reclaimable"
    );
}

/// IMG-WORKER-RACE-01: two workers racing the same hash must not both
/// read attempts=N and both write N+1 - a silent lost update that
/// under-counts the backoff schedule. The bump is one atomic UPDATE, so
/// every worker that reports Ok has incremented the counter exactly once:
/// attempts must equal the number of landed workers, and all 8 must land.
///
/// The Coverage Floors job once failed this 2/200 rounds at 118 s for the
/// test (next-slowest test in the job: 28 s). That was not a lost update:
/// the workers opened raw connections without the production
/// `synchronous=NORMAL` (see below), so 1,600 FULL-synchronous commits
/// queued eight deep on a saturated runner pushed waiters past their 5 s
/// `busy_timeout`, and the old assertion counted a visible
/// `database is locked` error exactly like a silent lost update. Holding
/// the write lock 5.6 s in round 0 reproduces the shape deterministically:
/// landed=1, attempts=1, seven `database is locked` errors - attempts
/// still equals landed. The failure message now separates the two modes.
///
/// A shared FILE database (not in-memory) is required: a lost update needs
/// two connections, and SQLite in-memory databases cannot be opened twice.
fn race_db() -> (String, rusqlite::Connection) {
    let path = format!(
        "{}/img-race-{}-{}.db",
        std::env::temp_dir().display(),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "busy_timeout", "5000").unwrap();
    migrations::run(&mut conn).unwrap();
    (path, conn)
}

#[test]
fn mark_push_failure_serializes_across_workers() {
    const WORKERS: usize = 8;
    const ROUNDS: usize = 200;
    let (path, setup) = race_db();
    let mut lost = 0usize;
    // First failing round, verbatim: a worker ERROR (e.g. SQLITE_BUSY after
    // the busy_timeout) and a silent lost update (all workers Ok, counter
    // short) are different defects with different fixes, and counting both
    // as "lost" is what made the CI failure undiagnosable.
    let mut first_failure: Option<String> = None;
    for round in 0..ROUNDS {
        let hash = format!("{round:016x}");
        {
            let store = Store::new(&setup);
            store.enqueue_image_push(&hash, 1024).unwrap();
        }
        let mut handles = Vec::new();
        for _ in 0..WORKERS {
            let p = path.clone();
            let h = hash.clone();
            handles.push(std::thread::spawn(move || {
                let conn = rusqlite::Connection::open(&p).unwrap();
                // The production per-connection PRAGMA set `migrations::run`
                // applies (WAL is a property of the file, set by race_db).
                // Omitting `synchronous=NORMAL` here was the CI failure:
                // every commit fsynced at FULL, unlike any real worker.
                conn.pragma_update(None, "busy_timeout", "5000").unwrap();
                conn.pragma_update(None, "synchronous", "NORMAL").unwrap();
                conn.pragma_update(None, "foreign_keys", "ON").unwrap();
                let store = Store::new(&conn);
                store
                    .mark_push_attempt(&h, false)
                    .map_err(|e| e.to_string())
            }));
        }
        let results: Vec<Result<(), String>> =
            handles.into_iter().map(|h| h.join().unwrap()).collect();
        let landed: usize = results.iter().filter(|r| r.is_ok()).count();
        let errors: Vec<&str> = results
            .iter()
            .filter_map(|r| r.as_ref().err().map(String::as_str))
            .collect();
        let attempts = setup
            .query_row(
                "SELECT attempts FROM image_push_queue WHERE hash = ?1",
                [&hash],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .unwrap()
            .unwrap_or(-1);
        if landed != WORKERS || attempts != WORKERS as i64 {
            lost += 1;
            if first_failure.is_none() {
                first_failure = Some(format!(
                    "round {round}: landed={landed}/{WORKERS} attempts={attempts} errors={errors:?}"
                ));
            }
        }
    }
    std::fs::remove_file(&path).ok();
    assert_eq!(
        lost,
        0,
        "{lost} of {ROUNDS} rounds lost an update across {WORKERS} workers; \
         first failure: {}",
        first_failure.as_deref().unwrap_or("<none>")
    );
}

// ── Hash16 grammar at the setters ────────────────────────────────────
//
// A stored hash is later interpolated into filesystem paths
// (`{hash}.webp`) and URLs (`/api/v1/images/{hash}`), so the setters that
// WRITE hash strings must refuse anything outside the 16-lowercase-hex
// grammar instead of persisting it for a later consumer to trip over.

#[test]
fn ref_and_enqueue_refuse_hashes_outside_the_hash16_grammar() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    for bad in [
        "../escape",
        "..%2fescape",
        "0123456789ABCDEF",  // uppercase
        "0123456789abcde",   // too short
        "0123456789abcdef0", // too long
        "0123456789abcdeg",  // non-hex
        "",
        "abc123",
    ] {
        let err = store
            .ref_image("tenant-a", bad, 100)
            .expect_err("ref_image must refuse a non-hash16 hash");
        assert!(
            matches!(err, CoreError::Validation { field: "hash", .. }),
            "ref_image({bad:?}) must be a hash validation error, got {err:?}"
        );
        let err = store
            .enqueue_image_push(bad, 100)
            .expect_err("enqueue_image_push must refuse a non-hash16 hash");
        assert!(
            matches!(err, CoreError::Validation { field: "hash", .. }),
            "enqueue_image_push({bad:?}) must be a hash validation error, got {err:?}"
        );
    }
    let refs: i64 = conn
        .query_row("SELECT COUNT(*) FROM image_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(refs, 0, "no refused hash may be stored");
    let queued: i64 = conn
        .query_row("SELECT COUNT(*) FROM image_push_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(queued, 0, "no refused hash may be queued");
    // The grammar itself still passes.
    store
        .ref_image("tenant-a", "0123456789abcdef", 100)
        .unwrap();
    store.enqueue_image_push("0123456789abcdef", 100).unwrap();
}

#[test]
fn hash16_newtype_parses_only_the_grammar() {
    let hash = Hash16::parse("0123456789abcdef").unwrap();
    assert_eq!(hash.as_str(), "0123456789abcdef");
    assert_eq!(hash.to_string(), "0123456789abcdef");
    assert_eq!(&*hash, "0123456789abcdef");
    assert!(Hash16::is_valid("0123456789abcdef"));
    for bad in ["", "0123456789ABCDEF", "../escape", "0123456789abcdeg"] {
        assert!(!Hash16::is_valid(bad), "{bad:?}");
        assert!(Hash16::parse(bad).is_err(), "{bad:?}");
        assert!(Hash16::try_from(bad).is_err(), "{bad:?}");
    }
    // The refusal must not echo the caller-controlled value.
    let err = Hash16::parse("../escape").unwrap_err();
    assert!(
        !err.to_string().contains("escape"),
        "error must not echo the refused hash: {err}"
    );
}

#[test]
fn ref_image_refuses_negative_bytes_instead_of_minting_quota_headroom() {
    // `bytes` is the quota accounting `image_bytes_used` sums, and the
    // column carries no CHECK: a negative value stored here subtracts
    // from the tenant total. Mirror of the pg `ref_image` refusal.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store
        .ref_image("tenant-a", "0123456789abcdef", 100)
        .unwrap();
    for negative in [-1, i64::MIN] {
        // Fresh insert path.
        let err = store
            .ref_image("tenant-a", "0123456789abcde0", negative)
            .expect_err("negative bytes must be refused, not subtracted from quota");
        assert!(
            matches!(err, CoreError::Validation { field: "bytes", .. }),
            "bytes={negative}: expected bytes validation error, got {err:?}"
        );
        // Conflict/update path: must not overwrite the stored bytes or
        // bump the refcount either.
        let err = store
            .ref_image("tenant-a", "0123456789abcdef", negative)
            .expect_err("negative bytes must be refused on the update path too");
        assert!(
            matches!(err, CoreError::Validation { field: "bytes", .. }),
            "bytes={negative}: expected bytes validation error, got {err:?}"
        );
    }
    let (refcount, bytes): (i64, i64) = conn
        .query_row(
            "SELECT refcount, bytes FROM image_refs \
             WHERE tenant_id = 'tenant-a' AND hash = '0123456789abcdef'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((refcount, bytes), (1, 100), "refused calls stored nothing");
    assert!(
        !store
            .image_ref_exists("tenant-a", "0123456789abcde0")
            .unwrap(),
        "no row may be created by a refused call"
    );
    assert_eq!(store.image_bytes_used("tenant-a").unwrap(), 100);
    // Zero stays legitimate (empty upload bookkeeping costs nothing).
    store.ref_image("tenant-a", "0123456789abcde0", 0).unwrap();
    assert_eq!(store.image_bytes_used("tenant-a").unwrap(), 100);
}

#[test]
fn enqueue_image_push_refuses_negative_size_bytes() {
    // `size_bytes` is the stored size accounting for the pending upload
    // (producer: the transcoded WebP's byte length) and the column carries
    // no CHECK: a negative value is corrupt accounting that any sum over
    // the queue would subtract. Mirror of the `ref_image` bytes refusal.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.enqueue_image_push("0123456789abcdef", 100).unwrap();
    for negative in [-1, i64::MIN] {
        // Fresh insert path.
        let err = store
            .enqueue_image_push("0123456789abcde0", negative)
            .expect_err("negative size_bytes must be refused, not queued");
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "size_bytes",
                    ..
                }
            ),
            "size_bytes={negative}: expected size_bytes validation error, got {err:?}"
        );
        // Ignored-duplicate path: INSERT OR IGNORE would silently accept
        // the call today; validation must run before the insert so a
        // refused size is refused even when the hash is already queued,
        // and the stored row stays untouched.
        let err = store
            .enqueue_image_push("0123456789abcdef", negative)
            .expect_err("negative size_bytes must be refused on the duplicate path too");
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "size_bytes",
                    ..
                }
            ),
            "size_bytes={negative}: expected size_bytes validation error, got {err:?}"
        );
    }
    let batch = store.peek_push_batch(10).unwrap();
    assert_eq!(batch.len(), 1, "refused calls queued nothing: {batch:?}");
    assert_eq!(batch[0].0, "0123456789abcdef");
    assert_eq!(batch[0].1, 100, "stored size untouched by refused calls");
    // Zero stays legitimate, mirroring `ref_image` (empty bookkeeping row
    // costs nothing and subtracts nothing).
    store.enqueue_image_push("0123456789abcde0", 0).unwrap();
    assert_eq!(store.peek_push_batch(10).unwrap().len(), 2);
}

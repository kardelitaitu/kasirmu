//! Tests for the image push scheduler (spec 0046b §3.6).

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use std::collections::HashMap;

// ── Helpers ──────────────────────────────────────────────────────────

/// Build a scheduler backed by an in-memory DB and a temp cache dir.
fn test_scheduler(cache_dir: &std::path::Path) -> ImagePushScheduler {
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    ImagePushScheduler {
        db,
        cache_dir: cache_dir.to_path_buf(),
        client: super::bounded_http_client(),
    }
}

/// Extract the batch frames parsing — used to verify the build logic.
/// Returns (frames_bytes, hashes) for a set of (hash, bytes) files.
fn build_frames(files: &[(&str, &[u8])]) -> (Vec<u8>, Vec<String>) {
    let mut frames = Vec::new();
    let mut hashes = Vec::new();
    for (hash, bytes) in files {
        frames.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        frames.extend_from_slice(bytes);
        hashes.push((*hash).to_owned());
    }
    (frames, hashes)
}

/// A gate-valid image: VP8L header declaring `seed`x1 (<=512), with its
/// real content hash. Distinct seeds give distinct hashes/bytes.
fn valid_image(seed: u32) -> (String, Vec<u8>) {
    // VP8L packs (width - 1) in the low 14 bits and (height - 1) above;
    // height is 1 here, so the high field is zero.
    let packed = seed - 1;
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&packed.to_le_bytes());
    let mut data = Vec::new();
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(b"WEBP");
    data.extend_from_slice(b"VP8L");
    data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    data.extend_from_slice(&payload);
    if payload.len() % 2 == 1 {
        data.push(0);
    }
    let riff_size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    (sha256_hex16(&data), data)
}

#[tokio::test]
async fn read_pushable_image_gates_hash_dimension_and_size() {
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let (hash, bytes) = valid_image(3);
    std::fs::write(tmp.join("images").join(format!("{hash}.webp")), &bytes).unwrap();
    assert_eq!(read_pushable_image(&tmp, &hash).await, Some(bytes));

    // Traversal-shaped queue hash never reaches the filesystem path.
    assert_eq!(read_pushable_image(&tmp, "../../etc/passwd").await, None);
    assert_eq!(read_pushable_image(&tmp, "AAAAAAAAAAAAAAA1").await, None);

    // Legacy oversize-dimension file under its real hash: refused.
    let packed = (16384u32 - 1) | ((16384u32 - 1) << 14);
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&packed.to_le_bytes());
    let mut bomb = Vec::new();
    bomb.extend_from_slice(b"RIFF");
    bomb.extend_from_slice(&0u32.to_le_bytes());
    bomb.extend_from_slice(b"WEBP");
    bomb.extend_from_slice(b"VP8L");
    bomb.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bomb.extend_from_slice(&payload);
    bomb.push(0);
    let riff_size = (bomb.len() - 8) as u32;
    bomb[4..8].copy_from_slice(&riff_size.to_le_bytes());
    let bomb_hash = sha256_hex16(&bomb);
    std::fs::write(tmp.join("images").join(format!("{bomb_hash}.webp")), &bomb).unwrap();
    assert_eq!(read_pushable_image(&tmp, &bomb_hash).await, None);

    // Hash-mismatched content refused.
    let (other_hash, _) = valid_image(4);
    std::fs::write(
        tmp.join("images").join(format!("{other_hash}.webp")),
        valid_image(5).1,
    )
    .unwrap();
    assert_eq!(read_pushable_image(&tmp, &other_hash).await, None);
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── Frame-building ──────────────────────────────────────────────────

#[test]
fn build_frames_encodes_length_prefixes() {
    let a = b"hello";
    let b2 = b"world!";
    let (frames, hashes) = build_frames(&[("aaaaaaaaaaaaaaaa", a), ("bbbbbbbbbbbbbbbb", b2)]);
    assert_eq!(hashes.len(), 2);
    // 4-byte length prefix + 5 bytes, then 4-byte prefix + 6 bytes.
    assert_eq!(frames.len(), 4 + 5 + 4 + 6);
    assert_eq!(&frames[0..4], &5u32.to_be_bytes());
    assert_eq!(&frames[4..9], a);
    assert_eq!(&frames[9..13], &6u32.to_be_bytes());
    assert_eq!(&frames[13..19], b2);
}

#[test]
fn build_frames_matches_endpoint_contract() {
    // The cloud batch endpoint reads length-prefixed big-endian frames.
    let files = [("cccccccccccccccc", &[1u8, 2, 3, 4][..])];
    let (frames, hashes) = build_frames(&files);
    assert_eq!(hashes, vec!["cccccccccccccccc".to_owned()]);
    assert_eq!(frames, [0, 0, 0, 4, 1, 2, 3, 4]);
}

// ── Scheduler drain logic ────────────────────────────────────────────

#[tokio::test]
async fn drain_once_noop_when_sync_disabled() {
    // Fresh DB: sync disabled → config None → drain is a no-op.
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(&tmp).unwrap();
    let sched = test_scheduler(&tmp);
    sched.drain_once().await; // must not panic
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn drain_once_noop_when_queue_empty() {
    // Enable sync + point at a dead URL. With an empty queue, no HTTP call.
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(&tmp).unwrap();
    let sched = test_scheduler(&tmp);
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        // no enqueue → empty
        let _ = store;
    }
    sched.drain_once().await; // no HTTP attempt
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A push-queue read that FAILS must not be treated as an empty queue.
///
/// `drain_once` read the batch with `.unwrap_or_default()`, so a failed read
/// became an empty `pending`, the file loop below never ran, and the cycle ended
/// having logged nothing -- indistinguishable from the genuinely-empty queue,
/// which at least logs a `trace!`. Every other failure in this module logs
/// (`warn!` when it degrades, `error!` when it is real), so a broken read was the
/// one silent path and the image queue would simply stop draining with no operator
/// signal anywhere.
///
/// This drives `read_push_batch`, the extracted helper, because `drain_once`
/// returns early on BOTH the failure and the empty case -- so no assertion on the
/// scheduler can tell them apart, and this crate has no tracing-capture harness to
/// read the log. The helper's `None` is the distinction, which is why it was
/// extracted rather than fixed in place.
///
/// NOTE: an earlier version of this pin drove `peek_push_batch` directly and
/// asserted it errors on a dropped table. That passed BOTH before and after the
/// fix -- it tested unchanged core code, not this defect -- so it was replaced.
#[tokio::test]
async fn read_push_batch_returns_none_when_the_queue_table_is_unreadable() {
    let db = migrations::fresh_db();
    let store = Store::new(&db);

    // Happy path first, so the failure below is the only change.
    let hash = "b".repeat(16);
    store.enqueue_image_push(&hash, 16).unwrap();
    let pending = read_push_batch(&store).expect("a readable queue must yield a batch");
    assert_eq!(pending.len(), 1);

    // Drop the table: the SELECT can no longer be prepared.
    db.execute_batch("DROP TABLE image_push_queue;").unwrap();

    assert!(
        read_push_batch(&store).is_none(),
        "an unreadable queue must be `None`, not an empty batch"
    );
}

#[tokio::test]
async fn drain_once_enqueues_and_marks_failed_on_network_error() {
    // A dead port (127.0.0.1:1) makes the POST fail → all hashes marked
    // as failed attempts (queue retains them with bumped attempts).
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);

    let (hash_a, bytes_a) = valid_image(1);
    // Write the WebP file to the cache dir.
    std::fs::write(tmp.join("images").join(format!("{hash_a}.webp")), &bytes_a).unwrap();

    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        store
            .enqueue_image_push(&hash_a, bytes_a.len() as i64)
            .unwrap();
    }

    sched.drain_once().await;

    // After the failed attempt the queue row still exists with attempts = 1.
    let db = sched.db.lock().await;
    let store = Store::new(&db);
    let pending = store.peek_push_batch(16).unwrap();
    // Backoff schedules next_attempt_at into the future, so peek returns empty.
    assert!(
        pending.is_empty(),
        "backoff moves the row out of the due window"
    );
    // Verify the row survived with attempts bumped.
    let attempts: i32 = {
        use rusqlite::OptionalExtension;
        db.query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hash_a],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
        .unwrap_or(0)
    };
    assert_eq!(attempts, 1, "one failed attempt recorded");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn batch_outcome_parse_marks_stored_as_success() {
    // Mirrors the parse logic inside drain_once for the success path.
    let json: serde_json::Value = serde_json::json!({
        "results": [
            {"hash": "aaaaaaaaaaaaaaaa", "status": "stored"},
            {"hash": "bbbbbbbbbbbbbbbb", "status": "duplicate"},
            {"hash": "cccccccccccccccc", "status": "rejected"}
        ]
    });
    let mut map: HashMap<String, String> = HashMap::new();
    for item in json["results"].as_array().unwrap() {
        let status = item["status"].as_str().unwrap_or("rejected").to_owned();
        let hash = item["hash"].as_str().unwrap_or_default().to_owned();
        map.insert(hash, status);
    }
    assert_eq!(
        map.get("aaaaaaaaaaaaaaaa").map(|s| s.as_str()),
        Some("stored")
    );
    assert_eq!(
        map.get("bbbbbbbbbbbbbbbb").map(|s| s.as_str()),
        Some("duplicate")
    );
    assert_eq!(
        map.get("cccccccccccccccc").map(|s| s.as_str()),
        Some("rejected")
    );
    assert!(!map.contains_key("dddddddddddddddd"));
}

// ── COR-31: the scheduler's HTTP client must be bounded ─────────────

/// The scheduler used a bare `reqwest::Client::new()`, which has NO
/// timeout. In a daemon that is worse than in a request path: a hung
/// POST to `/api/v1/images:batch` never returns, the drain loop never
/// reaches its next tick, and the queue silently stops draining while
/// the scheduler is still alive. `run_sync_cycle`'s cousin in
/// `rate_sync.rs` carries the same warning.
///
/// Why an `include_str!` assertion and not a behavioural one: reqwest's
/// `Client` does not expose its configured timeouts, so a bounded
/// client and an unbounded one are indistinguishable at runtime. The
/// coupling we care about is "the constructor builds through
/// `Client::builder()` with an explicit timeout", which is a property
/// of the source. (Same technique `apps/cloud-server/src/sync_api_tests.rs`
/// uses for the sync-store source contract.)
#[test]
fn push_client_is_bounded_by_a_timeout() {
    let src = include_str!("image_push.rs");
    assert!(
        src.contains("reqwest::Client::builder()"),
        "the scheduler must build its client through Client::builder() so a timeout can be set",
    );
    assert!(
        src.contains(".connect_timeout("),
        "the scheduler's client must bound the connect phase",
    );
    assert!(
        src.contains(".timeout("),
        "the scheduler's client must bound the total request",
    );
    // The bare constructor must not survive anywhere in the file: a
    // later edit that reintroduces it would restore the unbounded hang.
    assert!(
        !src.contains("client: reqwest::Client::new()"),
        "the bare Client::new() in the constructor is the COR-31 defect; it must not come back",
    );
    // The bearer token and image bytes go to the configured origin
    // only: no env/system proxy, no redirect following.
    assert!(
        src.contains(".no_proxy()"),
        "the push client must not honour env/system proxies"
    );
    assert!(
        src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the push client must not follow redirects with the bearer token"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() fallback may return to the push path"
    );
}

#[test]
fn push_client_build_failure_fails_closed() {
    assert!(
        super::finish_http_client_build::<&str>(Err("tls backend unavailable")).is_none(),
        "a builder failure must fail closed, never fall back to a plain client"
    );
    assert!(
        super::bounded_http_client().is_some(),
        "the bounded client must build in a healthy environment"
    );
}

/// The cloud's missing set is pushed first, queue order preserved within
/// each group, and nothing is dropped or duplicated.
#[test]
fn missing_hashes_are_reordered_first_without_loss() {
    let pending: Vec<(String, i64, i32)> = ["a", "b", "c", "d"]
        .iter()
        .map(|h| (h.to_string(), 10, 0))
        .collect();
    let missing: std::collections::HashSet<String> =
        ["c".to_string(), "a".to_string()].into_iter().collect();
    let ordered = reorder_missing_first(&pending, Some(&missing));
    let hashes: Vec<&str> = ordered.iter().map(|(h, _, _)| h.as_str()).collect();
    assert_eq!(hashes, ["a", "c", "b", "d"]);
    // No missing set (fetch failed) keeps queue order.
    let ordered = reorder_missing_first(&pending, None);
    let hashes: Vec<&str> = ordered.iter().map(|(h, _, _)| h.as_str()).collect();
    assert_eq!(hashes, ["a", "b", "c", "d"]);
}

/// A garbled batch response must fail closed: only an explicit
/// stored/duplicate for that exact hash counts as success; a missing
/// hash, unknown status, or absent entry retries.
#[test]
fn batch_outcomes_fail_closed_on_garbled_response() {
    let json: serde_json::Value = serde_json::json!({
        "results": [
            {"hash": "h1", "status": "stored"},
            {"hash": "h2", "status": "duplicate"},
            {"hash": "h3", "status": "rejected"},
            {"hash": "h4", "status": "mystery"},
            {"status": "stored"},
            {"hash": "h6"}
        ]
    });
    let outcomes = parse_batch_outcomes(&json);
    assert!(outcome_is_success(&outcomes, "h1"));
    assert!(outcome_is_success(&outcomes, "h2"));
    assert!(!outcome_is_success(&outcomes, "h3"));
    assert!(!outcome_is_success(&outcomes, "h4"));
    assert!(!outcome_is_success(&outcomes, "h6"));
    assert!(!outcome_is_success(&outcomes, "absent"));
}

/// An image larger than the whole batch byte cap can never be pushed, so
/// it must be marked failed (toward dead-letter) and must not block the
/// smaller images queued behind it. The frame loop used to `break` on the
/// cap check: the oversized head ended the cycle, nothing was marked, and
/// every later tick repeated the same stall forever.
#[tokio::test]
async fn drain_once_oversized_head_does_not_block_queue() {
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    let big = "b".repeat(16);
    let (small, small_bytes) = valid_image(2);
    let big_bytes = vec![7u8; batch_max_bytes() + 1];
    std::fs::write(tmp.join("images").join(format!("{big}.webp")), &big_bytes).unwrap();
    std::fs::write(
        tmp.join("images").join(format!("{small}.webp")),
        &small_bytes,
    )
    .unwrap();
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        store
            .enqueue_image_push(&big, big_bytes.len() as i64)
            .unwrap();
        store
            .enqueue_image_push(&small, small_bytes.len() as i64)
            .unwrap();
    }
    sched.drain_once().await;
    let db = sched.db.lock().await;
    for hash in [&big, &small] {
        let attempts: i32 = db
            .query_row(
                "SELECT attempts FROM image_push_queue WHERE hash = ?1",
                rusqlite::params![hash],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(attempts, 1, "{hash} must record one failed attempt");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Misconfigured jitter bounds (OZ_IMG_PUSH_JITTER_MIN > MAX) must not
/// panic the daemon: random_range on an empty range panics, killing the
/// scheduler task silently. Bounds are clamped instead.
#[test]
fn rand_jitter_tolerates_inverted_bounds() {
    let d = rand_jitter(300, 60);
    assert!(d.as_secs() >= 60 && d.as_secs() <= 300);
    assert_eq!(rand_jitter(42, 42).as_secs(), 42);
}

/// Env knobs are bounded: a present-but-unusable value falls back to
/// the default instead of stalling or busy-looping the scheduler.
/// Batch 0 peeks LIMIT 0 (queue never drains, silently); jitter 0/0
/// is a busy loop; a millisecond typo sleeps for days; a batch past
/// i64 makes the peek itself refuse every cycle.
#[test]
fn bounded_knobs_reject_zero_and_unbounded_values() {
    // Batch knob: default 16, range 1..=1024.
    assert_eq!(parse_bounded_knob(Some("0"), 16, 1, 1024), 16);
    assert_eq!(parse_bounded_knob(Some("1025"), 16, 1, 1024), 16);
    assert_eq!(
        parse_bounded_knob(Some("18446744073709551615"), 16, 1, 1024),
        16
    );
    assert_eq!(parse_bounded_knob(Some("1"), 16, 1, 1024), 1);
    assert_eq!(parse_bounded_knob(Some("1024"), 16, 1, 1024), 1024);
    assert_eq!(parse_bounded_knob(Some(" 32 "), 16, 1, 1024), 32);
    // Jitter knobs: defaults 60/300, range 1..=3600.
    assert_eq!(parse_bounded_knob(Some("0"), 60, 1, 3600), 60);
    assert_eq!(parse_bounded_knob(Some("300000"), 300, 1, 3600), 300);
    assert_eq!(parse_bounded_knob(Some("3600"), 300, 1, 3600), 3600);
    // Absent / unparseable keep the long-standing default fallback.
    assert_eq!(parse_bounded_knob(None, 16, 1, 1024), 16);
    assert_eq!(parse_bounded_knob(Some(""), 16, 1, 1024), 16);
    assert_eq!(parse_bounded_knob(Some("-1"), 16, 1, 1024), 16);
    assert_eq!(parse_bounded_knob(Some("sixteen"), 16, 1, 1024), 16);
}

/// Success drain end-to-end: the missing-set nudge reorders the batch,
/// `stored`/`duplicate` outcomes remove their queue rows, and a
/// `rejected` outcome keeps its row with a bumped attempt counter.
/// Previously only the failure drain was driven through `drain_once`;
/// the success outcome application (phase 4) was unit-pinned only at
/// the parse helper.
#[tokio::test]
async fn drain_once_applies_stored_duplicate_and_rejected_outcomes() {
    use axum::{Json, Router, extract::State, routing::any};

    let captured: Arc<std::sync::Mutex<Vec<u8>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (hash_a, bytes_a) = valid_image(11);
    let (hash_b, bytes_b) = valid_image(12);
    let (hash_c, bytes_c) = valid_image(13);
    let (ha, hb, hc) = (hash_a.clone(), hash_b.clone(), hash_c.clone());
    async fn handle(
        State(captured): State<Arc<std::sync::Mutex<Vec<u8>>>>,
        req: axum::extract::Request,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        let path = req.uri().path().to_owned();
        if path.ends_with("images:missing") {
            return Json(serde_json::json!({ "missing_hashes": [valid_image(13).0] }))
                .into_response();
        }
        let body = axum::body::to_bytes(req.into_body(), usize::MAX)
            .await
            .unwrap();
        *captured.lock().unwrap() = body.to_vec();
        Json(serde_json::json!({
            "results": [
                { "hash": valid_image(11).0, "status": "stored" },
                { "hash": valid_image(12).0, "status": "duplicate" },
                { "hash": valid_image(13).0, "status": "rejected" },
            ]
        }))
        .into_response()
    }
    let app = Router::new()
        .fallback(any(handle))
        .with_state(Arc::clone(&captured));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    for (hash, bytes) in [
        (&ha, &bytes_a[..]),
        (&hb, &bytes_b[..]),
        (&hc, &bytes_c[..]),
    ] {
        std::fs::write(tmp.join("images").join(format!("{hash}.webp")), bytes).unwrap();
    }
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(
            &db,
            &format!("http://localhost:{port}"),
        )
        .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        for (hash, len) in [
            (&ha, bytes_a.len() as i64),
            (&hb, bytes_b.len() as i64),
            (&hc, bytes_c.len() as i64),
        ] {
            store.enqueue_image_push(hash, len).unwrap();
        }
    }

    sched.drain_once().await;

    // Missing-set reorder: c's frame leads the batch body.
    let body = captured.lock().unwrap().clone();
    let mut expected = (bytes_c.len() as u32).to_be_bytes().to_vec();
    expected.extend_from_slice(&bytes_c);
    assert_eq!(
        &body[..expected.len()],
        &expected[..],
        "missing hash must be pushed first"
    );
    let db = sched.db.lock().await;
    for hash in [&ha, &hb] {
        let rows: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM image_push_queue WHERE hash = ?1",
                rusqlite::params![hash],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "{hash} stored/duplicate must leave the queue");
    }
    let attempts: i32 = db
        .query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hc],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 1, "rejected hash stays queued with one attempt");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A batch response naming one hash twice with contradictory
/// verdicts is a garbled/drifted response, and the parse defaults
/// already fail closed for every other garble. Last-wins insertion
/// broke that: `rejected` then `stored` removed the queue row as a
/// success on a response that also said the opposite. Contradiction
/// must resolve to the retry branch in either order; a duplicate
/// that AGREES stays the success it claims.
#[test]
fn batch_outcome_contradictory_duplicates_fail_closed() {
    let json: serde_json::Value = serde_json::json!({
        "results": [
            {"hash": "h-rej-then-stored", "status": "rejected"},
            {"hash": "h-rej-then-stored", "status": "stored"},
            {"hash": "h-stored-then-rej", "status": "stored"},
            {"hash": "h-stored-then-rej", "status": "rejected"},
            {"hash": "h-agreeing", "status": "stored"},
            {"hash": "h-agreeing", "status": "stored"},
            {"hash": "h-success-spellings", "status": "stored"},
            {"hash": "h-success-spellings", "status": "duplicate"}
        ]
    });
    let outcomes = parse_batch_outcomes(&json);
    assert!(
        !outcome_is_success(&outcomes, "h-rej-then-stored"),
        "rejected+stored is a contradiction, not a success"
    );
    assert!(
        !outcome_is_success(&outcomes, "h-stored-then-rej"),
        "stored+rejected is a contradiction, not a success"
    );
    assert!(outcome_is_success(&outcomes, "h-agreeing"));
    assert!(
        outcome_is_success(&outcomes, "h-success-spellings"),
        "stored+duplicate agree that the server holds the image"
    );
}

/// A whitespace-only stored API key is no credential (the transport
/// refuses such a key at construction): the drain must skip the
/// cycle like the no-key case, NOT present a blank bearer, fail
/// against the server, and burn a queue attempt toward dead-letter
/// for a configuration problem.
#[tokio::test]
async fn drain_once_whitespace_api_key_burns_no_attempt() {
    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    let hash = "d".repeat(16);
    std::fs::write(
        tmp.join("images").join(format!("{hash}.webp")),
        b"fake-webp",
    )
    .unwrap();
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "   ").unwrap();
        store.enqueue_image_push(&hash, 9).unwrap();
    }

    sched.drain_once().await;

    let db = sched.db.lock().await;
    let attempts: i32 = db
        .query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hash],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        attempts, 0,
        "a blank credential is a config skip, not a failed push attempt"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A configured server URL with a trailing slash is the same server:
/// the missing-set fetch already trims it, but the batch POST did
/// not, producing `//api/v1/images:batch` — a path a strict router
/// 404s, marking every hash failed toward dead-letter while the
/// missing-set nudge against the same config worked.
#[tokio::test]
async fn drain_once_trailing_slash_server_url_posts_to_canonical_path() {
    use axum::{Json, Router, extract::State, routing::any};

    let paths: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (hash, image_bytes) = valid_image(21);
    let h = hash.clone();
    async fn handle(
        State(paths): State<Arc<std::sync::Mutex<Vec<String>>>>,
        req: axum::extract::Request,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        let path = req.uri().path().to_owned();
        paths.lock().unwrap().push(path.clone());
        if path.ends_with("images:missing") {
            return Json(serde_json::json!({ "missing_hashes": [] })).into_response();
        }
        Json(serde_json::json!({
            "results": [{ "hash": valid_image(21).0, "status": "stored" }]
        }))
        .into_response()
    }
    let app = Router::new()
        .fallback(any(handle))
        .with_state(Arc::clone(&paths));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    std::fs::write(tmp.join("images").join(format!("{h}.webp")), &image_bytes).unwrap();
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(
            &db,
            &format!("http://localhost:{port}/"),
        )
        .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        store.enqueue_image_push(&h, 5).unwrap();
    }

    sched.drain_once().await;

    let seen = paths.lock().unwrap().clone();
    assert!(
        seen.iter().any(|p| p == "/api/v1/images:batch"),
        "batch must post to the canonical path, saw: {seen:?}"
    );
    assert!(
        seen.iter().all(|p| !p.starts_with("//")),
        "no request may carry a double-slash path, saw: {seen:?}"
    );
    let db = sched.db.lock().await;
    let rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![h],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "stored outcome leaves the queue");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Drain failure matrix: every degraded server/file answer must
/// resolve to the retry branch (attempt recorded, row retained) —
/// never to a silent success that drops the queue row — except a
/// garbled missing-set nudge, which is advisory only and must fall
/// back to queue order and still push. One mock, four modes.
#[tokio::test]
async fn drain_once_failure_matrix_retries_except_advisory_missing_set() {
    use axum::{Router, extract::State, routing::any};

    // (mode, write_file, expect_row_retained_with_one_attempt)
    let cases: [(&str, bool, bool); 4] = [
        // Cache file vanished: no batch is posted at all.
        ("missing-file", false, true),
        // 200 with a non-JSON body: outcomes unknowable, retry.
        ("batch-garbled", true, true),
        // 500: server refused the batch, retry.
        ("batch-500", true, true),
        // Garbled advisory missing-set: fall back and push anyway.
        ("missing-garbled", true, false),
    ];

    for (mode, write_file, retained) in cases {
        let paths: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (hash, image_bytes) = valid_image(31);
        async fn handle(
            State((paths, mode)): State<(Arc<std::sync::Mutex<Vec<String>>>, &'static str)>,
            req: axum::extract::Request,
        ) -> axum::response::Response {
            use axum::response::IntoResponse;
            let path = req.uri().path().to_owned();
            paths.lock().unwrap().push(path.clone());
            if path.ends_with("images:missing") {
                if mode == "missing-garbled" {
                    return (axum::http::StatusCode::OK, "not json").into_response();
                }
                return axum::Json(serde_json::json!({ "missing_hashes": [] })).into_response();
            }
            match mode {
                "batch-garbled" => (axum::http::StatusCode::OK, "not json").into_response(),
                "batch-500" => {
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom").into_response()
                }
                _ => axum::Json(serde_json::json!({
                    "results": [{ "hash": valid_image(31).0, "status": "stored" }]
                }))
                .into_response(),
            }
        }
        let app = Router::new()
            .fallback(any(handle))
            .with_state((Arc::clone(&paths), mode));
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let tmp = crate::test_helpers::scratch_dir("oz-ip");
        std::fs::create_dir_all(tmp.join("images")).unwrap();
        let sched = test_scheduler(&tmp);
        if write_file {
            std::fs::write(
                tmp.join("images").join(format!("{hash}.webp")),
                &image_bytes,
            )
            .unwrap();
        }
        {
            let db = sched.db.lock().await;
            let store = Store::new(&db);
            kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
            kasirmu_core::settings::Settings::set_sync_server_url(
                &db,
                &format!("http://localhost:{port}"),
            )
            .unwrap();
            kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
            store.enqueue_image_push(&hash, 5).unwrap();
        }

        sched.drain_once().await;

        let seen = paths.lock().unwrap().clone();
        if mode == "missing-file" {
            assert!(
                seen.iter().all(|p| !p.ends_with("images:batch")),
                "no file, no batch POST, saw: {seen:?}"
            );
        } else {
            assert!(
                seen.iter().any(|p| p.ends_with("images:batch")),
                "{mode}: batch must be attempted, saw: {seen:?}"
            );
        }
        let row: Option<i32> = {
            use rusqlite::OptionalExtension;
            let db = sched.db.lock().await;
            db.query_row(
                "SELECT attempts FROM image_push_queue WHERE hash = ?1",
                rusqlite::params![hash],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
        };
        if retained {
            assert_eq!(
                row,
                Some(1),
                "{mode}: row retained with exactly one failed attempt"
            );
        } else {
            assert_eq!(row, None, "{mode}: stored outcome leaves the queue");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

/// A configured server URL that is not an absolute http(s) base URL
/// is a configuration problem, not a failed push: the transport
/// refuses such a URL at construction (`validated_base_url`), but
/// the image drain used the stored string verbatim, so garbage /
/// whitespace / credential-bearing values failed every POST and
/// burned a queue attempt toward dead-letter each cycle — the same
/// shape as the blank-API-key burn. The drain must skip the cycle
/// with no attempt recorded. A whitespace-padded but otherwise
/// valid URL is the same server and must drain normally.
#[tokio::test]
async fn drain_once_invalid_server_url_burns_no_attempt_and_padded_url_drains() {
    for url in [
        "   ",
        "garbage",
        "ftp://127.0.0.1:1",
        "http://user:pass@127.0.0.1:1",
        "http://127.0.0.1:1?x=1",
    ] {
        let tmp = crate::test_helpers::scratch_dir("oz-ip");
        std::fs::create_dir_all(tmp.join("images")).unwrap();
        let sched = test_scheduler(&tmp);
        let hash = "9".repeat(16);
        std::fs::write(tmp.join("images").join(format!("{hash}.webp")), b"99999").unwrap();
        {
            let db = sched.db.lock().await;
            let store = Store::new(&db);
            kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
            kasirmu_core::settings::Settings::set_sync_server_url(&db, url).unwrap();
            kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
            store.enqueue_image_push(&hash, 5).unwrap();
        }

        sched.drain_once().await;

        let attempts: i32 = {
            let db = sched.db.lock().await;
            db.query_row(
                "SELECT attempts FROM image_push_queue WHERE hash = ?1",
                rusqlite::params![hash],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            attempts, 0,
            "server_url {url:?} is a config skip, not a failed push attempt"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // Positive guard: padding around a real base URL still drains.
    use axum::{Json, Router, routing::any};
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async fn handle(req: axum::extract::Request) -> axum::response::Response {
        use axum::response::IntoResponse;
        if req.uri().path().ends_with("images:missing") {
            return Json(serde_json::json!({ "missing_hashes": [] })).into_response();
        }
        Json(serde_json::json!({
            "results": [{ "hash": valid_image(41).0, "status": "stored" }]
        }))
        .into_response()
    }
    let app = Router::new().fallback(any(handle));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    let (hash, image_bytes) = valid_image(41);
    std::fs::write(
        tmp.join("images").join(format!("{hash}.webp")),
        &image_bytes,
    )
    .unwrap();
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(
            &db,
            &format!("  http://localhost:{port}/  "),
        )
        .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        store.enqueue_image_push(&hash, 5).unwrap();
    }

    sched.drain_once().await;

    let db = sched.db.lock().await;
    let rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hash],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "padded valid URL drains and stored leaves queue");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// An image-batch verdict past the small-response cap (1 MiB for at
/// most 1024 per-hash outcomes) must resolve to the retry branch —
/// never be buffered whole and trusted as `stored`, which would drop
/// the queue row on a hostile/compromised server's say-so.
#[tokio::test]
async fn drain_once_oversized_batch_verdict_retries_not_stored() {
    use axum::{Router, routing::any};
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async fn handle(req: axum::extract::Request) -> axum::response::Response {
        use axum::response::IntoResponse;
        if req.uri().path().ends_with("images:missing") {
            return axum::Json(serde_json::json!({ "missing_hashes": [] })).into_response();
        }
        let padding = "x".repeat(1024 * 1024 + 100);
        format!(
            r#"{{"results":[{{"hash":"{}","status":"stored"}}],"padding":"{padding}"}}"#,
            valid_image(51).0
        )
        .into_response()
    }
    let app = Router::new().fallback(any(handle));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let tmp = crate::test_helpers::scratch_dir("oz-ip");
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let sched = test_scheduler(&tmp);
    let (hash, image_bytes) = valid_image(51);
    std::fs::write(
        tmp.join("images").join(format!("{hash}.webp")),
        &image_bytes,
    )
    .unwrap();
    {
        let db = sched.db.lock().await;
        let store = Store::new(&db);
        kasirmu_core::settings::Settings::set_sync_enabled(&db, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(
            &db,
            &format!("http://localhost:{port}"),
        )
        .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&db, "sk-test").unwrap();
        store.enqueue_image_push(&hash, 5).unwrap();
    }
    sched.drain_once().await;
    let db = sched.db.lock().await;
    let attempts: i32 = db
        .query_row(
            "SELECT attempts FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hash],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 1, "oversized verdict retries; row retained");
    drop(db);
    let _ = std::fs::remove_dir_all(&tmp);
}

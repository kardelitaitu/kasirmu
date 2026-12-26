//! Tests for `outbox.rs` — enqueue, drain with retry/backoff/dead-letter,
//! and the delivery-dispatch contract.

use super::*;

use std::sync::Arc;
use tokio::sync::Mutex;

/// Build an in-memory DB with migrations applied.
fn fresh_db() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

fn shared_conn() -> Arc<Mutex<rusqlite::Connection>> {
    Arc::new(Mutex::new(fresh_db()))
}

/// Fetch the full state of a single outbox entry by id.
fn get_entry(conn: &rusqlite::Connection, id: &str) -> OutboxEntry {
    conn.query_row(
        "SELECT id, topic, payload, status, max_attempts, attempts, \
         next_attempt_at, created_at, last_error FROM outbox WHERE id = ?1",
        params![id],
        |row| {
            Ok(OutboxEntry {
                id: row.get(0)?,
                topic: row.get(1)?,
                payload: row.get(2)?,
                status: row.get(3)?,
                max_attempts: row.get(4)?,
                attempts: row.get(5)?,
                next_attempt_at: row.get(6)?,
                created_at: row.get(7)?,
                last_error: row.get(8)?,
            })
        },
    )
    .expect("entry must exist")
}

// ── Enqueue ─────────────────────────────────────────────────────────

#[test]
fn enqueue_inserts_pending_entry() {
    let db = fresh_db();
    let id = enqueue_sqlite(&db, "email_report", r#"{"to":"a@b.c"}"#, 5, 0).unwrap();
    let entry = get_entry(&db, &id);
    assert_eq!(entry.topic, "email_report");
    assert_eq!(entry.status, "pending");
    assert_eq!(entry.attempts, 0);
    assert_eq!(entry.max_attempts, 5);
    assert!(entry.last_error.is_none());
    assert!(!entry.next_attempt_at.is_empty());
}

#[test]
fn enqueue_generates_distinct_ids() {
    let db = fresh_db();
    let a = enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
    let b = enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
    assert_ne!(a, b);
}

// ── Drain: success ──────────────────────────────────────────────────

#[tokio::test]
async fn drain_marks_successful_delivery() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "email_report", r#"{"ok":true}"#, 5, 0).unwrap()
    };

    let deliver = |_conn: SharedSqliteConn, topic: &str, _payload: &str| -> DeliverFuture {
        let topic = topic.to_string();
        Box::pin(async move {
            assert_eq!(topic, "email_report");
            Ok(())
        })
    };
    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(processed, 1);

    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "delivered");
    assert_eq!(entry.attempts, 1);
    assert!(entry.last_error.is_none());
}

#[tokio::test]
async fn drain_skips_non_due_entries() {
    let conn = shared_conn();
    // Manually insert an entry with a future next_attempt_at.
    let id = {
        let db = conn.lock().await;
        let future = chrono::Utc::now()
            .checked_add_signed(chrono::Duration::hours(1))
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let id = uuid::Uuid::now_v7().to_string();
        db.execute(
            "INSERT INTO outbox (id, topic, payload, status, priority, max_attempts, attempts, \
             next_attempt_at, created_at) VALUES (?1, 't', '{}', 'pending', 0, 5, 0, ?2, ?2)",
            params![id, future],
        )
        .unwrap();
        id
    };
    // The query picks due entries only; a future deadline must not match.
    let processed = {
        let deliver = |_conn: SharedSqliteConn, _topic: &str, _payload: &str| -> DeliverFuture {
            Box::pin(async { Ok(()) })
        };
        drain_sqlite(&conn, &deliver).await.unwrap()
    };
    assert_eq!(processed, 0);
    let db = conn.lock().await;
    assert_eq!(get_entry(&db, &id).status, "pending");
}

// ── Drain: retry + backoff ──────────────────────────────────────────

#[tokio::test]
async fn drain_failure_schedules_retry_with_backoff() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "email_report", "{}", 5, 0).unwrap()
    };

    let deliver = |_conn: SharedSqliteConn, _topic: &str, _payload: &str| -> DeliverFuture {
        Box::pin(async { Err("smtp down".into()) })
    };
    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(processed, 1);

    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "pending", "must stay pending for retry");
    assert_eq!(entry.attempts, 1);
    let err = entry.last_error.as_deref().unwrap_or_default();
    assert!(
        err.contains("smtp down"),
        "last_error must record the failure: {err}"
    );
}

#[tokio::test]
async fn drain_dead_letters_after_max_attempts() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", "{}", 2, 0).unwrap()
    };

    let deliver = |_conn: SharedSqliteConn, _topic: &str, _payload: &str| -> DeliverFuture {
        Box::pin(async { Err("boom".into()) })
    };
    // First failure: attempts 0→1, retry.
    drain_sqlite(&conn, &deliver).await.unwrap();
    {
        let db = conn.lock().await;
        assert_eq!(get_entry(&db, &id).status, "pending");
        assert_eq!(get_entry(&db, &id).attempts, 1);
    }
    // Force the entry to be due again (bypass the backoff deadline) so the
    // second drain claims it.
    {
        let db = conn.lock().await;
        db.execute(
            "UPDATE outbox SET next_attempt_at = ?1 WHERE id = ?2",
            params![now_rfc3339(), id],
        )
        .unwrap();
    }
    // Second failure: attempts 1→2 = max_attempts → dead_letter.
    drain_sqlite(&conn, &deliver).await.unwrap();
    {
        let db = conn.lock().await;
        let entry = get_entry(&db, &id);
        assert_eq!(entry.status, "dead_letter");
        assert_eq!(entry.attempts, 2);
    }
}

#[tokio::test]
async fn drain_retry_waits_for_backoff_deadline() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", "{}", 3, 0).unwrap()
    };

    let deliver = |_conn: SharedSqliteConn, _topic: &str, _payload: &str| -> DeliverFuture {
        Box::pin(async { Err("still down".into()) })
    };
    drain_sqlite(&conn, &deliver).await.unwrap(); // attempt 1, backoff deadline set

    {
        let db = conn.lock().await;
        let entry = get_entry(&db, &id);
        assert_eq!(entry.attempts, 1);
        // The next_attempt_at must be in the future (backoff ≈ 2 min).
        let next = chrono::DateTime::parse_from_rfc3339(&entry.next_attempt_at).unwrap();
        let now = chrono::Utc::now();
        assert!(
            next > now,
            "backoff deadline must be in the future, got {next}"
        );
    }

    // A second drain immediately (still before the deadline) must NOT pick
    // it up again — the entry is pending but not due yet.
    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(processed, 0, "non-due retry entry must not be claimed");
}

// ── Dispatch contract ───────────────────────────────────────────────

#[tokio::test]
async fn drain_receives_topic_and_payload() {
    let conn = shared_conn();
    {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "email_report", r#"{"x":1}"#, 5, 0).unwrap();
        enqueue_sqlite(&db, "webhook", r#"{"url":"u"}"#, 5, 0).unwrap();
    }

    // drain takes a Fn (immutable) — capture via a shared Vec.
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let cap = captured.clone();
    let deliver = move |_conn: SharedSqliteConn, topic: &str, payload: &str| -> DeliverFuture {
        let (topic, payload) = (topic.to_string(), payload.to_string());
        let cap = cap.clone();
        Box::pin(async move {
            cap.lock().unwrap().push((topic, payload));
            Ok(())
        })
    };
    drain_sqlite(&conn, &deliver).await.unwrap();

    let delivered = captured.lock().unwrap();
    assert_eq!(delivered.len(), 2);
    assert!(delivered.iter().any(|(t, _)| t == "email_report"));
    assert!(delivered.iter().any(|(t, _)| t == "webhook"));
    assert!(delivered.iter().any(|(_, p)| p.contains("x")));
    assert!(delivered.iter().any(|(_, p)| p.contains("url")));
}

// ── Backoff deadline helper ─────────────────────────────────────────

/// The pre-epoch branch and the arithmetic it depends on.
///
/// `backoff_deadline` used `.unwrap_or_default()` on the clock read, so a
/// pre-epoch clock produced `now = Duration::ZERO` and a deadline of
/// 1970 + backoff -- a time long past. The drain selects on
/// `next_attempt_at <= now`, so the entry was immediately eligible again and the
/// outbox re-delivered in a tight loop until `max_attempts` was spent: seconds
/// instead of backoff. Fail-OPEN on the one path backoff exists to slow down.
///
/// The clock branch itself cannot be reached from a test without injecting a
/// pre-epoch `SystemTime`, so this pins the ARITHMETIC it delegates to, which is
/// where the defect lived: `format_deadline` must derive the result from the
/// `now` it is handed. With `Duration::ZERO` -- exactly what the pre-epoch branch
/// passes now -- the deadline must still be in the FUTURE by the full amount,
/// never at the epoch.
#[test]
fn a_zero_clock_origin_still_yields_a_future_backoff_deadline() {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();

    let epoch = chrono::DateTime::parse_from_rfc3339("1970-01-01T00:00:00Z").unwrap();

    // THE DISCRIMINATOR. The pre-epoch branch must use the CAP, not the
    // attempt's own backoff: the old `.unwrap_or_default()` produced an
    // already-elapsed deadline, which the drain's `next_attempt_at <= now`
    // accepted immediately, so the outbox retried in a loop. An earlier version
    // of this test asserted only `format_deadline`'s arithmetic and PASSED with
    // the branch reverted to the per-attempt delay -- it could not see the
    // choice, which is the entire fix. Verified RED by making this function
    // return the per-attempt delay: left 240, right 3600.
    let delay = pre_epoch_backoff_secs();
    assert_eq!(
        delay, BACKOFF_CAP_SECS,
        "a broken clock must delay by the CAP, not by the attempt's own backoff"
    );
    assert!(
        delay > (BACKOFF_BASE_SECS * 2u64.pow(1)).min(BACKOFF_CAP_SECS),
        "the pre-epoch delay must exceed a first retry's backoff, or it barely differs from retrying now"
    );

    // And the arithmetic it feeds places that delay after the epoch, not at it.
    let at_zero = parse(&format_deadline(Duration::ZERO, delay));
    assert_eq!(
        at_zero - epoch,
        chrono::Duration::seconds(delay as i64),
        "the deadline must be `delay` after the epoch, never ON it"
    );

    // Monotonic in the delay, which is the property the tight-retry loop violated.
    let short = parse(&format_deadline(Duration::ZERO, 60));
    let long = parse(&format_deadline(Duration::ZERO, 600));
    assert!(short < long, "a larger delay must produce a later deadline");
    assert!(
        short > epoch,
        "a non-zero delay must never land ON the epoch"
    );
}

#[test]
fn backoff_deadline_grows_and_caps() {
    // attempt 1 → 2 min, attempt 2 → 4 min, ... capped at 1 hour.
    let a1 = backoff_deadline(1);
    let a2 = backoff_deadline(2);
    let a3 = backoff_deadline(3);
    let a10 = backoff_deadline(10);
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
    assert!(parse(&a1) < parse(&a2), "backoff must grow");
    assert!(parse(&a2) < parse(&a3), "backoff must grow");
    // 2^10 min = 17h ≫ cap → capped at 1h; a10 must be ≤ 1h from now.
    let now = chrono::Utc::now();
    assert!(parse(&a10) <= now + chrono::Duration::hours(1));
    assert!(parse(&a10) >= now + chrono::Duration::minutes(59));
}

// ── C19: the claim is exclusive and uses the `delivering` state ─────

/// A claimed row is marked `delivering` for the whole delivery, which is the
/// state the module doc has always promised (`pending -> delivering ->
/// delivered`) and which the CHECK constraint already allowed. Before C19 the
/// SQLite drainer left the row `pending` across `deliver_fn`, so a second
/// drainer overlapping that window selected and delivered the SAME row.
///
/// This asserts the observable half of that: while a delivery is in flight the
/// row is NOT `pending`, so a concurrent drainer's `WHERE status = 'pending'`
/// cannot see it.
#[tokio::test]
async fn a_row_is_delivering_while_its_delivery_is_in_flight() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "email_report", r#"{"to":"a@b.c"}"#, 5, 0).unwrap()
    };

    // A deliver_fn that blocks until released, so the drain is still in
    // flight when we inspect the row.
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let rx = std::sync::Arc::new(tokio::sync::Mutex::new(Some(rx)));
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let entered_tx = std::sync::Arc::new(tokio::sync::Mutex::new(Some(entered_tx)));

    let deliver = {
        let rx = rx.clone();
        let entered_tx = entered_tx.clone();
        move |_c: SharedSqliteConn, _t: &str, _p: &str| {
            let rx = rx.clone();
            let entered_tx = entered_tx.clone();
            Box::pin(async move {
                if let Some(tx) = entered_tx.lock().await.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = rx.lock().await.take() {
                    let _ = rx.await;
                }
                Ok(())
            }) as DeliverFuture
        }
    };

    let conn_for_drain = conn.clone();
    let drain = tokio::spawn(async move { drain_sqlite(&conn_for_drain, &deliver).await });

    // Wait until the handler is running, i.e. the row has been claimed.
    let _ = entered_rx.await;
    {
        let db = conn.lock().await;
        assert_eq!(
            get_entry(&db, &id).status,
            "delivering",
            "a claimed row must not still read as pending while its delivery runs"
        );
    }

    // Release and let it settle.
    let _ = tx.send(());
    let processed = drain.await.expect("drain task").expect("drain ok");
    assert_eq!(processed, 1);
    {
        let db = conn.lock().await;
        assert_eq!(get_entry(&db, &id).status, "delivered");
    }
}

// ── OUTBOX-01: a claim outlives its process only until the lease ─────

/// Park a row in the exact state a killed process leaves behind: claimed as
/// `delivering`, lease stamped, no outcome recorded.
fn strand_claim(
    db: &rusqlite::Connection,
    id: &str,
    attempts: i64,
    max_attempts: i64,
    lease_offset_secs: i64,
) {
    let lease = (chrono::Utc::now() + chrono::Duration::seconds(lease_offset_secs))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let changed = db
        .execute(
            "UPDATE outbox SET status = 'delivering', attempts = ?1, max_attempts = ?2, \
             next_attempt_at = ?3, last_error = NULL WHERE id = ?4",
            params![attempts, max_attempts, lease, id],
        )
        .unwrap();
    assert_eq!(changed, 1, "the stranded row must exist");
}

/// OUTBOX-01. A row claimed as `delivering` whose process died has no writer
/// left: the claim predicate selects `pending` only, so before the lease the
/// entry was never retried and never dead-lettered. Every redeploy that lands
/// mid-delivery strands one this way.
#[tokio::test]
async fn an_expired_delivery_lease_is_retried_by_the_next_cycle() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", r#"{"k":1}"#, 5, 0).unwrap()
    };
    {
        let db = conn.lock().await;
        strand_claim(&db, &id, 0, 5, -60);
    }

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let deliver = move |_c: SharedSqliteConn, _t: &str, _p: &str| {
        let seen = seen.clone();
        Box::pin(async move {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }) as DeliverFuture
    };

    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(
        processed, 1,
        "the reclaimed row must be delivered in the same cycle"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "delivered");
    assert_eq!(
        entry.attempts, 2,
        "the interrupted attempt is counted, and so is the retry"
    );
}

/// OUTBOX-01. Reclaiming must not turn a handler that kills its process into
/// an infinite retry loop: the interrupted attempt counts, so the row
/// dead-letters once the attempts are spent.
#[tokio::test]
async fn an_expired_lease_with_the_last_attempt_spent_dead_letters() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", r#"{"k":1}"#, 5, 0).unwrap()
    };
    {
        let db = conn.lock().await;
        strand_claim(&db, &id, 4, 5, -60);
    }

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let deliver = move |_c: SharedSqliteConn, _t: &str, _p: &str| {
        let seen = seen.clone();
        Box::pin(async move {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }) as DeliverFuture
    };

    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(processed, 0, "a spent entry must not be delivered again");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);

    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "dead_letter");
    assert_eq!(entry.attempts, 5);
    assert!(
        entry
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("lease expired")),
        "the dead-letter must say why: {:?}",
        entry.last_error
    );
}

/// OUTBOX-01. A lease that has NOT expired is a delivery still in flight:
/// reclaiming it would deliver the same row twice, which is the exact
/// duplicate the `delivering` state exists to prevent.
#[tokio::test]
async fn a_live_delivery_lease_is_left_alone() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", r#"{"k":1}"#, 5, 0).unwrap()
    };
    {
        let db = conn.lock().await;
        strand_claim(&db, &id, 0, 5, 300);
    }

    let deliver =
        |_c: SharedSqliteConn, _t: &str, _p: &str| Box::pin(async move { Ok(()) }) as DeliverFuture;

    let processed = drain_sqlite(&conn, &deliver).await.unwrap();
    assert_eq!(processed, 0, "an in-flight claim is not due");

    let db = conn.lock().await;
    assert_eq!(get_entry(&db, &id).status, "delivering");
}

/// A dead letter is a delivery that will NEVER happen, and no admin route
/// lists outbox rows. The transition must therefore be visible: one counter
/// increment per death (by topic) and a standing-backlog gauge refreshed by
/// the cycle that produced it.
#[tokio::test]
async fn a_dead_letter_is_observable_in_logs_and_metrics() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "webhook", "{}", 1, 0).unwrap()
    };
    let before = crate::metrics::OUTBOX_DEAD_LETTERED_TOTAL
        .with_label_values(&["webhook"])
        .get();
    // Other tests in this process also drain; zero the standing gauge so only
    // THIS cycle's refresh can satisfy the assertion below.
    crate::metrics::OUTBOX_DEAD_LETTER_ROWS.set(0);

    let deliver = |_conn: SharedSqliteConn, _topic: &str, _payload: &str| -> DeliverFuture {
        Box::pin(async { Err("receiver refused".into()) })
    };
    drain_sqlite(&conn, &deliver).await.unwrap();

    {
        let db = conn.lock().await;
        let entry = get_entry(&db, &id);
        assert_eq!(entry.status, "dead_letter");
        assert_eq!(entry.attempts, 1);
        assert!(
            entry
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("receiver refused"),
            "the operator needs the reason: {:?}",
            entry.last_error
        );
    }
    let after = crate::metrics::OUTBOX_DEAD_LETTERED_TOTAL
        .with_label_values(&["webhook"])
        .get();
    assert!(
        after > before,
        "the dead-letter counter must move: {before} -> {after}"
    );
    assert!(
        crate::metrics::OUTBOX_DEAD_LETTER_ROWS.get() >= 1,
        "the standing backlog gauge must report the dead letter"
    );
}

// ── State-machine pins: ordering, batch, terminal rows, errors ─────

/// Higher priority drains first; equal priority is FIFO by due time.
/// Ordering is the only fairness guarantee a shared outbox has: a
/// priority inversion would let bulk mail starve payment webhooks.
#[tokio::test]
async fn drain_orders_by_priority_then_due_time() {
    let conn = shared_conn();
    {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "low", "{}", 5, 0).unwrap();
        enqueue_sqlite(&db, "high", "{}", 5, 10).unwrap();
        enqueue_sqlite(&db, "mid", "{}", 5, 5).unwrap();
    }
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let cap = seen.clone();
    let deliver = move |_c: SharedSqliteConn, topic: &str, _p: &str| {
        let topic = topic.to_string();
        let cap = cap.clone();
        Box::pin(async move {
            cap.lock().unwrap().push(topic);
            Ok(())
        }) as DeliverFuture
    };
    assert_eq!(drain_sqlite(&conn, &deliver).await.unwrap(), 3);
    assert_eq!(*seen.lock().unwrap(), vec!["high", "mid", "low"]);
}

/// One cycle claims at most DRAIN_BATCH_SIZE rows; the rest stay
/// pending for the next cycle instead of being claimed-and-held.
#[tokio::test]
async fn drain_claims_at_most_one_batch() {
    let conn = shared_conn();
    {
        let db = conn.lock().await;
        for _ in 0..(DRAIN_BATCH_SIZE + 3) {
            enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
        }
    }
    let deliver =
        |_c: SharedSqliteConn, _t: &str, _p: &str| Box::pin(async move { Ok(()) }) as DeliverFuture;
    assert_eq!(
        drain_sqlite(&conn, &deliver).await.unwrap(),
        DRAIN_BATCH_SIZE as usize
    );
    let db = conn.lock().await;
    let pending: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE status = 'pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pending, 3, "overflow rows must remain pending, unclaimed");
}

/// Terminal rows are never re-delivered: a delivered row and a
/// dead-letter row are both invisible to later cycles even when due.
#[tokio::test]
async fn terminal_rows_are_never_redelivered() {
    let conn = shared_conn();
    let (done, dead) = {
        let db = conn.lock().await;
        let done = enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
        let dead = enqueue_sqlite(&db, "t", "{}", 1, 0).unwrap();
        db.execute(
            "UPDATE outbox SET status = 'delivered', attempts = 1 WHERE id = ?1",
            params![done],
        )
        .unwrap();
        db.execute(
            "UPDATE outbox SET status = 'dead_letter', attempts = 1 WHERE id = ?1",
            params![dead],
        )
        .unwrap();
        (done, dead)
    };
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let deliver = move |_c: SharedSqliteConn, _t: &str, _p: &str| {
        let seen = seen.clone();
        Box::pin(async move {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }) as DeliverFuture
    };
    assert_eq!(drain_sqlite(&conn, &deliver).await.unwrap(), 0);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    let db = conn.lock().await;
    assert_eq!(get_entry(&db, &done).status, "delivered");
    assert_eq!(get_entry(&db, &dead).status, "dead_letter");
}

/// A success after earlier failures clears last_error and counts the
/// successful attempt; a stale error on a delivered row would read
/// as a live problem to anyone inspecting the table.
#[tokio::test]
async fn success_after_failure_clears_last_error() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        let id = enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
        db.execute(
            "UPDATE outbox SET attempts = 2, last_error = 'smtp down' WHERE id = ?1",
            params![id],
        )
        .unwrap();
        id
    };
    let deliver =
        |_c: SharedSqliteConn, _t: &str, _p: &str| Box::pin(async move { Ok(()) }) as DeliverFuture;
    assert_eq!(drain_sqlite(&conn, &deliver).await.unwrap(), 1);
    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "delivered");
    assert_eq!(entry.attempts, 3);
    assert!(entry.last_error.is_none(), "stale error must be cleared");
}

/// max_attempts already spent (attempts >= max before the cycle):
/// one more failure dead-letters immediately rather than scheduling
/// a retry the budget does not allow.
#[tokio::test]
async fn failure_with_budget_already_spent_dead_letters() {
    let conn = shared_conn();
    let id = {
        let db = conn.lock().await;
        let id = enqueue_sqlite(&db, "t", "{}", 2, 0).unwrap();
        db.execute("UPDATE outbox SET attempts = 7 WHERE id = ?1", params![id])
            .unwrap();
        id
    };
    let deliver = |_c: SharedSqliteConn, _t: &str, _p: &str| {
        Box::pin(async move { Err("boom".into()) }) as DeliverFuture
    };
    assert_eq!(drain_sqlite(&conn, &deliver).await.unwrap(), 1);
    let db = conn.lock().await;
    let entry = get_entry(&db, &id);
    assert_eq!(entry.status, "dead_letter");
    assert_eq!(entry.attempts, 8);
}

/// Enqueue against a broken schema is an attributed error, never a
/// silent Ok: the caller writes in the source transaction and must
/// learn the delivery task was not recorded.
#[test]
fn enqueue_on_broken_schema_errors() {
    let db = fresh_db();
    db.execute("DROP TABLE outbox", []).unwrap();
    let err = enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap_err();
    assert!(
        err.starts_with("outbox enqueue failed:"),
        "error must be attributed: {err}"
    );
}

/// Drain against a broken schema errors instead of reporting an
/// empty, healthy cycle.
#[tokio::test]
async fn drain_on_broken_schema_errors() {
    let conn = shared_conn();
    {
        let db = conn.lock().await;
        db.execute("DROP TABLE outbox", []).unwrap();
    }
    let deliver =
        |_c: SharedSqliteConn, _t: &str, _p: &str| Box::pin(async move { Ok(()) }) as DeliverFuture;
    let err = drain_sqlite(&conn, &deliver).await.unwrap_err();
    assert!(
        err.starts_with("outbox drain"),
        "error must be attributed to the drain: {err}"
    );
}

/// Two drains racing the same due row deliver it exactly once: the
/// claim is a compare-and-set, so the loser sees no pending row.
#[tokio::test]
async fn concurrent_drains_deliver_a_row_once() {
    let conn = shared_conn();
    {
        let db = conn.lock().await;
        enqueue_sqlite(&db, "t", "{}", 5, 0).unwrap();
    }
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mk = |calls: std::sync::Arc<std::sync::atomic::AtomicUsize>| {
        move |_c: SharedSqliteConn, _t: &str, _p: &str| {
            let calls = calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(())
            }) as DeliverFuture
        }
    };
    let d1 = mk(calls.clone());
    let d2 = mk(calls.clone());
    let (r1, r2) = tokio::join!(drain_sqlite(&conn, &d1), drain_sqlite(&conn, &d2));
    assert_eq!(r1.unwrap() + r2.unwrap(), 1, "exactly one drain claims it");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// A corrupt/huge attempt count must saturate at the backoff cap,
/// not overflow-panic the drainer. attempts is a plain INTEGER a
/// bad writer (or a future migration) can inflate; the deadline
/// arithmetic must be total over its input domain.
#[test]
fn backoff_deadline_saturates_for_huge_attempts() {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
    let now = chrono::Utc::now();
    for attempt in [31u64, 63, 64, 100, u64::MAX] {
        let deadline = parse(&backoff_deadline(attempt));
        assert!(
            deadline <= now + chrono::Duration::hours(1),
            "attempt {attempt} must cap at 1h, got {deadline}"
        );
        assert!(
            deadline >= now + chrono::Duration::minutes(59),
            "attempt {attempt} must still delay, got {deadline}"
        );
    }
}

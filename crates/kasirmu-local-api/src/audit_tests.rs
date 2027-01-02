//! Pins for the audit sink's per-sink parked-event queue ([`ParkedAudit`]).
//!
//! The module doc names the hazard and the remedy in one breath: "a poisoned
//! lock must never permanently stall the trail (`unpoisoned_lock`)". Three
//! sites reached that queue on the SWALLOWING path instead, and the one that
//! mattered silently discarded every parked event.
//!
//! These tests poison the shared queue on purpose and then assert the
//! documented outcome is still delivered. After the fix that is a non-event,
//! so the permanent poison they leave behind cannot disturb a concurrent
//! test; before it, the same poison made a whole class of audit writes vanish
//! with no counter and no log line.

use super::*;
use kasirmu_api::api_audit::AuditSink;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;

/// One parked event, identified by its `target_id` so a test can assert on it
/// after other tests' markers may have been interleaved into the same queue.
fn entry_tagged(id: &'static str) -> kasirmu_core::AuditEntry {
    kasirmu_core::AuditEntry {
        id: kasirmu_core::new_id(),
        user_id: "audit-queue-pin".to_string(),
        action: format!("api.write.{id}"),
        target_type: Some("products".to_string()),
        target_id: Some(id.to_string()),
        details: "{}".to_string(),
        outcome: "success".to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn tag_of(msg: &AuditMsg) -> Option<&str> {
    match msg {
        AuditMsg::Row(AuditRow(e)) => e.target_id.as_deref(),
        AuditMsg::Flush(_) => None,
    }
}

/// Poison a sink's parked queue while a guard is held, exactly the shape
/// of the panic that turns one earlier panic into a permanent outage.
fn poison_parked_queue(queue: &ParkedAudit) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // `unpoisoned_lock`, not `.lock()`: this must work whether or not a
        // concurrent pin has already poisoned the queue.
        let _held = unpoisoned_lock(queue);
        panic!("poison the parked-queue mutex for this test");
    }));
    std::panic::set_hook(prev);
}

/// One audit event sitting in the queue before the poison, so the assertion
/// that follows is about events already promised a place, not about events a
/// test could simply push back in afterwards.
fn park_one(sink: &StoreAuditSink, id: &'static str) {
    unpoisoned_lock(&sink.pending).push_back(AuditMsg::Row(AuditRow(entry_tagged(id))));
}

/// A sink with no writer task behind it: the method under test is reached
/// directly, so nothing else drains the queue mid-assertion.
fn sink_with_held_receiver(tag: &str) -> (StoreAuditSink, mpsc::Receiver<AuditMsg>) {
    let (tx, rx) = mpsc::channel::<AuditMsg>(8);
    let sink = StoreAuditSink {
        tx,
        store_id: tag.to_string(),
        failures: Arc::new(AtomicU64::new(0)),
        reports: Arc::new(AtomicU64::new(0)),
        writers_spawned: Arc::new(AtomicU64::new(0)),
        pending: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
        shutdown: None,
    };
    (sink, rx)
}

/// THE PIN: an event a runtime-less caller parked while the writer was busy
/// must still reach the writer after the queue's mutex has been poisoned.
///
/// The defect reached the queue with `.lock().map(..).unwrap_or_default()`, so
/// a poisoned lock silently became an empty queue: the parked event was
/// dropped, `record`'s "block, never drop" contract at `audit.rs:491-495` was
/// broken, and — unlike every sibling loss path in the file — no
/// `count_audit_failure` ran, so neither the counter nor the log said a word.
#[tokio::test]
async fn a_poisoned_parked_queue_still_delivers_its_events() {
    let (sink, mut rx) = sink_with_held_receiver("poisoned-drain");
    park_one(&sink, "PARKED-DRAIN");
    poison_parked_queue(&sink.pending);
    let failures = Arc::clone(&sink.failures);

    StoreAuditSink::drain_parked_then_send(
        sink.tx.clone(),
        Arc::clone(&sink.pending),
        Arc::new(AtomicU64::new(0)),
        Arc::new(AtomicU64::new(0)),
        AuditMsg::Row(AuditRow(entry_tagged("LIVE-DRAIN"))),
    )
    .await;

    let mut delivered = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        delivered.push(tag_of(&msg).unwrap_or_default().to_string());
    }

    assert!(
        delivered.iter().any(|t| t == "PARKED-DRAIN"),
        "the event parked before the poison must still reach the writer; delivered: {delivered:?}"
    );
    assert!(
        delivered.iter().any(|t| t == "LIVE-DRAIN"),
        "the event handed to the drain task must still reach the writer; delivered: {delivered:?}"
    );
    assert_eq!(
        failures.load(Ordering::Relaxed),
        0,
        "recovering the lock is the remedy the module doc names, so a recovered queue is not a failure"
    );
}

/// THE PIN: an event that arrives to be parked while the queue is poisoned
/// must be parked, not dropped.
///
/// The defect reached the queue with `.lock().is_ok_and(..)`, so a poisoned
/// lock answered "not overflowed" and the event fell into the gap between the
/// two branches: never pushed, never counted.
///
/// Deliberately NOT a `#[tokio::test]`: `await_room` parks only when there is
/// no runtime on the calling thread, which is the sync-caller shape the park
/// path exists for.
#[test]
fn a_poisoned_parked_queue_still_parks_what_arrives() {
    let (sink, _rx_held) = sink_with_held_receiver("poisoned-park");
    poison_parked_queue(&sink.pending);
    sink.await_room(AuditMsg::Row(AuditRow(entry_tagged("PARKED-PARK"))));

    let parked = unpoisoned_lock(&sink.pending);
    assert!(
        parked.iter().any(|m| tag_of(m) == Some("PARKED-PARK")),
        "an event that arrives for parking must be parked; a poisoned lock must not answer \"not overflowed\" and drop it"
    );
    assert_eq!(
        sink.failure_count(),
        0,
        "recovering the lock is the remedy the module doc names"
    );
}

/// AUDIT-CREATED-TARGET-01: `POST /api/v1/sales` has no id in its path, so the
/// sink recorded `target_id: None` and a fabricated sale could not be traced to
/// the sale it created. The id the middleware recovers from the response body is
/// now the target.
#[test]
fn a_creation_audits_the_row_it_created() {
    let (sink, mut rx) = sink_with_held_receiver("store-1");
    let event = kasirmu_api::api_audit::ApiWriteEvent {
        method: "POST".to_string(),
        path: "/api/v1/sales".to_string(),
        status: 201,
        token_label: Some("script".to_string()),
        terminal_id: None,
        key_id: Some("key-id-42".to_string()),
        resource_id: Some("sale-created-9".to_string()),
        peer_ip: Some("192.168.1.77".to_string()),
        surface: Some("lan".to_string()),
    };
    sink.record(&event);
    let msg = rx.try_recv().expect("the event must be queued");
    match msg {
        AuditMsg::Row(AuditRow(entry)) => {
            assert_eq!(entry.target_type.as_deref(), Some("sales"));
            assert_eq!(
                entry.target_id.as_deref(),
                Some("sale-created-9"),
                "the audit row must name the sale it created"
            );
            assert!(
                entry.details.contains("/api/v1/sales"),
                "the details must keep the request path, got: {}",
                entry.details
            );
            // ADR-87 D5: the details carry the API key id when the
            // event has one.
            let details: serde_json::Value =
                serde_json::from_str(&entry.details).expect("details are JSON");
            assert_eq!(
                details["key_id"], "key-id-42",
                "the audit details must name the key id, got: {}",
                entry.details
            );
            // ADR-88 D7: which key, from where, over which surface.
            assert_eq!(
                details["peer_ip"], "192.168.1.77",
                "the audit details must name the peer, got: {}",
                entry.details
            );
            assert_eq!(
                details["surface"], "lan",
                "the audit details must name the surface, got: {}",
                entry.details
            );
        }
        AuditMsg::Flush(_) => panic!("expected a row, got a flush"),
    }
}

// ── Refusal / failure-counting pins (headroom slice) ─────────────────────
//
// Every loss path in this sink must be COUNTED, never silent: a sink that
// cannot open its connection, a shared connection whose insert fails, a
// writer that never spawned, a panicking target, a closed queue, and a
// flush whose writer is gone. Each test below drives one such door and
// asserts the counter (or the returned error) tells the truth.

fn write_event(
    path: &str,
    status: u16,
    label: Option<&str>,
) -> kasirmu_api::api_audit::ApiWriteEvent {
    kasirmu_api::api_audit::ApiWriteEvent {
        method: "POST".to_string(),
        path: path.to_string(),
        status,
        token_label: label.map(str::to_string),
        terminal_id: None,
        key_id: None,
        resource_id: None,
        peer_ip: None,
        surface: None,
    }
}

/// A store file whose directory vanished after the handler connection
/// opened: the second (audit) connection cannot open, so the sink must
/// degrade to the counted-failure `Unavailable` target — not refuse to
/// exist, and not silently drop rows.
#[tokio::test]
async fn a_sink_whose_file_vanished_counts_every_row_as_failed() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-audit-vanished");
    let db_path = scratch.path().join("store.sqlite");
    let conn = rusqlite::Connection::open(&db_path).expect("open handler connection");
    std::fs::remove_dir_all(scratch.path()).expect("vanish the store directory");

    let sink = StoreAuditSink::new(
        Arc::new(tokio::sync::Mutex::new(conn)),
        "store-vanished".to_string(),
    );
    assert_eq!(
        sink.writers_spawned(),
        1,
        "the sink still spawns its writer"
    );
    sink.record(&write_event("/api/v1/sales", 201, Some("script")));
    sink.flush().await;
    assert_eq!(
        sink.failure_count(),
        1,
        "a row the unavailable target refused must be counted, not dropped silently"
    );
    // The writer drained and exited on the flush barrier, so a second
    // flush is honestly already-durable — distinct from a writer that
    // vanished with rows still queued.
    assert!(
        sink.flush_inner().await.is_ok(),
        "flush after a drained writer exited must stay Ok"
    );
}

/// `StoreAuditSink::open` on a path no connection can take (a directory)
/// refuses with an error instead of building a sink on nothing.
#[test]
fn open_refuses_a_path_that_is_not_a_database_file() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-audit-open-dir");
    let result = StoreAuditSink::open(scratch.path(), "store-x".to_string());
    assert!(result.is_err(), "opening a directory as SQLite must refuse");
}

/// A bare in-memory handler connection has no file a second connection
/// could reach: `new` falls back to the shared connection, and an insert
/// failure there (no `audit_log` table) is counted like any other.
#[tokio::test]
async fn an_in_memory_store_falls_back_to_the_shared_connection_and_counts_failures() {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory connection");
    let sink = StoreAuditSink::new(
        Arc::new(tokio::sync::Mutex::new(conn)),
        "store-memory".to_string(),
    );
    sink.record(&write_event("/api/v1/products/42", 200, None));
    sink.flush().await;
    assert_eq!(
        sink.failure_count(),
        1,
        "the shared-connection insert failure must be counted"
    );
}

/// `start_writer` outside any runtime: `tokio::spawn` panics, the panic is
/// caught, and the sink reports zero writers and one counted failure
/// instead of panicking into the caller (`record`'s never-panic contract).
#[test]
fn start_writer_without_a_runtime_counts_instead_of_panicking() {
    let sink = StoreAuditSink::start_writer(AlwaysFails, "store-no-runtime".to_string());
    assert_eq!(sink.writers_spawned(), 0, "no runtime means no writer");
    assert_eq!(
        sink.failure_count(),
        1,
        "the unspawnable writer is a counted failure"
    );
}

/// A target whose insert panics must not kill the writer silently: the
/// `spawn_blocking` join error is counted.
#[tokio::test]
async fn a_panicking_audit_target_is_counted_not_fatal() {
    struct Panics;
    impl AuditTarget for Panics {
        fn insert(&self, _entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
            panic!("synthetic audit target panic");
        }
    }
    let sink = StoreAuditSink::start_writer(Panics, "store-panic".to_string());
    sink.record(&write_event("/api/v1/sales", 500, Some("script")));
    sink.flush().await;
    assert_eq!(
        sink.failure_count(),
        1,
        "a panicking insert is a counted failure"
    );
}

/// Recording into a queue whose writer is already gone counts the loss.
/// The event also pins the no-label / no-target row shape: `user_id`
/// falls back to `"api"` and a bare `/api/v1/` path names no target.
#[test]
fn record_into_a_closed_queue_counts_the_loss() {
    let (sink, rx) = sink_with_held_receiver("store-closed");
    drop(rx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    sink.record(&write_event("/api/v1/", 503, None));
    assert_eq!(
        sink.failure_count(),
        1,
        "a closed audit queue must count the row it could not take"
    );
}

/// Flush with a queued row and a dead writer: `flush_inner` hands the
/// failure back, and `flush` (the log-only door) returns instead of
/// hanging or panicking.
#[tokio::test]
async fn flush_reports_a_dead_writer_instead_of_hanging() {
    let (tx, rx) = mpsc::channel::<AuditMsg>(1);
    tx.try_send(AuditMsg::Row(AuditRow(entry_tagged("FLUSH-DEAD"))))
        .expect("queue one row");
    let sink = StoreAuditSink {
        tx,
        store_id: "store-flush-dead".to_string(),
        failures: Arc::new(AtomicU64::new(0)),
        reports: Arc::new(AtomicU64::new(0)),
        writers_spawned: Arc::new(AtomicU64::new(0)),
        pending: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
        shutdown: None,
    };
    drop(rx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = sink.flush_inner().await;
    assert!(
        result.is_err(),
        "flush to a dead writer must report, got {result:?}"
    );
    sink.flush().await;
}

/// Flush whose barrier is taken but whose reply is dropped without an
/// answer: the caller is told, not left waiting for the full window.
#[tokio::test]
async fn flush_reports_a_dropped_reply() {
    let (tx, mut rx) = mpsc::channel::<AuditMsg>(2);
    tx.try_send(AuditMsg::Row(AuditRow(entry_tagged("FLUSH-DROPPED"))))
        .expect("queue one row so the sink is not idle");
    let sink = StoreAuditSink {
        tx,
        store_id: "store-flush-dropped".to_string(),
        failures: Arc::new(AtomicU64::new(0)),
        reports: Arc::new(AtomicU64::new(0)),
        writers_spawned: Arc::new(AtomicU64::new(0)),
        pending: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
        shutdown: None,
    };
    let taker = tokio::spawn(async move {
        // Take the row, then the flush barrier, and drop its reply.
        let _row = rx.recv().await;
        let _barrier = rx.recv().await;
    });
    let result = sink.flush_inner().await;
    taker.await.expect("reply taker task");
    assert!(
        result.is_err(),
        "a dropped flush reply must report, got {result:?}"
    );
}

/// THE PIN: sending queued events to a writer that is already gone must
/// count EVERY event it cannot deliver, not just the first.
///
/// The defect counted one failure and returned, silently discarding the
/// remaining queued events — exactly the uncounted hole in the trail the
/// failure counter exists to make visible. Driven at the `send_pending`
/// seam with its own queue, so the count is exact: the parked queue
/// would let a concurrent pin add (or steal) events.
#[tokio::test]
async fn sending_to_a_dead_writer_counts_every_lost_event() {
    let (sink, rx) = sink_with_held_receiver("dead-send");
    drop(rx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let failures = Arc::new(AtomicU64::new(0));
    let pending = std::collections::VecDeque::from([
        AuditMsg::Row(AuditRow(entry_tagged("DEAD-SEND-1"))),
        AuditMsg::Row(AuditRow(entry_tagged("DEAD-SEND-2"))),
        AuditMsg::Row(AuditRow(entry_tagged("DEAD-SEND-LIVE"))),
    ]);
    let delivered =
        StoreAuditSink::send_pending(&sink.tx, &failures, &Arc::new(AtomicU64::new(0)), pending)
            .await;

    assert!(!delivered, "a dead writer cannot have taken the events");
    assert_eq!(
        failures.load(Ordering::Relaxed),
        3,
        "all three events were lost to the dead writer, so all three must be counted"
    );
}

/// THE PIN: a writer that dies MID-drain — after taking the first event
/// into its queue — counts exactly the events still undelivered, no more
/// and no fewer. Distinct timing from the already-dead writer above: the
/// refusal arrives through the parked , not the closed
/// check, and the event already handed over is not counted again.
#[tokio::test]
async fn a_writer_dying_mid_drain_counts_only_the_undelivered_events() {
    let (tx, rx) = mpsc::channel::<AuditMsg>(1);
    let failures = Arc::new(AtomicU64::new(0));
    let pending = std::collections::VecDeque::from([
        AuditMsg::Row(AuditRow(entry_tagged("MID-DRAIN-1"))),
        AuditMsg::Row(AuditRow(entry_tagged("MID-DRAIN-2"))),
        AuditMsg::Row(AuditRow(entry_tagged("MID-DRAIN-3"))),
    ]);
    let drain = tokio::spawn({
        let failures = Arc::clone(&failures);
        let tx = tx.clone();
        async move {
            StoreAuditSink::send_pending(&tx, &failures, &Arc::new(AtomicU64::new(0)), pending)
                .await
        }
    });

    // Wait until the first event is in the writer queue and the drain is
    // parked trying to hand over the second. Bounded, so a regression
    // fails with a message instead of hanging the suite.
    let parked = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while tx.capacity() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(parked.is_ok(), "the drain must fill the writer queue");

    drop(rx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let delivered = tokio::time::timeout(std::time::Duration::from_secs(10), drain)
        .await
        .expect("the drain must finish once the writer is gone")
        .expect("the drain task must not panic");

    assert!(!delivered, "a dead writer cannot have taken every event");
    assert_eq!(
        failures.load(Ordering::Relaxed),
        2,
        "the first event was handed over; the two still undelivered must be counted"
    );
}

/// THE PIN (per-sink parked queue): an event parked by sink A (a sync
/// caller with no runtime, queue full) must be published by sink A only —
/// never drained into sink B's trail, where it would land in the wrong
/// store's audit_log, and never stranded when B drains first.
///
/// The defect was a process-global parked queue: whichever sink next
/// hit a full queue on a runtime thread drained EVERY parked event into
/// its own writer, regardless of which store produced it.
#[tokio::test]
async fn a_parked_event_is_published_by_its_own_sink_only() {
    let (sink_a, mut rx_a) = sink_with_held_receiver("store-a");
    let (sink_b, mut rx_b) = sink_with_held_receiver("store-b");

    // Park A's event from a runtime-less thread, the sync-caller shape.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            sink_a.await_room(AuditMsg::Row(AuditRow(entry_tagged("A-PARKED"))));
        });
    });

    // Fill B's writer queue, then record on B: the full queue spawns B's
    // drain task, which (pre-fix) publishes the global parked queue —
    // including A's event — into B.
    for i in 0..8 {
        sink_b
            .tx
            .try_send(AuditMsg::Row(AuditRow(entry_tagged(
                // leak-free distinct tags are unnecessary; fillers share one
                "B-FILLER",
            ))))
            .unwrap_or_else(|_| panic!("filler {i} must fit B's queue"));
    }
    sink_b.record(&write_event("/api/v1/products/B-LIVE", 200, None));

    let mut delivered_b = Vec::new();
    let collect_b = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !delivered_b.iter().any(|t: &String| t == "B-LIVE") {
            match rx_b.recv().await {
                Some(msg) => delivered_b.push(tag_of(&msg).unwrap_or_default().to_string()),
                None => break,
            }
        }
    })
    .await;
    assert!(
        collect_b.is_ok(),
        "B's drain must deliver B-LIVE; got {delivered_b:?}"
    );
    assert!(
        !delivered_b.iter().any(|t| t == "A-PARKED"),
        "sink B must never publish sink A's parked event into its own trail; delivered: {delivered_b:?}"
    );

    // And A's event is not stranded by B draining first: A's own next
    // full-queue record publishes it into A.
    for i in 0..8 {
        sink_a
            .tx
            .try_send(AuditMsg::Row(AuditRow(entry_tagged("A-FILLER"))))
            .unwrap_or_else(|_| panic!("filler {i} must fit A's queue"));
    }
    sink_a.record(&write_event("/api/v1/products/A-LIVE", 200, None));

    let mut delivered_a = Vec::new();
    let collect_a = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !delivered_a.iter().any(|t: &String| t == "A-LIVE") {
            match rx_a.recv().await {
                Some(msg) => delivered_a.push(tag_of(&msg).unwrap_or_default().to_string()),
                None => break,
            }
        }
    })
    .await;
    assert!(
        collect_a.is_ok(),
        "A's drain must deliver A-LIVE; got {delivered_a:?}"
    );
    assert!(
        delivered_a.iter().any(|t| t == "A-PARKED"),
        "sink A must still publish its own parked event; delivered: {delivered_a:?}"
    );
    assert_eq!(sink_a.failure_count(), 0, "no loss on A's side");
    assert_eq!(sink_b.failure_count(), 0, "no loss on B's side");
}

/// THE PIN: parking is BOUNDED. A runtime-less caller facing a full
/// writer queue parks up to `AUDIT_CHANNEL_CAPACITY` events; the next
/// one is a COUNTED loss (failure counter + ERROR log), never silent
/// unbounded growth and never a silent drop. The boundary is exact:
/// the last slot still parks.
#[test]
fn parking_overflow_is_a_counted_loss_at_the_exact_boundary() {
    let (sink, _rx_held) = sink_with_held_receiver("park-overflow");
    {
        let mut q = unpoisoned_lock(&sink.pending);
        for _ in 0..AUDIT_CHANNEL_CAPACITY - 1 {
            q.push_back(AuditMsg::Row(AuditRow(entry_tagged("PARK-FILLER"))));
        }
    }
    // Last slot: parks, no failure.
    sink.await_room(AuditMsg::Row(AuditRow(entry_tagged("PARK-LAST"))));
    assert_eq!(sink.failure_count(), 0, "the last parking slot must park");
    assert_eq!(
        unpoisoned_lock(&sink.pending).len(),
        AUDIT_CHANNEL_CAPACITY,
        "the queue is now exactly full"
    );
    // One past capacity: counted loss, queue unchanged, event not parked.
    sink.await_room(AuditMsg::Row(AuditRow(entry_tagged("PARK-OVERFLOW"))));
    assert_eq!(
        sink.failure_count(),
        1,
        "an event that cannot park must be counted, not dropped silently"
    );
    let q = unpoisoned_lock(&sink.pending);
    assert_eq!(
        q.len(),
        AUDIT_CHANNEL_CAPACITY,
        "overflow must not grow the queue"
    );
    assert!(
        !q.iter().any(|m| tag_of(m) == Some("PARK-OVERFLOW")),
        "the overflowed event is the counted loss, not a parked event"
    );
}

/// THE BUG: `flush_inner`'s idle shortcut read an empty QUEUE as a durable
/// trail. When the writer had already taken the last row off the queue and
/// was still inside its INSERT, the queue was empty and flush returned Ok
/// for a row that was not committed yet — exactly the "accepted but not on
/// disk" state flush exists to rule out. Flush must wait for the in-flight
/// row, not just for the queue to empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn flush_waits_for_the_row_the_writer_is_still_inserting() {
    struct Gated {
        entered: Arc<std::sync::atomic::AtomicBool>,
        release: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
        inserted: Arc<AtomicU64>,
    }
    impl AuditTarget for Gated {
        fn insert(&self, _entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
            self.entered
                .store(true, std::sync::atomic::Ordering::Release);
            let (lock, cvar) = &*self.release;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = cvar.wait(open).unwrap();
            }
            self.inserted.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let inserted = Arc::new(AtomicU64::new(0));
    let sink = Arc::new(StoreAuditSink::start_writer(
        Gated {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            inserted: Arc::clone(&inserted),
        },
        "store-flush-inflight".to_string(),
    ));
    sink.record(&write_event("/api/v1/sales", 201, Some("script")));

    // Wait until the writer is INSIDE the insert: the row is off the queue
    // (backlog 0) but not yet committed.
    let inside = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !entered.load(std::sync::atomic::Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(inside.is_ok(), "the writer must enter the gated insert");
    assert_eq!(sink.backlog(), 0, "the in-flight row left the queue");

    let mut flushing = {
        let sink = Arc::clone(&sink);
        tokio::spawn(async move { sink.flush_inner().await })
    };
    let early = tokio::time::timeout(std::time::Duration::from_millis(300), &mut flushing).await;
    // Release the gate before asserting, so a failure cannot wedge the writer.
    {
        let (lock, cvar) = &*release;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    }
    assert!(
        early.is_err(),
        "flush must not report durable while the writer is still inserting"
    );
    let flushed = tokio::time::timeout(std::time::Duration::from_secs(10), flushing)
        .await
        .expect("flush must finish once the insert is released")
        .expect("the flush task must not panic");
    assert!(
        flushed.is_ok(),
        "flush after the insert must be Ok: {flushed:?}"
    );
    assert_eq!(inserted.load(Ordering::Relaxed), 1, "the row landed");
    assert_eq!(sink.failure_count(), 0, "nothing was lost");
}

/// A sink on a channel of exactly `capacity`, receiver held by the caller:
/// the flush-timeout pins need a queue whose fullness they control.
fn sink_on_channel(capacity: usize, tag: &str) -> (StoreAuditSink, mpsc::Receiver<AuditMsg>) {
    let (tx, rx) = mpsc::channel::<AuditMsg>(capacity);
    let sink = StoreAuditSink {
        tx,
        store_id: tag.to_string(),
        failures: Arc::new(AtomicU64::new(0)),
        reports: Arc::new(AtomicU64::new(0)),
        writers_spawned: Arc::new(AtomicU64::new(0)),
        pending: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
        shutdown: None,
    };
    (sink, rx)
}

/// Flush against a queue that stays FULL for the whole window: the barrier
/// itself cannot be enqueued, and flush must say so at its deadline rather
/// than wait forever behind a wedged writer. Paused time makes the 30 s
/// window instant and exact.
#[tokio::test(start_paused = true)]
async fn flush_reports_a_queue_that_stayed_full() {
    let (sink, _rx_held) = sink_on_channel(1, "store-flush-full");
    sink.tx
        .try_send(AuditMsg::Row(AuditRow(entry_tagged("FLUSH-FULL"))))
        .expect("fill the one-slot queue");
    let result = sink.flush_inner().await;
    assert_eq!(
        result,
        Err("audit queue stayed full for the whole flush window".to_string()),
        "a barrier that never got in must be reported, not waited on forever"
    );
}

/// Flush whose barrier IS enqueued but never answered (writer wedged
/// mid-drain): the reply wait is bounded by the same deadline, and the
/// barrier really was handed over — row first, then the flush marker.
#[tokio::test(start_paused = true)]
async fn flush_reports_a_writer_that_did_not_drain() {
    let (sink, mut rx) = sink_on_channel(2, "store-flush-nodrain");
    sink.tx
        .try_send(AuditMsg::Row(AuditRow(entry_tagged("FLUSH-NODRAIN"))))
        .expect("queue one row");
    let result = sink.flush_inner().await;
    assert_eq!(
        result,
        Err("audit writer did not drain in time".to_string()),
        "an unanswered barrier must be reported at the deadline"
    );
    let row = rx.try_recv().expect("the queued row is still there");
    assert_eq!(tag_of(&row), Some("FLUSH-NODRAIN"));
    let barrier = rx.try_recv().expect("the barrier was enqueued");
    assert!(
        matches!(barrier, AuditMsg::Flush(_)),
        "the second message is the flush barrier"
    );
}

/// Flush on a genuinely idle sink still enqueues its barrier (no idle
/// shortcut): the writer answers it, and only then is flush Ok.
#[tokio::test]
async fn flush_on_an_idle_sink_still_waits_for_the_barrier_reply() {
    let (sink, mut rx) = sink_on_channel(2, "store-flush-idle");
    let answerer = tokio::spawn(async move {
        match rx.recv().await {
            Some(AuditMsg::Flush(reply)) => {
                let _ = reply.send(());
                true
            }
            _ => false,
        }
    });
    let result = sink.flush_inner().await;
    assert!(result.is_ok(), "answered barrier means durable: {result:?}");
    assert!(
        answerer.await.expect("answerer task"),
        "flush must hand the writer a barrier even when the queue is empty"
    );
}

/// A recording target for the writer-lifetime pins: every inserted row's
/// target_id, in insert order.
#[derive(Clone, Default)]
struct RecordingTarget(Arc<std::sync::Mutex<Vec<String>>>);

impl AuditTarget for RecordingTarget {
    fn insert(&self, entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(entry.target_id.clone().unwrap_or_default());
        Ok(())
    }
}

/// Drive `run_audit_writer` directly, balancing the live-writer counter the
/// way `start_writer` does before spawning.
fn spawn_writer(
    rx: mpsc::Receiver<AuditMsg>,
    weak: mpsc::WeakSender<AuditMsg>,
    target: RecordingTarget,
) -> (
    tokio::task::JoinHandle<()>,
    Arc<AtomicU64>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    let failures = Arc::new(AtomicU64::new(0));
    let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handle = tokio::spawn(run_audit_writer(
        rx,
        target,
        Arc::clone(&failures),
        Arc::new(AtomicU64::new(0)),
        Arc::clone(&shutdown),
        weak,
        LiveWriterGuard::new(),
    ));
    (handle, failures, shutdown)
}

/// THE PIN: rows already queued when the last sender goes away are still
/// written, in order, and only then does the writer exit — disconnect is
/// drain-then-stop, never drop-what-is-queued. The shutdown flag is set so
/// a later flush can tell this from a writer that vanished.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writer_drains_queued_rows_after_the_sender_is_gone() {
    let (tx, rx) = mpsc::channel::<AuditMsg>(4);
    for tag in ["DRAIN-1", "DRAIN-2"] {
        tx.try_send(AuditMsg::Row(AuditRow(entry_tagged(tag))))
            .expect("queue a row");
    }
    let weak = tx.downgrade();
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let target = RecordingTarget::default();
    let (writer, failures, shutdown) = spawn_writer(rx, weak, target.clone());
    tokio::time::timeout(std::time::Duration::from_secs(10), writer)
        .await
        .expect("the writer must exit once the queue is drained and disconnected")
        .expect("the writer must not panic");
    assert_eq!(
        *target.0.lock().unwrap(),
        vec!["DRAIN-1".to_string(), "DRAIN-2".to_string()],
        "queued rows land in order even though no sender remains"
    );
    assert_eq!(failures.load(Ordering::Relaxed), 0, "nothing was lost");
    assert!(
        shutdown.load(Ordering::Acquire),
        "a drained exit sets the shutdown flag"
    );
}

/// THE PIN: an EMPTY channel with no senders left ends the writer at once.
/// Nothing can ever fill the queue again, so a writer that kept receiving
/// would park forever and `await_audit_writers` would never return.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writer_exits_on_an_empty_disconnected_channel() {
    let (tx, rx) = mpsc::channel::<AuditMsg>(4);
    let weak = tx.downgrade();
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let target = RecordingTarget::default();
    let (writer, failures, shutdown) = spawn_writer(rx, weak, target.clone());
    tokio::time::timeout(std::time::Duration::from_secs(10), writer)
        .await
        .expect("an empty disconnected channel must end the writer")
        .expect("the writer must not panic");
    assert!(target.0.lock().unwrap().is_empty(), "nothing to write");
    assert_eq!(failures.load(Ordering::Relaxed), 0, "nothing was lost");
    assert!(
        shutdown.load(Ordering::Acquire),
        "the exit is a drained exit, flagged as such"
    );
}

/// THE PIN: a writer parked waiting on an empty queue wakes and exits when
/// the last sender is dropped — the sink-drop shutdown path every
/// `await_audit_writers` caller relies on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writer_waiting_on_an_empty_queue_exits_when_the_sender_drops() {
    let (tx, rx) = mpsc::channel::<AuditMsg>(4);
    let weak = tx.downgrade();
    let target = RecordingTarget::default();
    let (writer, failures, shutdown) = spawn_writer(rx, weak, target.clone());
    // Let the writer reach its wait on the empty queue.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    tokio::time::timeout(std::time::Duration::from_secs(10), writer)
        .await
        .expect("dropping the last sender must wake and end the writer")
        .expect("the writer must not panic");
    assert_eq!(failures.load(Ordering::Relaxed), 0, "nothing was lost");
    assert!(
        shutdown.load(Ordering::Acquire),
        "the exit is a drained exit, flagged as such"
    );
}

/// THE PIN: aborting the writer task (what a test runtime shutting down
/// does to a writer whose sink outlived it) must still balance the
/// live-writer counter. The decrement used to sit at the end of
/// `run_audit_writer`, so an aborted writer leaked its count forever and
/// `await_audit_writers` yield-spun on it for the life of the process —
/// the full-suite hang where one test spins while every other test has
/// finished. The counter is process-global, so sibling writers may hold
/// it above the baseline briefly; they drain, a leak never does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aborted_writer_still_balances_the_live_writer_counter() {
    let baseline = LIVE_AUDIT_WRITERS.load(Ordering::Acquire);
    let (tx, rx) = mpsc::channel::<AuditMsg>(4);
    let weak = tx.downgrade();
    let target = RecordingTarget::default();
    let (writer, _failures, _shutdown) = spawn_writer(rx, weak, target);
    // Let the writer reach its wait on the empty queue, then abort it the
    // way runtime shutdown does. The sender stays alive throughout, so
    // only the abort can end the writer.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    writer.abort();
    let _ = writer.await;
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let balanced = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while LIVE_AUDIT_WRITERS.load(Ordering::Acquire) > baseline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        balanced.is_ok(),
        "an aborted writer must not leak its live-writer count: baseline {baseline}, now {}",
        LIVE_AUDIT_WRITERS.load(Ordering::Acquire)
    );
}

/// ADR-87 D5, the other half: a JWT write (no key id on the event)
/// keeps the previous details shape — no `key_id` entry at all,
/// rather than a null a reader must interpret.
#[test]
fn a_jwt_write_carries_no_key_id_in_details() {
    let (sink, mut rx) = sink_with_held_receiver("store-1");
    sink.record(&write_event("/api/v1/sales", 201, Some("script")));
    let msg = rx.try_recv().expect("the event must be queued");
    match msg {
        AuditMsg::Row(AuditRow(entry)) => {
            let details: serde_json::Value =
                serde_json::from_str(&entry.details).expect("details are JSON");
            assert!(
                details.get("key_id").is_none(),
                "no key_id entry for a JWT write, got: {}",
                entry.details
            );
        }
        AuditMsg::Flush(_) => panic!("expected a row, got a flush"),
    }
}

// ── ADR-88 D7: LAN security events ───────────────────────────────────

/// An aggregated auth-failure burst lands as one `local_api.lan_security`
/// row carrying count, peer and first/last timestamps — aggregation
/// throttles the writes, the count means nothing vanished.
#[test]
fn a_security_event_lands_as_a_lan_security_row() {
    let (sink, mut rx) = sink_with_held_receiver("store-1");
    sink.record_security(&kasirmu_api::api_audit::LanSecurityEvent {
        kind: "auth_failure".to_string(),
        peer_ip: Some("192.168.1.99".to_string()),
        surface: "lan".to_string(),
        count: 17,
        first_at: 1_700_000_000,
        last_at: 1_700_000_240,
        detail: None,
    });
    let msg = rx.try_recv().expect("the security event must be queued");
    match msg {
        AuditMsg::Row(AuditRow(entry)) => {
            assert_eq!(entry.action, "local_api.lan_security");
            assert_eq!(entry.target_type.as_deref(), Some("lan"));
            assert_eq!(entry.user_id, "api");
            assert_eq!(entry.outcome, "failure");
            let details: serde_json::Value =
                serde_json::from_str(&entry.details).expect("details are JSON");
            assert_eq!(details["event"], "auth_failure");
            assert_eq!(details["peer_ip"], "192.168.1.99");
            assert_eq!(details["surface"], "lan");
            assert_eq!(details["count"], 17);
            assert_eq!(details["first_at"], 1_700_000_000_i64);
            assert_eq!(details["last_at"], 1_700_000_240_i64);
            assert_eq!(details["store_id"], "store-1");
        }
        AuditMsg::Flush(_) => panic!("expected a row, got a flush"),
    }
}

/// Lifecycle kinds are successes; a failed start is a failure. The
/// outcome must tell the truth either way.
#[test]
fn lifecycle_security_outcomes_tell_the_truth() {
    let (sink, mut rx) = sink_with_held_receiver("store-1");
    for (kind, detail) in [
        ("lan_enabled", "192.168.1.50:3100"),
        ("lan_start_failed", "binding refused"),
    ] {
        sink.record_security(&kasirmu_api::api_audit::LanSecurityEvent {
            kind: kind.to_string(),
            peer_ip: None,
            surface: "lan".to_string(),
            count: 1,
            first_at: 1_700_000_000,
            last_at: 1_700_000_000,
            detail: Some(detail.to_string()),
        });
    }
    let mut outcomes = Vec::new();
    while let Ok(AuditMsg::Row(AuditRow(entry))) = rx.try_recv() {
        let details: serde_json::Value =
            serde_json::from_str(&entry.details).expect("details are JSON");
        outcomes.push((
            details["event"].as_str().unwrap_or_default().to_string(),
            entry.outcome,
            details["detail"].as_str().unwrap_or_default().to_string(),
        ));
    }
    assert_eq!(
        outcomes,
        vec![
            (
                "lan_enabled".to_string(),
                "success".to_string(),
                "192.168.1.50:3100".to_string()
            ),
            (
                "lan_start_failed".to_string(),
                "failure".to_string(),
                "binding refused".to_string()
            ),
        ]
    );
}

/// THE PIN: the flush window scales with the backlog it queues behind.
/// A flat window against a 1024-row channel reported a normally
/// draining saturated queue as "did not drain" — the flake this
/// scaling removes — while an idle flush keeps the original bound.
#[test]
fn flush_window_scales_with_the_backlog() {
    assert_eq!(flush_window(0), AUDIT_FLUSH_TIMEOUT);
    assert_eq!(
        flush_window(900),
        AUDIT_FLUSH_TIMEOUT + AUDIT_FLUSH_PER_ROW * 900,
        "a saturated queue gets a per-row allowance, not the idle bound"
    );
    assert_eq!(
        flush_window(usize::MAX),
        AUDIT_FLUSH_TIMEOUT + AUDIT_FLUSH_PER_ROW * AUDIT_CHANNEL_CAPACITY as u32,
        "the allowance is capped at the channel capacity: the bound stays a bound"
    );
}

/// THE PIN: a batch commit keeps the per-row failure contract. The
/// middle row of three reuses the first row's id, so its insert fails;
/// its savepoint rolls back, the neighbours still commit in the one
/// transaction, and the results line up with the entries.
#[test]
fn a_batch_row_failure_rolls_back_only_its_own_savepoint() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-audit-batch");
    let manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    manager.open_store("default").unwrap();
    let path = manager.checked_store_db_path("default").unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let target = std::sync::Mutex::new(conn);

    let first = entry_tagged("BATCH-1");
    let duplicate = first.clone();
    let third = entry_tagged("BATCH-3");
    let results = target.insert_batch(&[first, duplicate, third]);
    assert!(results[0].is_ok(), "first row commits: {:?}", results[0]);
    assert!(
        results[1].is_err(),
        "the duplicate id is refused and counted, not silently absorbed"
    );
    assert!(
        results[2].is_ok(),
        "the row behind the failure still commits: {:?}",
        results[2]
    );

    let reader = rusqlite::Connection::open(&path).unwrap();
    let count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE target_id IN ('BATCH-1', 'BATCH-3')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2, "both good rows are durable, the duplicate is not");
}

/// THE PIN: the writer drains a pre-filled queue in enqueue order
/// across batch boundaries, and a flush barrier queued behind the rows
/// is answered only after every row ahead of it has been written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writer_batches_a_prefilled_queue_in_order_and_answers_the_barrier_last() {
    const ROWS: usize = AUDIT_WRITER_BATCH + 44;
    let (tx, rx) = mpsc::channel::<AuditMsg>(ROWS + 1);
    // entry_tagged takes &'static str; leak the tags for the test's life.
    let tags: Vec<&'static str> = (0..ROWS)
        .map(|i| &*Box::leak(format!("BATCH-ORDER-{i:04}").into_boxed_str()))
        .collect();
    for tag in &tags {
        tx.try_send(AuditMsg::Row(AuditRow(entry_tagged(tag))))
            .expect("queue a row");
    }
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    tx.try_send(AuditMsg::Flush(reply_tx))
        .expect("queue the barrier");
    let weak = tx.downgrade();
    let target = RecordingTarget::default();
    let (writer, failures, _shutdown) = spawn_writer(rx, weak, target.clone());

    tokio::time::timeout(std::time::Duration::from_secs(10), reply_rx)
        .await
        .expect("the barrier must be answered")
        .expect("the barrier reply must not be dropped");
    assert_eq!(
        *target.0.lock().unwrap(),
        tags.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
        "every queued row lands in enqueue order before the barrier replies"
    );
    assert_eq!(failures.load(Ordering::Relaxed), 0, "nothing was lost");
    tokio::time::timeout(std::time::Duration::from_secs(10), writer)
        .await
        .expect("the writer exits after the barrier")
        .expect("the writer must not panic");
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// A migrated store file for the batch pins below.
fn batch_store(tag: &str) -> (kasirmu_test_support::ScratchDir, std::path::PathBuf) {
    let scratch = kasirmu_test_support::ScratchDir::new(tag);
    let manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    manager.open_store("default").unwrap();
    let path = manager.checked_store_db_path("default").unwrap();
    (scratch, path)
}

/// THE PIN: the shared-connection sink (the in-memory / busy-handler
/// fallback) drains through the same batch door as the dedicated
/// connection: every recorded row lands, none is counted lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_connection_sink_batches_rows_into_the_store() {
    let (_scratch, path) = batch_store("kasirmu-local-api-audit-shared-batch");
    let handlers = Arc::new(tokio::sync::Mutex::new(
        rusqlite::Connection::open(&path).unwrap(),
    ));
    let sink = StoreAuditSink::with_shared_connection(handlers, "default".to_string());
    for i in 0..5 {
        sink.record(&write_event(
            &format!("/api/v1/products/SHARED-{i}"),
            201,
            Some("script"),
        ));
    }
    sink.flush_inner().await.expect("the writer must drain");
    assert_eq!(sink.failure_count(), 0, "nothing was lost");
    let reader = rusqlite::Connection::open(&path).unwrap();
    let count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'api.write'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 5, "every recorded event is a row");
}

/// THE PIN: a batch handed a connection already inside a caller
/// transaction joins that transaction instead of opening its own —
/// the rows are visible inside it, durable only when the caller
/// commits, and gone if the caller rolls back. The single-row door
/// on the same target is the batch-of-one the trait defaults to.
#[test]
fn a_batch_inside_a_caller_transaction_joins_it() {
    let (_scratch, path) = batch_store("kasirmu-local-api-audit-join-tx");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("BEGIN").unwrap();
    let target = std::sync::Mutex::new(conn);

    let results = target.insert_batch(&[entry_tagged("JOIN-1"), entry_tagged("JOIN-2")]);
    assert!(
        results.iter().all(|r| r.is_ok()),
        "both rows join the caller transaction: {results:?}"
    );
    {
        let conn = target.lock().unwrap();
        let inside: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE target_id IN ('JOIN-1', 'JOIN-2')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(inside, 2, "rows are visible inside the transaction");
        conn.execute_batch("ROLLBACK").unwrap();
    }
    let reader = rusqlite::Connection::open(&path).unwrap();
    let after: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE target_id IN ('JOIN-1', 'JOIN-2')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after, 0, "the caller rollback takes the audit rows with it");

    target
        .insert(&entry_tagged("JOIN-SINGLE"))
        .expect("the single-row door commits on its own");
    let single: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE target_id = 'JOIN-SINGLE'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(single, 1, "the batch-of-one row is durable");
}

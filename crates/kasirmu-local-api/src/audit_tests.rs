//! Pins for the audit sink's parked-event queue ([`PENDING_AUDIT`]).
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

/// Poison [`PENDING_AUDIT`] while a guard is held, exactly the shape of the
/// panic that turns one earlier panic into a permanent outage.
fn poison_parked_queue() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // `unpoisoned_lock`, not `.lock()`: this must work whether or not a
        // concurrent pin has already poisoned the queue.
        let _held = unpoisoned_lock(&PENDING_AUDIT);
        panic!("poison the parked-queue mutex for this test");
    }));
    std::panic::set_hook(prev);
}

/// One audit event sitting in the queue before the poison, so the assertion
/// that follows is about events already promised a place, not about events a
/// test could simply push back in afterwards.
fn park_one(id: &'static str) {
    unpoisoned_lock(&PENDING_AUDIT).push_back(AuditMsg::Row(AuditRow(entry_tagged(id))));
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
        shutdown: None,
    };
    (sink, rx)
}

/// THE PIN: an event a runtime-less caller parked while the writer was busy
/// must still reach the writer after the queue's mutex has been poisoned.
///
/// The defect reached the queue with `.lock().map(..).unwrap_or_default()`, so
/// a poisoned lock silently became an empty queue: the parked event was
/// dropped, `record`'s "block, never drop" contract at `audit.rs:409-413` was
/// broken, and — unlike every sibling loss path in the file — no
/// `count_audit_failure` ran, so neither the counter nor the log said a word.
#[tokio::test]
async fn a_poisoned_parked_queue_still_delivers_its_events() {
    park_one("PARKED-DRAIN");
    poison_parked_queue();

    let (sink, mut rx) = sink_with_held_receiver("poisoned-drain");
    let failures = Arc::clone(&sink.failures);

    StoreAuditSink::drain_parked_then_send(
        sink.tx.clone(),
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
    poison_parked_queue();

    let (sink, _rx_held) = sink_with_held_receiver("poisoned-park");
    sink.await_room(AuditMsg::Row(AuditRow(entry_tagged("PARKED-PARK"))));

    let parked = unpoisoned_lock(&PENDING_AUDIT);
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
        resource_id: Some("sale-created-9".to_string()),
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
        }
        AuditMsg::Flush(_) => panic!("expected a row, got a flush"),
    }
}

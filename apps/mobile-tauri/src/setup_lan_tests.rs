//! Tests for the tablet LAN receive loop (`setup_lan.rs`).
//!
//! The loop reads a bounded broadcast channel: a burst that outruns
//! the tablet makes `recv` report `Lagged`, which is dropped events,
//! not a disconnect. Treating it as session end spawned a second
//! LAN client for the same terminal while the first kept
//! reconnecting unstopped.

use super::*;
use kasirmu_lan::LanEvent;
use tokio::sync::broadcast;

fn raw(payload: &str) -> LanEvent {
    LanEvent::RawJson(payload.to_string())
}

fn expect_raw(event: Option<LanEvent>, payload: &str) {
    match event {
        Some(LanEvent::RawJson(got)) => assert_eq!(got, payload),
        other => panic!("expected RawJson({payload:?}), got {other:?}"),
    }
}

/// A lagged receiver skips the dropped events and resumes at the
/// newest surviving ones; the session does not end.
#[tokio::test]
async fn a_lagged_receiver_resumes_at_the_surviving_events() {
    let (tx, mut rx) = broadcast::channel(2);
    for payload in ["0", "1", "2", "3"] {
        tx.send(raw(payload)).unwrap();
    }
    expect_raw(next_lan_event(&mut rx).await, "2");
    expect_raw(next_lan_event(&mut rx).await, "3");
}

/// Only a closed channel -- the client task actually ended -- ends
/// the session, after draining what was already queued.
#[tokio::test]
async fn a_closed_channel_ends_the_session_after_draining() {
    let (tx, mut rx) = broadcast::channel(2);
    tx.send(raw("last")).unwrap();
    drop(tx);
    expect_raw(next_lan_event(&mut rx).await, "last");
    assert!(next_lan_event(&mut rx).await.is_none());
}

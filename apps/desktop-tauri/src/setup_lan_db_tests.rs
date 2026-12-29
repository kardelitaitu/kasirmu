//! Sibling tests for the LAN setup helpers that take a plain connection.
//!
//! configure() itself needs a real tauri::App, but the pieces it drives -
//! the bind resolution, the KDS event applier, the queue snapshot builder
//! and the complete-rebuild guard - are pure over a rusqlite connection and
//! a cache lock, and none of them had a test.

use super::*;

use kasirmu_core::migrations;
use kasirmu_lan::KdsSyncEvent;
use kasirmu_lan::{KdsLineItemBumped, KdsOrderPlaced, KdsOrderReady, KdsOrderRecalled};

fn fresh() -> rusqlite::Connection {
    migrations::fresh_db()
}

fn now() -> String {
    "2026-12-29T00:00:00.000Z".to_string()
}

#[test]
fn the_bind_address_fails_closed_unless_an_external_bind_is_authorised() {
    // An external literal is only honoured with an operator PSK.
    assert_eq!(
        resolve_lan_bind_addr("192.168.1.10", true),
        "192.168.1.10:9180"
    );
    assert_eq!(
        resolve_lan_bind_addr("192.168.1.10", false),
        "127.0.0.1:9180"
    );
    assert_eq!(resolve_lan_bind_addr("0.0.0.0", false), "127.0.0.1:9180");
    // Loopback is always allowed, and "localhost" is normalised.
    assert_eq!(resolve_lan_bind_addr("127.0.0.1", false), "127.0.0.1:9180");
    assert_eq!(resolve_lan_bind_addr("localhost", true), "127.0.0.1:9180");
    // Anything unparseable falls back rather than widening the listener.
    for bad in ["  ", "example.com", "10.0.0.1:9180", "::zzz"] {
        assert_eq!(
            resolve_lan_bind_addr(bad, true),
            "127.0.0.1:9180",
            "{bad:?} must not produce a widened bind"
        );
    }
}

#[test]
fn unix_now_secs_is_a_plausible_epoch() {
    let now = unix_now_secs();
    // 2020-01-01 .. 2100-01-01, so a clock that answered 0 or a duration in
    // microseconds is caught here rather than in a lease comparison.
    assert!((1_577_836_800..4_102_444_800).contains(&now), "{now}");
}

#[test]
fn collect_kds_tickets_answers_an_empty_queue_without_error() {
    let db = fresh();
    let tickets = collect_kds_tickets(&db).expect("an empty queue is not an error");
    assert_eq!(tickets.len(), 0);
}

#[test]
fn every_replicated_kds_event_is_absorbed_without_panicking_on_unknown_rows() {
    let db = fresh();

    // A bump whose line is not on the named ticket is REFUSED (the arm
    // exists to stop a bump moving a line on another ticket).
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: "no-line".into(),
            stations: vec![],
            to_status: "ready".into(),
            bumped_by: None,
            occurred_at: now(),
        }),
    );
    // A ready for an unknown ticket: the forward-only machine refuses it and
    // the arm must treat that as a replay, not a fault.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::OrderReady(KdsOrderReady {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            stations: vec![],
            display_number: None,
            ready_at: None,
            bumped_by: None,
            occurred_at: now(),
        }),
    );
    // A LINE-scoped recall has no writer, so it must be refused rather than
    // escalated to a whole-ticket recall.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: Some("no-line".into()),
            stations: vec![],
            recall_to: "preparing".into(),
            reason: None,
            occurred_at: now(),
        }),
    );
    // A whole-ticket recall on an unknown ticket warns but does not panic.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: None,
            stations: vec![],
            recall_to: "preparing".into(),
            reason: None,
            occurred_at: now(),
        }),
    );
    // Placement carries no per-peer state to apply on the receiving side.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            store_id: Some("store-a".into()),
            table_number: None,
            ticket_prefix: "T".into(),
            stations: vec![],
            display_number: None,
            items: vec![],
            notes: String::default(),
            priority: false,
            occurred_at: now(),
        }),
    );
}

#[test]
fn a_snapshot_rebuild_is_published_only_when_every_store_answered() {
    let cache = std::sync::RwLock::new(crate::lan_server::KdsQueueSnapshot::default());

    // No store read at all: keep the previous snapshot.
    assert!(!apply_kds_snapshot_rebuild(&cache, vec![]));
    // A partial failure: keep it too.
    assert!(!apply_kds_snapshot_rebuild(
        &cache,
        vec![Err("store read failed".to_string())]
    ));
    // A complete rebuild with a genuinely empty queue IS published.
    assert!(apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![])]));
}

//! Tests for LAN uplink event construction (`lan_uplink.rs`).
//!
//! The contract these pin: the exact wire frame a tablet-originated KDS
//! status transition publishes to the desktop and peer tablets. The
//! receiving side demuxes on the `type` tag and applies by
//! `kds_order_id`, so a wrong tag, a swapped id, or a frame published for
//! a status that must stay silent is a board divergence no local test
//! would otherwise see — the send itself is a no-op without a LAN handle.

use super::*;

fn order(status: &str) -> KdsOrder {
    KdsOrder {
        id: "kds-1".to_string(),
        sale_id: "sale-1".to_string(),
        store_id: Some("store-1".to_string()),
        target_instance_id: None,
        status: status.to_string(),
        items_summary: "2x Soup".to_string(),
        item_count: 2,
        display_number: Some(42),
        ticket_prefix: String::new(),
        received_at: "2026-12-30T05:00:00Z".to_string(),
        started_at: Some("2026-12-30T05:01:00Z".to_string()),
        ready_at: Some("2026-12-30T05:05:00Z".to_string()),
        served_at: None,
        prep_time_seconds: 300,
        kitchen_zone: None,
        notes: String::new(),
        table_number: None,
        priority: false,
    }
}

fn frame(status: &str) -> serde_json::Value {
    let json = kds_status_uplink(
        &order(status),
        Some("tablet-7".to_string()),
        "2026-12-30T05:05:01Z".to_string(),
    )
    .unwrap_or_else(|| panic!("status {status} must publish an uplink frame"));
    serde_json::from_str(&json).expect("uplink frame is valid JSON")
}

/// A ready transition publishes `kds.order_ready` carrying the ticket's
/// identity, display number and ready stamp, the bumping terminal, and
/// empty stations (broadcast: tablet tickets are untargeted).
#[test]
fn ready_publishes_order_ready_frame() {
    let v = frame("ready");
    assert_eq!(v["type"], "kds.order_ready");
    assert_eq!(v["kds_order_id"], "kds-1");
    assert_eq!(v["sale_id"], "sale-1");
    assert_eq!(v["stations"], serde_json::json!([]));
    assert_eq!(v["display_number"], 42);
    assert_eq!(v["ready_at"], "2026-12-30T05:05:00Z");
    assert_eq!(v["bumped_by"], "tablet-7");
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01Z");
}

/// A ticket with no display number or ready stamp still publishes, with
/// those fields (and an unprovisioned bumper) null rather than invented — peers render what the row
/// holds.
#[test]
fn ready_without_display_number_or_stamp_publishes_nulls() {
    let mut o = order("ready");
    o.display_number = None;
    o.ready_at = None;
    let json = kds_status_uplink(&o, None, "2026-12-30T05:05:01Z".into()).expect("ready publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["display_number"], serde_json::Value::Null);
    assert_eq!(v["ready_at"], serde_json::Value::Null);
    assert_eq!(v["bumped_by"], serde_json::Value::Null);
}

/// A move back to `preparing` or `pending` publishes
/// `kds.order_recalled` for the whole ticket (no line, no reason), with
/// the recall-to status verbatim so peers revert to the same state.
#[test]
fn recall_publishes_order_recalled_frame() {
    for status in ["preparing", "pending"] {
        let v = frame(status);
        assert_eq!(v["type"], "kds.order_recalled", "status {status}");
        assert_eq!(v["kds_order_id"], "kds-1");
        assert_eq!(v["sale_id"], "sale-1");
        assert_eq!(v["line_item_id"], serde_json::Value::Null);
        assert_eq!(v["stations"], serde_json::json!([]));
        assert_eq!(v["recall_to"], status);
        assert_eq!(v["reason"], serde_json::Value::Null);
        assert_eq!(v["occurred_at"], "2026-12-30T05:05:01Z");
    }
}

/// Served and cancelled tickets publish nothing (they leave peer boards
/// via discovery), and an unrecognised or case-variant status must not
/// be guessed into a frame either.
#[test]
fn other_statuses_publish_nothing() {
    for status in ["served", "cancelled", "Ready", " ready", ""] {
        assert!(
            kds_status_uplink(
                &order(status),
                Some("tablet-7".into()),
                "2026-12-30T05:05:01Z".into()
            )
            .is_none(),
            "status {status:?} must publish no uplink frame"
        );
    }
}

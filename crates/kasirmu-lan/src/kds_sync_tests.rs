use super::*;
use kasirmu_core::kds::{KdsLineItem, KdsModifier, KdsOrder};

// ── Test doubles ─────────────────────────────────────────────────────

/// Minimal frozen-type ticket row for snapshot tests.
fn sample_order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.into(),
        sale_id: "sale-7".into(),
        store_id: Some("store-1".into()),
        target_instance_id: None,
        status: "preparing".into(),
        items_summary: "Steak x2".into(),
        item_count: 2,
        display_number: Some(101),
        ticket_prefix: "".into(),
        received_at: "2026-09-13T08:00:00Z".into(),
        started_at: Some("2026-09-13T08:01:00Z".into()),
        ready_at: None,
        served_at: None,
        prep_time_seconds: 420,
        kitchen_zone: Some("grill".into()),
        notes: "no onions".into(),
        table_number: Some("T5".into()),
        priority: false,
    }
}

fn sample_line(kds_order_id: &str, id: &str) -> KdsLineItem {
    KdsLineItem {
        id: id.into(),
        kds_order_id: kds_order_id.into(),
        sku: "STEAK".into(),
        display_name: "Grilled Steak".into(),
        qty: 2,
        course: Some("main".into()),
        modifiers: vec![KdsModifier {
            name: "Temperature".into(),
            choice: "Medium Rare".into(),
            price_minor: 0,
        }],
        line_position: 1,
        item_status: "preparing".into(),
        started_at: Some("2026-09-13T08:01:00Z".into()),
        ready_at: None,
        served_at: None,
        created_at: "2026-09-13T08:00:00Z".into(),
    }
}

fn order_placed(stations: Vec<String>) -> KdsOrderPlaced {
    KdsOrderPlaced {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-7".into(),
        store_id: Some("store-1".into()),
        stations,
        display_number: Some(101),
        table_number: Some("T5".into()),
        ticket_prefix: "#".into(),
        items: vec![sample_line("kds-1", "line-1")],
        notes: "no onions".into(),
        priority: true,
        occurred_at: "2026-09-13T08:02:00Z".into(),
    }
}

fn line_bumped(stations: Vec<String>) -> KdsLineItemBumped {
    KdsLineItemBumped {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-7".into(),
        line_item_id: "line-1".into(),
        stations,
        to_status: "ready".into(),
        bumped_by: Some("expo-1".into()),
        occurred_at: "2026-09-13T08:10:00Z".into(),
    }
}

fn order_ready(stations: Vec<String>) -> KdsOrderReady {
    KdsOrderReady {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-7".into(),
        stations,
        display_number: Some(101),
        ready_at: Some("2026-09-13T08:12:00Z".into()),
        bumped_by: Some("expo-1".into()),
        occurred_at: "2026-09-13T08:12:00Z".into(),
    }
}

fn order_recalled(stations: Vec<String>) -> KdsOrderRecalled {
    KdsOrderRecalled {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-7".into(),
        line_item_id: Some("line-1".into()),
        stations,
        recall_to: "preparing".into(),
        reason: Some("wrong temp".into()),
        occurred_at: "2026-09-13T08:15:00Z".into(),
    }
}

// ── Serde round-trips (one per variant) ──────────────────────────────

#[test]
fn order_placed_serde_roundtrip() {
    let event = KdsSyncEvent::OrderPlaced(order_placed(vec!["grill".into()]));
    let json = serde_json::to_string(&event).unwrap();
    let back: KdsSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        KdsSyncEvent::OrderPlaced(e) => {
            assert_eq!(e.kds_order_id, "kds-1");
            assert_eq!(e.sale_id, "sale-7");
            assert_eq!(e.stations, vec!["grill".to_string()]);
            assert_eq!(e.items.len(), 1);
            assert_eq!(e.items[0].qty, 2);
            assert_eq!(e.items[0].modifiers[0].choice, "Medium Rare");
            assert!(e.priority);
            assert_eq!(e.occurred_at, "2026-09-13T08:02:00Z");
        }
        other => panic!("expected OrderPlaced, got {other:?}"),
    }
}

#[test]
fn line_item_bumped_serde_roundtrip() {
    let event = KdsSyncEvent::LineItemBumped(line_bumped(vec!["grill".into()]));
    let json = serde_json::to_string(&event).unwrap();
    let back: KdsSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        KdsSyncEvent::LineItemBumped(e) => {
            assert_eq!(e.line_item_id, "line-1");
            assert_eq!(e.to_status, "ready");
            assert_eq!(e.bumped_by.as_deref(), Some("expo-1"));
        }
        other => panic!("expected LineItemBumped, got {other:?}"),
    }
}

#[test]
fn order_ready_serde_roundtrip() {
    let event = KdsSyncEvent::OrderReady(order_ready(vec![]));
    let json = serde_json::to_string(&event).unwrap();
    let back: KdsSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        KdsSyncEvent::OrderReady(e) => {
            assert_eq!(e.ready_at.as_deref(), Some("2026-09-13T08:12:00Z"));
            assert!(e.stations.is_empty(), "empty = broadcast intent");
        }
        other => panic!("expected OrderReady, got {other:?}"),
    }
}

#[test]
fn order_recalled_serde_roundtrip() {
    let event = KdsSyncEvent::Recalled(order_recalled(vec!["fry".into()]));
    let json = serde_json::to_string(&event).unwrap();
    let back: KdsSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        KdsSyncEvent::Recalled(e) => {
            assert_eq!(e.line_item_id.as_deref(), Some("line-1"));
            assert_eq!(e.recall_to, "preparing");
            assert_eq!(e.reason.as_deref(), Some("wrong temp"));
        }
        other => panic!("expected Recalled, got {other:?}"),
    }
}

#[test]
fn recall_without_line_item_is_whole_ticket() {
    let mut e = order_recalled(vec!["fry".into()]);
    e.line_item_id = None;
    let event = KdsSyncEvent::Recalled(e);
    let json = serde_json::to_string(&event).unwrap();
    let back: KdsSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        KdsSyncEvent::Recalled(e) => assert!(e.line_item_id.is_none()),
        other => panic!("unexpected {other:?}"),
    }
}

// ── Wire tag placement (pins the fast-path prefix) ───────────────────

#[test]
fn every_variant_serialises_tag_as_first_key() {
    for event in [
        KdsSyncEvent::OrderPlaced(order_placed(vec![])),
        KdsSyncEvent::LineItemBumped(line_bumped(vec![])),
        KdsSyncEvent::OrderReady(order_ready(vec![])),
        KdsSyncEvent::Recalled(order_recalled(vec![])),
    ] {
        let json = serde_json::to_string(&event).unwrap();
        assert!(
            json.starts_with(KDS_EVENT_TAG_PREFIX),
            "tag must be the first key for {json}"
        );
        assert!(json.contains(&format!("\"type\":\"{}\"", event.tag())));
        assert_eq!(event.stations().len(), 0);
    }
}

#[test]
fn tag_values_are_the_documented_namespace() {
    assert_eq!(
        KdsSyncEvent::OrderPlaced(order_placed(vec![])).tag(),
        EVENT_ORDER_PLACED
    );
    assert_eq!(
        KdsSyncEvent::LineItemBumped(line_bumped(vec![])).tag(),
        EVENT_LINE_ITEM_BUMPED
    );
    assert_eq!(
        KdsSyncEvent::OrderReady(order_ready(vec![])).tag(),
        EVENT_ORDER_READY
    );
    assert_eq!(
        KdsSyncEvent::Recalled(order_recalled(vec![])).tag(),
        EVENT_ORDER_RECALLED
    );
    assert_eq!(
        KdsSyncEvent::OrderPlaced(order_placed(vec![])).event_name(),
        "kds.sync"
    );
}

// ── Station-scoped delivery logic ────────────────────────────────────

fn scoped_line(stations: &[&str]) -> String {
    serde_json::to_string(&KdsSyncEvent::OrderPlaced(order_placed(
        stations.iter().map(|s| s.to_string()).collect(),
    )))
    .unwrap()
}

fn grill_sub() -> PeerSubscription {
    PeerSubscription {
        device_id: Some("kds-grill".into()),
        station_ids: vec!["grill".into()],
    }
}

#[test]
fn event_station_scope_only_matches_kds_lines() {
    assert_eq!(
        event_station_scope(&scoped_line(&["grill", "fry"])),
        Some(vec!["grill".to_string(), "fry".to_string()])
    );
    // Legacy event lines carry no scope → no opinion → deliver to all.
    assert_eq!(
        event_station_scope("{\"sale_id\":\"s1\",\"total_minor\":100}"),
        None
    );
    assert_eq!(event_station_scope("{\"type\":\"ping\"}"), None);
    assert_eq!(event_station_scope("not json at all"), None);
}

#[test]
fn whitespace_prefixed_kds_line_keeps_its_station_scope() {
    // Twin parity with `LanEvent::parse` (client.rs), which trims the
    // wire line before the tag-prefix check: a whitespace-prefixed
    // scoped KDS line is still received as a typed KDS event, so the
    // delivery filter must read the same scope instead of failing
    // open to every station.
    let scoped = scoped_line(&["grill"]);
    for padded in [format!(" {scoped}"), format!("\t{scoped} \r")] {
        assert_eq!(
            event_station_scope(&padded),
            Some(vec!["grill".to_string()]),
            "padded line {padded:?} lost its station scope"
        );
        assert!(should_deliver(Some(&grill_sub()), &padded));
        let fry_only = PeerSubscription {
            device_id: Some("kds-fry".into()),
            station_ids: vec!["fry".into()],
        };
        assert!(
            !should_deliver(Some(&fry_only), &padded),
            "padded grill ticket must not reach the fry station"
        );
    }
}

#[test]
fn unparsable_kds_line_fails_open() {
    // Correct prefix, broken JSON: the predicate must return None so the
    // caller delivers (fail-open) rather than silently dropping.
    assert_eq!(event_station_scope(r#"{"type":"kds.order_placed"#), None);
}

#[test]
fn legacy_peer_without_subscription_receives_everything() {
    let scoped = scoped_line(&["grill"]);
    assert!(should_deliver(None, &scoped));
    assert!(should_deliver(None, "{\"type\":\"ping\"}"));
}

#[test]
fn expo_peer_receives_all_stations() {
    let expo = PeerSubscription {
        device_id: Some("expo-screen".into()),
        station_ids: vec![],
    };
    assert!(expo.receives_all());
    assert!(should_deliver(Some(&expo), &scoped_line(&["grill"])));
    assert!(should_deliver(Some(&expo), &scoped_line(&["fry", "cold"])));
    assert!(should_deliver(Some(&expo), "{\"type\":\"ping\"}"));
}

#[test]
fn station_scoped_peer_only_receives_matching_stations() {
    let grill = grill_sub();
    assert!(should_deliver(Some(&grill), &scoped_line(&["grill"])));
    assert!(should_deliver(
        Some(&grill),
        &scoped_line(&["fry", "grill"])
    ));
    assert!(!should_deliver(Some(&grill), &scoped_line(&["fry"])));
    assert!(!should_deliver(Some(&grill), &scoped_line(&["cold"])));
    // Multi-station peer matches on any overlap.
    let multi = PeerSubscription {
        device_id: None,
        station_ids: vec!["grill".into(), "cold".into()],
    };
    assert!(should_deliver(Some(&multi), &scoped_line(&["cold"])));
    assert!(!should_deliver(Some(&multi), &scoped_line(&["fry"])));
}

#[test]
fn broadcast_intent_events_reach_scoped_peers() {
    // Empty `stations` on the event mirrors resolve_kds_targets'
    // fallback: everyone sees it, scoped peers included.
    assert!(should_deliver(Some(&grill_sub()), &scoped_line(&[])));
}

#[test]
fn scoped_peer_still_receives_unscoped_legacy_lines() {
    assert!(should_deliver(Some(&grill_sub()), "{\"type\":\"ping\"}"));
    assert!(should_deliver(
        Some(&grill_sub()),
        "{\"sale_id\":\"s1\",\"course_id\":\"main\"}"
    ));
}

#[test]
fn subscription_from_wire_requires_a_signal() {
    // Pure legacy hello: neither field present → no subscription at all.
    assert!(subscription_from_wire(vec![], None).is_none());
    // Expo registers with a device id but no stations.
    let expo = subscription_from_wire(vec![], Some("expo-1".into())).unwrap();
    assert!(expo.receives_all());
    assert_eq!(expo.device_id.as_deref(), Some("expo-1"));
    let grill = subscription_from_wire(vec!["grill".into()], None).unwrap();
    assert!(!grill.receives_all());
}

// ── KdsSyncHandler (event-bus bridge) ────────────────────────────────

#[test]
fn kds_sync_handler_forwards_tagged_json() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = KdsSyncHandler { tx };
    handler
        .handle(&KdsSyncEvent::OrderReady(order_ready(vec!["grill".into()])))
        .unwrap();
    let received = rx.try_recv().unwrap();
    assert!(received.starts_with(KDS_EVENT_TAG_PREFIX));
    assert!(received.contains("kds.order_ready"));
    assert!(received.contains("kds-1"));
}

// ── Old-payload wire compatibility ───────────────────────────────────
//
// These capture the PRE-kds-sync wire shapes verbatim: the same bytes an
// old client sends and an old POS emits today must keep parsing with the
// extended (serde-default) structs.

#[test]
fn old_schema_discover_still_deserializes() {
    #[derive(Deserialize)]
    struct OldDiscoverProbe {
        op: String,
        #[serde(default)]
        want_queue: bool,
        #[serde(default)]
        station_ids: Vec<String>,
        #[serde(default)]
        device_id: Option<String>,
    }
    // Verbatim pre-kds-sync discover line (DiscoverMsg in peer.rs gains
    // exactly these defaulted fields).
    let line = r#"{"op":"discover"}"#;
    let probe: OldDiscoverProbe = serde_json::from_str(line).unwrap();
    assert_eq!(probe.op, "discover");
    assert!(!probe.want_queue);
    assert_eq!(probe.station_ids, [] as [std::string::String; 0]);
    assert!(probe.device_id.is_none());
}

#[test]
fn old_schema_discovery_response_still_deserializes() {
    // Verbatim pre-kds-sync KdsDiscoverResponse JSON (devices omitted,
    // transports already present — the active_queue field must default).
    let old_payload = r#"{
        "restaurant_pos_id":"pos-1",
        "devices":[],
        "version":"0.0.37",
        "transports":["noise-psk-v1","legacy-psk-v1"]
    }"#;
    let parsed: crate::KdsDiscoverResponse = serde_json::from_str(old_payload).unwrap();
    assert_eq!(parsed.restaurant_pos_id, "pos-1");
    assert!(parsed.active_queue.is_none());
    // Re-serialization must omit the new field entirely (skip_serializing_if).
    let out = serde_json::to_string(&parsed).unwrap();
    assert!(
        !out.contains("active_queue"),
        "None must not appear on the wire: {out}"
    );
}

#[test]
fn new_discovery_response_roundtrips_with_active_queue() {
    let snapshot = KdsQueueSnapshot {
        generated_at: "2026-09-13T09:00:00Z".into(),
        tickets: vec![KdsQueueTicket {
            order: sample_order("kds-9"),
            line_items: vec![sample_line("kds-9", "line-9")],
            stations: vec!["grill".into()],
        }],
    };
    let response = crate::KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.37".into(),
        transports: vec!["noise-psk-v1".into()],
        active_queue: Some(snapshot),
        table_states: None,
        active_leases: None,
    };
    let json = serde_json::to_string(&response).unwrap();
    assert!(json.contains("\"active_queue\""));
    // from_value: KdsDiscoverResponse carries `&'static str` fields that
    // cannot borrow out of the owned `json` string.
    let back: crate::KdsDiscoverResponse =
        serde_json::from_value(serde_json::from_str(&json).unwrap()).unwrap();
    let queue = back.active_queue.expect("active_queue must round-trip");
    assert_eq!(queue.generated_at, "2026-09-13T09:00:00Z");
    assert_eq!(queue.tickets.len(), 1);
    assert_eq!(queue.tickets[0].order.id, "kds-9");
    assert_eq!(queue.tickets[0].line_items[0].sku, "STEAK");
    assert_eq!(queue.tickets[0].stations, vec!["grill".to_string()]);
}

// ── Snapshot apply path & discovery response building ────────────────

fn provider() -> KdsQueueProvider {
    Arc::new(|| KdsQueueSnapshot {
        generated_at: "2026-09-13T09:00:00Z".into(),
        tickets: vec![KdsQueueTicket {
            order: sample_order("kds-9"),
            line_items: vec![sample_line("kds-9", "line-9")],
            stations: vec!["grill".into()],
        }],
    })
}

const BASE_PAYLOAD: &str =
    r#"{"restaurant_pos_id":"pos-1","devices":[],"version":"0.0.37","transports":[]}"#;

#[test]
fn non_opting_peer_gets_byte_identical_payload() {
    // No opt-in — even with a provider configured, legacy bytes hold.
    let out = build_discovery_response(BASE_PAYLOAD, false, Some(&provider()), false, None, None);
    assert_eq!(out, BASE_PAYLOAD);
    // Opt-in but no provider configured: still unchanged.
    let out = build_discovery_response(BASE_PAYLOAD, true, None, false, None, None);
    assert_eq!(out, BASE_PAYLOAD);
}

#[test]
fn opt_in_peer_gets_active_queue_injected() {
    let out = build_discovery_response(BASE_PAYLOAD, true, Some(&provider()), false, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["restaurant_pos_id"], "pos-1");
    let queue = value
        .get("active_queue")
        .expect("active_queue must be injected");
    assert_eq!(queue["generated_at"], "2026-09-13T09:00:00Z");
    assert_eq!(queue["tickets"][0]["order"]["id"], "kds-9");
    assert_eq!(queue["tickets"][0]["stations"][0], "grill");
}

#[test]
fn injection_survives_typed_deserialize_on_client_side() {
    // The client-side apply path: an injected response parses straight
    // into the typed response with the snapshot populated.
    let out = build_discovery_response(BASE_PAYLOAD, true, Some(&provider()), false, None, None);
    let parsed: crate::KdsDiscoverResponse =
        serde_json::from_value(serde_json::from_str(&out).unwrap()).unwrap();
    let queue = parsed.active_queue.expect("typed apply path");
    assert_eq!(queue.tickets.len(), 1);
    assert_eq!(queue.tickets[0].order.status, "preparing");
    assert_eq!(queue.tickets[0].order.item_count, 2);
    // Snapshot-first ordering: the event dedup rule documented in the
    // module header — occurred_at <= generated_at is already applied.
    let event_ts = "2026-09-13T08:59:00Z";
    assert!(event_ts <= queue.generated_at.as_str());
    let later = "2026-09-13T09:00:01Z";
    assert!(later > queue.generated_at.as_str());
}

#[test]
fn opt_in_peer_gets_table_states_injected() {
    let table_provider: TableStateProvider = Arc::new(|| {
        vec![kasirmu_core::Table {
            id: "tbl-1".into(),
            name: "Table 1".into(),
            capacity: 4,
            pos_x: 20.0,
            pos_y: 30.0,
            shape: "circle".into(),
            width: 10.0,
            height: 10.0,
            status: "occupied".into(),
            active_sale_id: Some("sale-99".into()),
            section: "Main Dining".into(),
            active: true,
            sort_order: 1,
            created_at: "2026-10-07T00:00:00Z".into(),
            updated_at: "2026-10-07T01:00:00Z".into(),
        }]
    });
    let lease_provider: TableLeaseProvider = Arc::new(|| {
        vec![crate::table_sync::TableLease {
            table_id: "tbl-1".into(),
            terminal_id: "term-pos-1".into(),
            terminal_label: Some("POS 1".into()),
            held_cart_id: None,
            lease_ttl_ms: 30000,
            acquired_at: "2026-10-07T00:00:00Z".into(),
            expires_at_epoch_ms: 30000,
        }]
    });
    let out = build_discovery_response(
        BASE_PAYLOAD,
        false,
        None,
        true,
        Some(&table_provider),
        Some(&lease_provider),
    );
    let parsed: crate::KdsDiscoverResponse =
        serde_json::from_value(serde_json::from_str(&out).unwrap()).unwrap();
    let tables = parsed.table_states.expect("table_states must be injected");
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].id, "tbl-1");
    assert_eq!(tables[0].status, "occupied");
    let leases = parsed
        .active_leases
        .expect("active_leases must be injected");
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].table_id, "tbl-1");
    assert_eq!(leases[0].terminal_id, "term-pos-1");
}

#[test]
fn malformed_payload_is_returned_unchanged() {
    // Non-JSON and non-object payloads must not gain a snapshot key —
    // the response degrades to the legacy bytes instead of breaking.
    assert_eq!(
        build_discovery_response("not json", true, Some(&provider()), false, None, None),
        "not json"
    );
    assert_eq!(
        build_discovery_response("[1,2,3]", true, Some(&provider()), false, None, None),
        "[1,2,3]"
    );
}

#[test]
fn empty_snapshot_still_satisfies_the_opt_in() {
    let empty: KdsQueueProvider = Arc::new(|| KdsQueueSnapshot {
        generated_at: "2026-09-13T09:00:00Z".into(),
        tickets: vec![],
    });
    let out = build_discovery_response(BASE_PAYLOAD, true, Some(&empty), false, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        value["active_queue"]["tickets"].as_array().unwrap().len(),
        0
    );
}

#[test]
fn snapshot_applies_events_filter_by_capture_time() {
    // Snapshot apply semantics used by clients: tickets carry their own
    // stations, and post-apply live traffic follows the same delivery
    // predicate as before the reconnect.
    let snapshot = provider()();
    assert_eq!(snapshot.generated_at, "2026-09-13T09:00:00Z");
    assert_eq!(snapshot.tickets[0].stations, vec!["grill".to_string()]);
    let grill = grill_sub();
    let cold = PeerSubscription {
        device_id: Some("kds-cold".into()),
        station_ids: vec!["cold".into()],
    };
    let ticket_scope = scoped_line(&["grill"]);
    assert!(should_deliver(Some(&grill), &ticket_scope));
    assert!(!should_deliver(Some(&cold), &ticket_scope));
}

#[test]
fn a_discover_refinement_cannot_widen_an_explicit_station_scope() {
    // Hello scoped the peer to the grill; a discover with the wire's empty
    // station list means "expo" for a fresh peer, not for this one.
    let hello = PeerSubscription {
        device_id: Some("kds-grill".to_string()),
        station_ids: vec!["grill".to_string()],
    };
    let discover = PeerSubscription {
        device_id: None,
        station_ids: Vec::new(),
    };
    let merged = merge_refined_subscription(Some(hello), Some(discover))
        .expect("a refinement keeps the subscription");
    assert_eq!(merged.station_ids, vec!["grill".to_string()]);
}

#[test]
fn a_discover_refinement_cannot_erase_the_replay_identity() {
    let hello = PeerSubscription {
        device_id: Some("kds-grill".to_string()),
        station_ids: Vec::new(),
    };
    let discover = PeerSubscription {
        device_id: None,
        station_ids: Vec::new(),
    };
    let merged = merge_refined_subscription(Some(hello), Some(discover))
        .expect("a refinement keeps the subscription");
    assert_eq!(merged.device_id.as_deref(), Some("kds-grill"));
}

#[test]
fn a_discover_refinement_may_narrow_or_name_what_it_carries() {
    let hello = PeerSubscription {
        device_id: Some("kds-grill".to_string()),
        station_ids: vec!["grill".to_string(), "fry".to_string()],
    };
    let narrower = PeerSubscription {
        device_id: Some("kds-fry".to_string()),
        station_ids: vec!["fry".to_string()],
    };
    let merged = merge_refined_subscription(Some(hello), Some(narrower)).expect("kept");
    assert_eq!(merged.station_ids, vec!["fry".to_string()]);
    assert_eq!(merged.device_id.as_deref(), Some("kds-fry"));
}

#[test]
fn a_peer_without_a_hello_adopts_the_discover_as_is() {
    let discover = PeerSubscription {
        device_id: Some("kds-bare".to_string()),
        station_ids: vec!["bar".to_string()],
    };
    let merged = merge_refined_subscription(None, Some(discover)).expect("adopted");
    assert_eq!(merged.station_ids, vec!["bar".to_string()]);
    assert_eq!(merged.device_id.as_deref(), Some("kds-bare"));
    // No discover at all leaves the hello alone.
    let hello = PeerSubscription {
        device_id: None,
        station_ids: vec!["grill".to_string()],
    };
    assert_eq!(
        merge_refined_subscription(Some(hello), None)
            .expect("kept")
            .station_ids,
        vec!["grill".to_string()]
    );
}

#[test]
fn a_station_scoped_peer_matches_its_own_device_id() {
    // The producer's `stations` are DEVICE ids (`resolve_kds_targets` inserts
    // `device.id`), while the peer's subscription lists topology station ids. A
    // station-scoped tablet that identified itself used to match neither and was
    // skipped for every ticket — this pins the intersection.
    let subscription = PeerSubscription {
        device_id: Some("kds-grill".to_string()),
        station_ids: vec!["grill".to_string()],
    };
    let line =
        r#"{"type":"kds.order_placed","stations":["kds-grill","kds-bar"],"kds_order_id":"o1"}"#;
    assert!(
        should_deliver(Some(&subscription), line),
        "the peer's own device id is a targeted station"
    );
    let other = r#"{"type":"kds.order_placed","stations":["kds-bar"],"kds_order_id":"o2"}"#;
    assert!(
        !should_deliver(Some(&subscription), other),
        "another device's ticket must not reach this peer"
    );
    // A station-id payload still matches by station.
    let by_station = r#"{"type":"kds.order_placed","stations":["grill"],"kds_order_id":"o3"}"#;
    assert!(should_deliver(Some(&subscription), by_station));
}

#[test]
fn a_reconnect_snapshot_is_filtered_to_the_peers_scope() {
    // The queue provider serves the whole kitchen; a scoped peer must receive
    // only the tickets it is responsible for.
    let snapshot = KdsQueueSnapshot {
        generated_at: "2026-12-24T00:00:00Z".to_string(),
        tickets: vec![
            KdsQueueTicket {
                order: snapshot_order("k-1"),
                line_items: Vec::new(),
                stations: vec!["kds-grill".to_string()],
            },
            KdsQueueTicket {
                order: snapshot_order("k-1"),
                line_items: Vec::new(),
                stations: vec!["kds-bar".to_string()],
            },
            KdsQueueTicket {
                order: snapshot_order("k-1"),
                line_items: Vec::new(),
                stations: Vec::new(),
            },
        ],
    };
    let provider_snapshot = snapshot.clone();
    let provider: KdsQueueProvider = std::sync::Arc::new(move || provider_snapshot.clone());
    let scoped = PeerSubscription {
        device_id: Some("kds-grill".to_string()),
        station_ids: vec!["grill".to_string()],
    };
    let response = build_discovery_response_scoped(
        r#"{"op":"discover","want_queue":true}"#,
        true,
        Some(&provider),
        false,
        None,
        None,
        Some(&scoped),
    );
    let value: serde_json::Value = serde_json::from_str(&response).expect("json");
    let tickets = value["active_queue"]["tickets"]
        .as_array()
        .expect("tickets");
    assert_eq!(
        tickets.len(),
        2,
        "the peer keeps its own ticket and the unscoped one, not the bar's: {response}"
    );
}

#[test]
fn an_unscoped_peer_receives_the_whole_reconnect_snapshot() {
    let snapshot = KdsQueueSnapshot {
        generated_at: "2026-12-24T00:00:00Z".to_string(),
        tickets: vec![
            KdsQueueTicket {
                order: snapshot_order("k-1"),
                line_items: Vec::new(),
                stations: vec!["kds-grill".to_string()],
            },
            KdsQueueTicket {
                order: snapshot_order("k-1"),
                line_items: Vec::new(),
                stations: vec!["kds-bar".to_string()],
            },
        ],
    };
    let filtered = filter_queue_snapshot(snapshot, None);
    assert_eq!(filtered.tickets.len(), 2);
}

fn snapshot_order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.into(),
        sale_id: "sale-1".into(),
        store_id: Some("store-1".into()),
        target_instance_id: None,
        status: "preparing".into(),
        items_summary: "1x Espresso".into(),
        item_count: 1,
        display_number: Some(1),
        ticket_prefix: "A".into(),
        received_at: "2026-12-24T00:00:00Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

/// An empty `device_id` is no identity at all: two peers that both send
/// `"device_id":""` must not collapse into one subscription identity (and,
/// downstream, one shared replay queue). With no stations either, that is
/// a pure legacy discover.
#[test]
fn an_empty_device_id_is_no_identity() {
    assert!(subscription_from_wire(vec![], Some(String::default())).is_none());
    let scoped = subscription_from_wire(vec!["grill".into()], Some(String::default()))
        .expect("stations still scope the peer");
    assert_eq!(scoped.device_id, None);
    assert_eq!(scoped.station_ids, vec!["grill".to_string()]);
}

/// A padded or control-carrying `device_id` is no identity either:
/// device ids are producer-minted and matched verbatim (replay key,
/// uplink binding), so `" expo-1 "` can never exact-match the terminal
/// it almost names — and trimming it would bind an identity the wire
/// did not name. It is dropped exactly like the empty spelling, never
/// repaired. Interior whitespace is refused for the same reason.
#[test]
fn padded_or_control_device_id_is_no_identity() {
    for bad in [
        " expo-1",
        "expo-1 ",
        "expo 1",
        "   ",
        "expo\u{7}1",
        "\u{1b}expo-1",
    ] {
        assert!(
            subscription_from_wire(vec![], Some(bad.into())).is_none(),
            "device_id {bad:?} alone must bind nothing"
        );
        let scoped = subscription_from_wire(vec!["grill".into()], Some(bad.into()))
            .expect("stations still scope the peer");
        assert_eq!(scoped.device_id, None, "device_id {bad:?} must be dropped");
        assert_eq!(scoped.station_ids, vec!["grill".to_string()]);
    }
}

/// Station ids are producer-minted and matched verbatim against event
/// scope, so a padded/control/blank entry can never match the station
/// it almost names. Such entries are dropped — never trimmed into a
/// station the wire did not name — while well-formed entries keep
/// their order. A list of only malformed entries is no scope signal,
/// matching how the discover wrapper already drops blank entries.
#[test]
fn padded_or_control_station_ids_are_dropped_not_trimmed() {
    let sub = subscription_from_wire(
        vec![
            " grill".into(),
            "fry\u{7}".into(),
            "grill".into(),
            String::default(),
            "  ".into(),
            "fry station".into(),
            "fry".into(),
        ],
        None,
    )
    .expect("well-formed stations still scope the peer");
    assert_eq!(
        sub.station_ids,
        vec!["grill".to_string(), "fry".to_string()]
    );
    assert!(!sub.receives_all());

    // Only malformed entries and no device: no signal, like a legacy
    // discover. With a device, the peer is Expo with that identity —
    // the malformed scope is not trimmed into "grill".
    assert!(subscription_from_wire(vec![" grill".into()], None).is_none());
    let expo = subscription_from_wire(vec!["grill\u{7}".into()], Some("expo-1".into()))
        .expect("device id still subscribes");
    assert_eq!(expo.device_id.as_deref(), Some("expo-1"));
    assert!(expo.station_ids.is_empty());
}

/// A refinement carrying an empty device id must not erase the identity
/// the hello established — the empty string is an omission, not a rename
/// to a shared `""` identity.
#[test]
fn a_refinement_with_empty_device_id_keeps_the_hello_identity() {
    let hello = PeerSubscription {
        device_id: Some("kds-grill".into()),
        station_ids: vec!["grill".into()],
    };
    let discover = PeerSubscription {
        device_id: Some(String::default()),
        station_ids: vec!["grill".into()],
    };
    let merged = merge_refined_subscription(Some(hello), Some(discover)).unwrap();
    assert_eq!(merged.device_id.as_deref(), Some("kds-grill"));
}

const STALE_PAYLOAD: &str = r#"{"restaurant_pos_id":"pos-1","devices":[],"version":"0.0.37","transports":[],"active_queue":{"generated_at":"2020-01-01T00:00:00Z","tickets":[]},"table_states":[{"id":"stale"}],"active_leases":[{"table_id":"stale"}]}"#;

/// A snapshot key baked into the static discovery payload is stale by
/// construction. A peer that opts in must never be served it as if live:
/// when the matching provider is missing the key is dropped, not retained.
#[test]
fn stale_snapshot_keys_are_not_served_to_an_opting_peer() {
    // Opts into the queue, but no queue provider is configured.
    let out = build_discovery_response(STALE_PAYLOAD, true, None, false, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        value.get("active_queue").is_none(),
        "stale queue retained: {out}"
    );
    assert_eq!(value["restaurant_pos_id"], "pos-1");
    // Opts into tables, but neither table provider is configured.
    let out = build_discovery_response(STALE_PAYLOAD, false, None, true, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        value.get("table_states").is_none(),
        "stale tables retained: {out}"
    );
    assert!(
        value.get("active_leases").is_none(),
        "stale leases retained: {out}"
    );
}

/// Provider mismatch: opting into one snapshot while only the other
/// provider exists refreshes nothing the peer asked for — the stale key
/// for the requested snapshot is dropped, the unrequested snapshot is
/// neither injected nor stripped (legacy payload content), and a fresh
/// provider value always replaces a stale key.
#[test]
fn provider_mismatch_drops_stale_and_never_injects_unrequested() {
    let table_provider: TableStateProvider = Arc::new(Vec::new);
    // Wants queue; only a table provider exists.
    let out = build_discovery_response(
        STALE_PAYLOAD,
        true,
        None,
        false,
        Some(&table_provider),
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        value.get("active_queue").is_none(),
        "stale queue retained: {out}"
    );
    assert_eq!(
        value["table_states"][0]["id"], "stale",
        "unrequested snapshot keys stay as legacy payload content"
    );
    // Wants tables; only a queue provider exists.
    let out = build_discovery_response(STALE_PAYLOAD, false, Some(&provider()), true, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        value.get("table_states").is_none(),
        "stale tables retained: {out}"
    );
    assert!(
        value.get("active_leases").is_none(),
        "stale leases retained: {out}"
    );
    assert_eq!(
        value["active_queue"]["generated_at"], "2020-01-01T00:00:00Z",
        "queue was not requested, so it is neither refreshed nor stripped"
    );
    // Wants the queue and the provider exists: fresh replaces stale.
    let out = build_discovery_response(STALE_PAYLOAD, true, Some(&provider()), false, None, None);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        value["active_queue"]["generated_at"],
        "2026-09-13T09:00:00Z"
    );
}

/// Pin the legacy side of the stale-key rule: a peer that opts into
/// nothing gets the payload byte-identical, stale keys and all — the
/// documented non-opting guarantee — and an opting peer with no providers
/// and no stale keys also gets byte-identical bytes.
#[test]
fn non_opting_peer_keeps_payload_byte_identical_even_with_stale_keys() {
    let out = build_discovery_response(STALE_PAYLOAD, false, Some(&provider()), false, None, None);
    assert_eq!(out, STALE_PAYLOAD);
    let out = build_discovery_response(BASE_PAYLOAD, true, None, true, None, None);
    assert_eq!(out, BASE_PAYLOAD);
}

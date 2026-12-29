//! Fuzz target for LAN wire-line parsing (`kasirmu-lan`).
//!
//! Every byte a LAN peer sends lands in one of these parsers before
//! any trust decision: `LanEvent::parse` (table/kds/crdt typed events
//! or raw JSON), and `event_station_scope`, whose inner `ScopeProbe`
//! deserialization decides which peers a KDS line is delivered to
//! (fail-open: unparsable means deliver to all). `should_deliver`
//! composes the probe with a subscription. All of them must be total
//! over arbitrary peer text: no panic, and the fail-open contract
//! must hold (a line with no readable scope is delivered).
//!
//! The peer `DiscoverMsg` deserialization
//! (`{"op":"discover",...}`, a private struct in `peer.rs`) is
//! reached through the doc-hidden `fuzz_parse_discover_msg` seam,
//! which runs the same deserialize + `op` check + subscription
//! normalisation phase 1 runs.
//!
//! Input is capped at 65535 bytes — the largest frame the LAN
//! transport admits — and decoded lossily: `LanEvent::parse` takes
//! `&str`, so the UTF-8 boundary is the transport's, not the
//! parser's. Besides the input verbatim, the harness also feeds
//! prefix-forced variants (`{"type":"kds.` / `table.` / `crdt.` +
//! input) so mutations reach the typed deserializers and the
//! ScopeProbe instead of dying on the tag-prefix check, plus a
//! subscription built from the input for `should_deliver`.
//!
//! Requires the `kasirmu-lan-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-lan-fuzz lan_parse`
//! Seed corpus: `corpus/lan_parse/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-lan-fuzz")]
use kasirmu_lan::{
    LanEvent, PeerSubscription, event_station_scope, fuzz_parse_discover_msg, should_deliver,
};

#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_line(line: &str) {
    // DiscoverMsg via its seam: any line may be a discover request.
    if let Some((_want_queue, _want_tables, subscription)) = fuzz_parse_discover_msg(line) {
        // A negotiated subscription never carries an empty device id
        // (that spelling is "no identity" and is normalised away).
        if let Some(sub) = &subscription {
            assert_ne!(
                sub.device_id.as_deref(),
                Some(""),
                "empty device_id must normalise to None"
            );
        }
        let _ = should_deliver(subscription.as_ref(), line);
    }

    let event = LanEvent::parse(line);
    if let LanEvent::RawJson(raw) = &event {
        // The raw fallback is the trimmed line, verbatim.
        assert_eq!(raw, line.trim(), "RawJson must carry the trimmed line");
    }

    // ScopeProbe via its public entry: only kds.-prefixed lines have
    // a scope opinion; everything else is None (fail open). The
    // prefix check is on the TRIMMED line, mirroring LanEvent::parse:
    // a whitespace-padded KDS line is received as a typed event, so
    // it must keep its station scope instead of failing open.
    let scope = event_station_scope(line);
    if !line.trim().starts_with("{\"type\":\"kds.") {
        assert!(scope.is_none(), "non-kds line must have no station scope");
    }
    if matches!(&event, LanEvent::Kds(_)) {
        assert!(
            scope.is_some(),
            "typed KDS event must carry a station scope opinion"
        );
    }

    // Delivery composition: no subscription, an Expo subscription
    // (empty station list) and a scoped subscription must all answer
    // without panicking; the first two always deliver.
    assert!(should_deliver(None, line), "no subscription must deliver");
    let expo = PeerSubscription {
        device_id: None,
        station_ids: vec![],
    };
    assert!(
        should_deliver(Some(&expo), line),
        "expo subscription must deliver"
    );
    let scoped = PeerSubscription {
        device_id: Some(line.chars().take(16).collect()),
        station_ids: vec![line.chars().take(8).collect(), "grill".to_owned()],
    };
    let delivered = should_deliver(Some(&scoped), line);
    if scope.as_ref().is_none_or(|stations| stations.is_empty()) {
        // Fail-open contract: no readable scope (or broadcast-intent
        // empty scope) delivers to every peer, scoped or not.
        assert!(delivered, "unscoped line must fail open to delivery");
    }
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fuzz_target!(|data: &[u8]| {
    if data.len() > 65535 {
        return;
    }
    let text = String::from_utf8_lossy(data);
    check_line(&text);
    // Prefix-forced variants: reach the typed table/kds/crdt
    // deserializers and the ScopeProbe with arbitrary tails.
    for prefix in [
        "{\"type\":\"kds.",
        "{\"type\":\"table.",
        "{\"type\":\"crdt.",
    ] {
        let mut forced = String::with_capacity(prefix.len() + text.len());
        forced.push_str(prefix);
        forced.push_str(&text);
        if forced.len() <= 65535 {
            check_line(&forced);
        }
    }
});

#[cfg(not(feature = "kasirmu-lan-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-lan-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-lan-fuzz lan_parse
});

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
//! Oracles are exact, not no-panic: discarding results would let
//! regressions pass forever as long as nothing crashed — a
//! `should_deliver` that always delivers (station filter dead), an
//! `event_station_scope` that reads the wrong field and reports an
//! empty broadcast scope for every KDS line, a discover normaliser
//! that stops dropping padded/oversized identities (replay-queue
//! identity sharing, unbounded retained station list), or a typed
//! parse that swaps families. So this target asserts:
//!
//! - delivery is an iff: a station-scoped peer receives a line
//!   exactly when the scope is unreadable/empty (fail open) or
//!   intersects its station ids / device id, probed with
//!   subscriptions built from the line's own scope (member,
//!   non-member, and device-id-only match);
//! - a typed KDS event's scope equals its own `stations` verbatim,
//!   and (guarded against duplicate-key / escaped-key spellings a
//!   `serde_json::Value` probe cannot see) the scope of any
//!   `kds.`-prefixed JSON line equals the line's `stations` field
//!   exactly — absent means `Some([])`, an array of strings means
//!   that array, anything else means `None` (fail open);
//! - typed table/kds/crdt events round-trip: re-serialising and
//!   re-parsing yields the same family and tag (and stations);
//! - an accepted discover line's `want_queue` / `want_tables` and
//!   normalised subscription equal an independent `Value`-based
//!   reading of the wire fields run through the documented
//!   normalisation (device id 1..=128 bytes, at most 64 stations of
//!   1..=128 bytes, strict identity spelling — no whitespace or
//!   control characters — malformed entries dropped, no signal
//!   means no subscription).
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

/// Strict identity spelling, mirroring `foundation::identity::
/// classify_identity` as applied by `subscription_from_wire`:
/// non-empty, no whitespace, no control characters.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn strict_identity(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The delivery contract as an iff, given a subscription and the
/// line's already-read station scope.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn expected_delivery(subscription: Option<&PeerSubscription>, scope: Option<&Vec<String>>) -> bool {
    let Some(sub) = subscription else {
        return true;
    };
    if sub.station_ids.is_empty() {
        return true;
    }
    match scope {
        None => true,
        Some(stations) if stations.is_empty() => true,
        Some(stations) => stations.iter().any(|target| {
            sub.station_ids.iter().any(|mine| mine == target)
                || sub.device_id.as_deref() == Some(target.as_str())
        }),
    }
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_discover(line: &str, scope: Option<&Vec<String>>) {
    let Some((want_queue, want_tables, subscription)) = fuzz_parse_discover_msg(line) else {
        return;
    };

    // Bounds/strictness invariants hold even when the independent
    // Value reading below is unavailable (e.g. an unknown field
    // carries a number Value refuses but the struct ignores).
    if let Some(sub) = &subscription {
        assert!(
            sub.device_id.is_some() || !sub.station_ids.is_empty(),
            "subscription with no signal must be None, not Some(empty)"
        );
        if let Some(device_id) = &sub.device_id {
            assert!(
                device_id.len() <= 128 && strict_identity(device_id),
                "accepted device_id must be a bounded strict identity: {device_id:?}"
            );
        }
        assert!(
            sub.station_ids.len() <= 64,
            "accepted subscription over the 64-station cap"
        );
        for station in &sub.station_ids {
            assert!(
                station.len() <= 128 && strict_identity(station),
                "accepted station id must be a bounded strict identity: {station:?}"
            );
        }
    }

    // Exact cross-check against an independent reading of the wire
    // fields. Inside the Some arm, duplicate known keys are
    // impossible (the struct deserializer refuses them), so the
    // Value reading (last-key-wins) cannot disagree on shape.
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
        && let Some(object) = value.as_object()
    {
        assert_eq!(
            object.get("op").and_then(|op| op.as_str()),
            Some("discover"),
            "accepted discover line must carry op=discover"
        );
        assert_eq!(
            want_queue,
            object
                .get("want_queue")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "want_queue must echo the wire field"
        );
        assert_eq!(
            want_tables,
            object
                .get("want_tables")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "want_tables must echo the wire field"
        );

        // Documented normalisation, replicated: oversized/empty
        // dropped before the 64-station cap, then strict-identity
        // filtering; no surviving signal means no subscription.
        let raw_device = object
            .get("device_id")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let device_id = raw_device
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .filter(|id| strict_identity(id));
        let raw_stations: Vec<String> = object
            .get("station_ids")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let station_ids: Vec<String> = raw_stations
            .into_iter()
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .take(64)
            .filter(|id| strict_identity(id))
            .collect();
        let expected = if station_ids.is_empty() && device_id.is_none() {
            None
        } else {
            Some(PeerSubscription {
                device_id,
                station_ids,
            })
        };
        assert_eq!(
            subscription, expected,
            "normalised subscription must equal the documented normalisation"
        );
    }

    // The negotiated subscription's delivery answer is exact too,
    // not discarded.
    assert_eq!(
        should_deliver(subscription.as_ref(), line),
        expected_delivery(subscription.as_ref(), scope),
        "discover subscription delivery must follow the iff contract"
    );
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_line(line: &str) {
    let trimmed = line.trim();
    let event = LanEvent::parse(line);
    let scope = event_station_scope(line);

    check_discover(line, scope.as_ref());

    // Typed classification: family matches the tag prefix, the raw
    // fallback is the trimmed line verbatim, and a typed event
    // round-trips through serialisation to the same family/tag.
    match &event {
        LanEvent::RawJson(raw) => {
            assert_eq!(raw, trimmed, "RawJson must carry the trimmed line");
        }
        LanEvent::Table(table) => {
            assert!(
                trimmed.starts_with("{\"type\":\"table."),
                "table event from a non-table line"
            );
            let wire = serde_json::to_string(table).expect("table event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", table.tag())),
                "serialised table event must lead with its tag"
            );
            match LanEvent::parse(&wire) {
                LanEvent::Table(again) => {
                    assert_eq!(again.tag(), table.tag(), "table round-trip changed tag")
                }
                _ => panic!("table event did not round-trip as table"),
            }
        }
        LanEvent::Kds(kds) => {
            assert!(
                trimmed.starts_with("{\"type\":\"kds."),
                "kds event from a non-kds line"
            );
            // The delivery scope is the event's own stations,
            // verbatim — not merely Some, and never an empty
            // broadcast scope substituted for a scoped event.
            assert_eq!(
                scope.as_deref(),
                Some(kds.stations()),
                "typed KDS scope must equal the event stations"
            );
            let wire = serde_json::to_string(kds).expect("kds event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", kds.tag())),
                "serialised kds event must lead with its tag"
            );
            match LanEvent::parse(&wire) {
                LanEvent::Kds(again) => {
                    assert_eq!(again.tag(), kds.tag(), "kds round-trip changed tag");
                    assert_eq!(
                        again.stations(),
                        kds.stations(),
                        "kds round-trip changed stations"
                    );
                }
                _ => panic!("kds event did not round-trip as kds"),
            }
        }
        LanEvent::Crdt(crdt) => {
            assert!(
                trimmed.starts_with("{\"type\":\"crdt."),
                "crdt event from a non-crdt line"
            );
            let wire = serde_json::to_string(crdt).expect("crdt event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", crdt.tag())),
                "serialised crdt event must lead with its tag"
            );
            match LanEvent::parse(&wire) {
                LanEvent::Crdt(again) => {
                    assert_eq!(again.tag(), crdt.tag(), "crdt round-trip changed tag")
                }
                _ => panic!("crdt event did not round-trip as crdt"),
            }
        }
        LanEvent::Discovery(_) => {
            panic!("LanEvent::parse must never yield Discovery")
        }
    }

    // ScopeProbe via its public entry: only kds.-prefixed lines have
    // a scope opinion; everything else is None (fail open). The
    // prefix check is on the TRIMMED line, mirroring LanEvent::parse:
    // a whitespace-padded KDS line is received as a typed event, so
    // it must keep its station scope instead of failing open.
    if !trimmed.starts_with("{\"type\":\"kds.") {
        assert!(scope.is_none(), "non-kds line must have no station scope");
    } else if !trimmed.contains('\\') && trimmed.matches("\"stations\"").count() <= 1 {
        // Exact scope reading for any kds.-prefixed JSON line,
        // including unknown variants the typed parser refuses: the
        // probe must read the `stations` field itself. The guards
        // exclude spellings a Value probe cannot adjudicate:
        // duplicate `stations` keys (struct probe refuses, Value
        // keeps the last) and escaped keys (`stat\u0069ons`).
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(object) = value.as_object()
        {
            let expected: Option<Vec<String>> = match object.get("stations") {
                None => Some(Vec::new()),
                Some(serde_json::Value::Array(items))
                    if items.iter().all(|item| item.is_string()) =>
                {
                    Some(
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect(),
                    )
                }
                Some(_) => None,
            };
            assert_eq!(
                scope, expected,
                "station scope must equal the line's stations field exactly"
            );
        }
    }

    // Delivery composition, exact in both directions: no
    // subscription and Expo always deliver; a scoped peer delivers
    // iff the scope is unreadable/empty or intersects.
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
    assert_eq!(
        should_deliver(Some(&scoped), line),
        expected_delivery(Some(&scoped), scope.as_ref()),
        "scoped delivery must follow the iff contract"
    );

    // Scope-derived probes: the three arms a fixed subscription
    // almost never reaches — station member, non-member (must
    // skip), and device-id-only match (producer fills `stations`
    // with device ids).
    if let Some(stations) = &scope
        && let Some(member) = stations.first()
    {
        let by_station = PeerSubscription {
            device_id: None,
            station_ids: vec![member.clone()],
        };
        assert!(
            should_deliver(Some(&by_station), line),
            "station member must receive its scoped line"
        );

        let mut non_member = format!("{member}-not-a-station");
        while stations.contains(&non_member) {
            non_member.push('x');
        }
        let by_non_member = PeerSubscription {
            device_id: Some(non_member.clone()),
            station_ids: vec![non_member],
        };
        assert!(
            !should_deliver(Some(&by_non_member), line),
            "non-member scoped peer must skip a scoped line"
        );

        let by_device = PeerSubscription {
            device_id: Some(member.clone()),
            station_ids: vec!["some-other-station".to_owned()],
        };
        // Only a pure device-id probe when the station arm cannot
        // also match.
        if !stations.iter().any(|s| s == "some-other-station") {
            assert!(
                should_deliver(Some(&by_device), line),
                "device-id match must receive its scoped line"
            );
        }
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

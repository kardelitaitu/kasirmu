//! Direct unit matrix for the pure peer-identity / discover surface in
//! `peer.rs`: `uplink_identity_claims`, `dispatch_uplink`,
//! `is_uplink_line` and `DiscoverMsg` parsing.
//!
//! The socket-driving `handle_peer` phases are covered end to end by
//! `lib_tests.rs`; these tests pin the decision functions those phases
//! delegate to, field by field, so a claim field or a malformed-wire
//! spelling cannot silently change meaning.

use std::sync::{Arc, Mutex};

use super::*;
use crate::kds_sync::merge_refined_subscription;
use crate::replay::ReplayKey;
use crate::{PeerSubscription, UplinkHandler};

const CLAIM_FIELDS: [&str; 5] = [
    "terminal_id",
    "device_id",
    "requester_terminal_id",
    "origin_terminal_id",
    "bumped_by",
];

fn claims(line: &str) -> Result<Vec<String>, ()> {
    uplink_identity_claims(line)
}

fn one_claim(field: &str, value_json: &str) -> String {
    format!(r#"{{"type":"kds.x","{field}":{value_json}}}"#)
}

fn recorder() -> (UplinkHandler, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let handler: UplinkHandler = Arc::new(move |line: String| {
        sink.lock().expect("recorder lock").push(line);
    });
    (handler, seen)
}

/// Dispatch one line and return what the handler actually received.
fn dispatched(subscription: Option<&PeerSubscription>, line: &str) -> Vec<String> {
    let (handler, seen) = recorder();
    dispatch_uplink(&handler, subscription, line, "127.0.0.1:5000");
    seen.lock().expect("recorder lock").clone()
}

fn sub(device_id: Option<&str>, station_ids: &[&str]) -> PeerSubscription {
    PeerSubscription {
        device_id: device_id.map(str::to_string),
        station_ids: station_ids.iter().map(|s| (*s).to_string()).collect(),
    }
}

// ── uplink_identity_claims: the five claim fields ───────────────────

#[test]
fn each_claim_field_alone_claims_its_value() {
    for field in CLAIM_FIELDS {
        assert_eq!(
            claims(&one_claim(field, r#""term-1""#)),
            Ok(vec!["term-1".to_string()]),
            "field {field} must claim its string value"
        );
    }
}

#[test]
fn claims_follow_field_order_not_wire_order() {
    // Wire order is the reverse of IDENTITY_CLAIM_FIELDS; the collected
    // order is the field-table order, which the rejection log prints.
    let line = r#"{"bumped_by":"e","origin_terminal_id":"d","requester_terminal_id":"c","device_id":"b","terminal_id":"a"}"#;
    assert_eq!(
        claims(line),
        Ok(vec![
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
            "d".to_string(),
            "e".to_string()
        ])
    );
}

#[test]
fn absent_null_and_empty_claims_claim_nothing() {
    assert_eq!(claims("{}"), Ok(vec![]));
    assert_eq!(claims(r#"{"type":"table.status"}"#), Ok(vec![]));
    for field in CLAIM_FIELDS {
        assert_eq!(
            claims(&one_claim(field, "null")),
            Ok(vec![]),
            "null {field} claims nothing"
        );
        assert_eq!(
            claims(&one_claim(field, r#""""#)),
            Ok(vec![]),
            "empty {field} claims nothing"
        );
    }
    // Mixed spellings of "no claim" beside one real claim.
    let line = r#"{"terminal_id":null,"device_id":"","bumped_by":"term-1"}"#;
    assert_eq!(claims(line), Ok(vec!["term-1".to_string()]));
}

#[test]
fn non_string_claim_in_any_field_is_malformed() {
    for field in CLAIM_FIELDS {
        for value in ["42", "true", "[]", "{}", r#"["term-1"]"#, "1.5"] {
            assert_eq!(
                claims(&one_claim(field, value)),
                Err(()),
                "non-string {field}={value} must be malformed, not leniently parsed"
            );
        }
    }
    // A malformed claim poisons the line even beside a valid claim:
    // the handler must never see a partially-checked identity set.
    let line = r#"{"terminal_id":"term-1","bumped_by":42}"#;
    assert_eq!(claims(line), Err(()));
}

#[test]
fn non_object_and_unparsable_lines_are_malformed() {
    for line in [
        "",
        "not json",
        "[]",
        r#"[{"terminal_id":"term-1"}]"#,
        "42",
        r#""term-1""#,
        "null",
        "true",
        r#"{"terminal_id":"term-1""#,
        r#"{"terminal_id":"term-1"} trailing"#,
    ] {
        assert_eq!(claims(line), Err(()), "line {line:?} must be malformed");
    }
}

#[test]
fn only_top_level_exactly_named_claims_count() {
    // Surrounding whitespace is fine (callers trim, the parser tolerates).
    assert_eq!(
        claims("  {\"terminal_id\":\"term-1\"}\n"),
        Ok(vec!["term-1".to_string()])
    );
    // Nested or differently-cased spellings assert no top-level identity;
    // downstream handlers read the same top-level fields.
    assert_eq!(claims(r#"{"payload":{"terminal_id":"evil"}}"#), Ok(vec![]));
    assert_eq!(claims(r#"{"Terminal_ID":"evil"}"#), Ok(vec![]));
    assert_eq!(claims(r#"{"terminalId":"evil"}"#), Ok(vec![]));
    // A whitespace-only id is a real (if odd) claim: only the empty
    // string spells "no claim", nothing is trimmed.
    assert_eq!(claims(r#"{"terminal_id":" "}"#), Ok(vec![" ".to_string()]));
    // Duplicate keys: serde_json keeps the last, and that is the claim
    // the handler's own parse would also see.
    assert_eq!(
        claims(r#"{"terminal_id":"first","terminal_id":"second"}"#),
        Ok(vec!["second".to_string()])
    );
}

// ── uplink_identity_claims: CRDT batch items ────────────────────────

#[test]
fn batch_item_origins_claim_alongside_top_level() {
    let line = r#"{"origin_terminal_id":"term-1","batch":[{"origin_terminal_id":"term-1"},{"origin_terminal_id":"term-2"}]}"#;
    assert_eq!(
        claims(line),
        Ok(vec![
            "term-1".to_string(),
            "term-1".to_string(),
            "term-2".to_string()
        ])
    );
    // Absent / null / empty item origins claim nothing.
    let line = r#"{"batch":[{},{"origin_terminal_id":null},{"origin_terminal_id":""}]}"#;
    assert_eq!(claims(line), Ok(vec![]));
    assert_eq!(claims(r#"{"batch":[]}"#), Ok(vec![]));
}

#[test]
fn batch_non_array_and_non_object_items_claim_nothing() {
    // `batch` is a Vec on the CRDT wire type, so a non-array batch is
    // rejected by the handler's own parse; the identity gate simply
    // finds no item claims in it rather than inventing one.
    for batch in [
        r#"{"origin_terminal_id":"evil"}"#,
        r#""evil""#,
        "42",
        "null",
        "true",
    ] {
        let line = format!(r#"{{"batch":{batch}}}"#);
        assert_eq!(claims(&line), Ok(vec![]), "batch={batch}");
    }
    // Non-object items carry no origin; object items still count.
    let line = r#"{"batch":[42,"x",null,[],{"origin_terminal_id":"term-1"}]}"#;
    assert_eq!(claims(line), Ok(vec!["term-1".to_string()]));
    // Only `origin_terminal_id` is read inside items: other claim-field
    // spellings there are payload, not identity.
    let line = r#"{"batch":[{"terminal_id":"evil","device_id":"evil","bumped_by":"evil"}]}"#;
    assert_eq!(claims(line), Ok(vec![]));
}

#[test]
fn batch_item_non_string_origin_is_malformed() {
    for value in ["42", "true", "[]", "{}"] {
        let line = format!(r#"{{"batch":[{{"origin_terminal_id":{value}}}]}}"#);
        assert_eq!(claims(&line), Err(()), "item origin {value}");
    }
    // Even when the top-level claim is valid.
    let line = r#"{"origin_terminal_id":"term-1","batch":[{"origin_terminal_id":42}]}"#;
    assert_eq!(claims(line), Err(()));
}

// ── dispatch_uplink: bound identity ─────────────────────────────────

#[test]
fn bound_peer_may_claim_its_own_id_in_any_field() {
    let bound = sub(Some("term-1"), &[]);
    for field in CLAIM_FIELDS {
        let line = one_claim(field, r#""term-1""#);
        assert_eq!(
            dispatched(Some(&bound), &line),
            vec![line.clone()],
            "own id via {field} must flow verbatim"
        );
    }
    // Repeated own-id claims and identity-less lines flow too.
    let line = r#"{"terminal_id":"term-1","bumped_by":"term-1"}"#;
    assert_eq!(dispatched(Some(&bound), line), vec![line.to_string()]);
    let line = r#"{"type":"kds.order_placed"}"#;
    assert_eq!(dispatched(Some(&bound), line), vec![line.to_string()]);
}

#[test]
fn bound_peer_claiming_another_id_in_any_field_is_rejected() {
    let bound = sub(Some("term-1"), &[]);
    for field in CLAIM_FIELDS {
        let line = one_claim(field, r#""term-2""#);
        assert!(
            dispatched(Some(&bound), &line).is_empty(),
            "another id via {field} must be rejected"
        );
    }
    // One foreign claim among own-id claims rejects the whole line.
    let line = r#"{"terminal_id":"term-1","bumped_by":"term-2"}"#;
    assert_eq!(
        dispatched(Some(&bound), line),
        [] as [std::string::String; 0]
    );
    // Case differs = different terminal; ids are not normalised.
    let line = r#"{"terminal_id":"TERM-1"}"#;
    assert_eq!(
        dispatched(Some(&bound), line),
        [] as [std::string::String; 0]
    );
}

#[test]
fn bound_peer_cannot_smuggle_foreign_batch_items() {
    let bound = sub(Some("term-1"), &[]);
    let own = r#"{"origin_terminal_id":"term-1","batch":[{"origin_terminal_id":"term-1"}]}"#;
    assert_eq!(dispatched(Some(&bound), own), vec![own.to_string()]);
    let smuggled = r#"{"origin_terminal_id":"term-1","batch":[{"origin_terminal_id":"term-2"}]}"#;
    assert_eq!(
        dispatched(Some(&bound), smuggled),
        [] as [std::string::String; 0]
    );
    // No top-level claim does not hide a foreign item claim.
    let bare_batch = r#"{"batch":[{"origin_terminal_id":"term-2"}]}"#;
    assert_eq!(
        dispatched(Some(&bound), bare_batch),
        [] as [std::string::String; 0]
    );
}

// ── dispatch_uplink: unbound identity (fail closed) ─────────────────

#[test]
fn unbound_peer_may_make_no_identity_claim() {
    // Three spellings of unbound: no subscription, a subscription with
    // no device id, and one whose device id is the empty string (the
    // empty claim spelling applied to the binding itself).
    let no_device = sub(None, &["grill"]);
    let empty_device = sub(Some(""), &[]);
    for subscription in [None, Some(&no_device), Some(&empty_device)] {
        for field in CLAIM_FIELDS {
            let line = one_claim(field, r#""term-1""#);
            assert!(
                dispatched(subscription, &line).is_empty(),
                "unbound claim via {field} must be rejected"
            );
        }
        let batch = r#"{"batch":[{"origin_terminal_id":"term-1"}]}"#;
        assert_eq!(
            dispatched(subscription, batch),
            [] as [std::string::String; 0]
        );
        // Identity-less, null-claim and empty-claim lines still flow:
        // within the trusted shop they assert no one's identity.
        for line in [
            r#"{"type":"kds.order_placed"}"#,
            r#"{"terminal_id":null}"#,
            r#"{"terminal_id":""}"#,
            r#"{"batch":[{"origin_terminal_id":""}]}"#,
        ] {
            assert_eq!(
                dispatched(subscription, line),
                vec![line.to_string()],
                "identity-less line {line} must flow unbound"
            );
        }
    }
}

#[test]
fn whitespace_bound_id_is_a_real_binding() {
    // Nothing trims ids: a peer bound to " " may claim " " and no
    // other id, while an empty claim still asserts nothing.
    let bound = sub(Some(" "), &[]);
    let own = r#"{"terminal_id":" "}"#;
    assert_eq!(dispatched(Some(&bound), own), vec![own.to_string()]);
    let empty = r#"{"terminal_id":""}"#;
    assert_eq!(dispatched(Some(&bound), empty), vec![empty.to_string()]);
    let other = r#"{"terminal_id":"term-1"}"#;
    assert_eq!(
        dispatched(Some(&bound), other),
        [] as [std::string::String; 0]
    );
}

#[test]
fn malformed_uplink_never_reaches_handler() {
    let bound = sub(Some("term-1"), &[]);
    for line in [
        "not json",
        "[]",
        r#"{"terminal_id":"term-1","bumped_by":42}"#,
        r#"{"batch":[{"origin_terminal_id":42}]}"#,
    ] {
        assert!(
            dispatched(Some(&bound), line).is_empty(),
            "malformed {line:?} must be dropped"
        );
        assert_eq!(dispatched(None, line), [] as [std::string::String; 0]);
    }
}

// ── is_uplink_line ──────────────────────────────────────────────────

#[test]
fn uplink_prefixes_are_recognised_exactly() {
    for line in [
        r#"{"type":"kds.order_placed"}"#,
        r#"{"type":"table.lock_acquired"}"#,
        r#"{"type":"crdt.delta_broadcast"}"#,
        // The bare prefix alone already routes to dispatch, where the
        // identity gate then rejects it as malformed JSON.
        r#"{"type":"kds."#,
        r#"{"type":"table."#,
        r#"{"type":"crdt."#,
    ] {
        assert!(is_uplink_line(line), "{line} must be an uplink line");
    }
}

#[test]
fn non_uplink_spellings_are_not_uplink_lines() {
    // Callers trim before asking, so leading whitespace is not this
    // function's concern; key order and spacing are the wire contract
    // every in-tree sender produces via serde field order.
    for line in [
        "",
        r#"{"op":"discover"}"#,
        r#" {"type":"kds.order_placed"}"#,
        r#"{"type": "kds.order_placed"}"#,
        r#"{"x":1,"type":"kds.order_placed"}"#,
        r#"{"type":"KDS.order_placed"}"#,
        r#"{"type":"kds"}"#,
        r#"{"type":"kdsx.order"}"#,
        r#"{"type":"other.event"}"#,
        r#"{"type":"table"}"#,
        r#"{"type":"crdt"}"#,
        r#"{"type":"kd"#,
    ] {
        assert!(!is_uplink_line(line), "{line:?} must not be an uplink line");
    }
}

// ── DiscoverMsg parsing ─────────────────────────────────────────────

fn discover(line: &str) -> Result<DiscoverMsg, serde_json::Error> {
    serde_json::from_str(line)
}

#[test]
fn legacy_discover_defaults_everything() {
    let msg = discover(r#"{"op":"discover"}"#).expect("legacy discover parses");
    assert_eq!(msg.op, "discover");
    assert!(!msg.want_queue);
    assert!(!msg.want_tables);
    assert_eq!(msg.station_ids, [] as [std::string::String; 0]);
    assert_eq!(msg.device_id, None);
}

#[test]
fn full_discover_parses_every_field_any_key_order() {
    let msg = discover(
        r#"{"device_id":"term-1","station_ids":["grill","fryer"],"want_tables":true,"want_queue":true,"op":"discover","future_field":{"x":1}}"#,
    )
    .expect("full discover parses, unknown fields ignored");
    assert_eq!(msg.op, "discover");
    assert!(msg.want_queue);
    assert!(msg.want_tables);
    assert_eq!(
        msg.station_ids,
        vec!["grill".to_string(), "fryer".to_string()]
    );
    assert_eq!(msg.device_id.as_deref(), Some("term-1"));
    // Explicit null device id is the absent spelling.
    let msg = discover(r#"{"op":"discover","device_id":null}"#).expect("null device parses");
    assert_eq!(msg.device_id, None);
    // Empty station list and empty device id parse as given; what they
    // mean is decided when the subscription is built (below).
    let msg = discover(r#"{"op":"discover","station_ids":[],"device_id":""}"#)
        .expect("empty fields parse");
    assert_eq!(msg.station_ids, [] as [std::string::String; 0]);
    assert_eq!(msg.device_id.as_deref(), Some(""));
}

#[test]
fn discover_with_other_op_parses_but_is_not_discovery() {
    // The caller compares `op == "discover"`; other ops must parse far
    // enough to fall through to the uplink check, not error the peer.
    for op in ["hello", "Discover", "DISCOVER", "", "discover "] {
        let line = format!(r#"{{"op":"{op}"}}"#);
        let msg = discover(&line).expect("other op parses");
        assert_ne!(msg.op, "discover");
    }
}

#[test]
fn malformed_discover_field_types_are_rejected() {
    for line in [
        r#"{}"#, // op missing
        r#"{"op":42}"#,
        r#"{"op":null}"#,
        r#"{"op":"discover","want_queue":"yes"}"#,
        r#"{"op":"discover","want_queue":1}"#,
        r#"{"op":"discover","want_queue":null}"#,
        r#"{"op":"discover","want_tables":"true"}"#,
        r#"{"op":"discover","want_tables":null}"#,
        r#"{"op":"discover","station_ids":"grill"}"#,
        r#"{"op":"discover","station_ids":[42]}"#,
        r#"{"op":"discover","station_ids":[null]}"#,
        r#"{"op":"discover","station_ids":null}"#,
        r#"{"op":"discover","device_id":42}"#,
        r#"{"op":"discover","device_id":true}"#,
        r#"{"op":"discover","device_id":[]}"#,
        r#"{"op":"discover","device_id":{}}"#,
        "not json",
        "[]",
    ] {
        assert!(discover(line).is_err(), "discover {line} must be rejected");
    }
}

// ── Empty device_id: subscription / replay identity ─────────────────

#[test]
fn empty_discover_device_id_binds_no_identity() {
    // Regression: an empty `device_id` is the no-claim spelling
    // everywhere else in this module (empty claims claim nothing, an
    // empty binding is unbound in dispatch), so building a
    // subscription from it must not manufacture a shared identity:
    // a bare empty-id discover is a legacy discover (no
    // subscription), and its replay queue keys by address, not by a
    // `Device("")` queue every empty-id peer would drain and fill.
    let bare = subscription_from_discover(vec![], Some(String::default()));
    assert!(bare.is_none(), "empty device id alone is no signal");

    let scoped = subscription_from_discover(vec!["grill".to_string()], Some(String::default()))
        .expect("station scope still subscribes");
    assert_eq!(scoped.device_id, None);
    assert_eq!(scoped.station_ids, vec!["grill".to_string()]);
    assert_eq!(
        ReplayKey::from_subscription(Some(&scoped), "127.0.0.1:5000"),
        ReplayKey::Addr("127.0.0.1:5000".to_string())
    );
    // Two empty-id peers at different addresses share no replay queue.
    assert_ne!(
        ReplayKey::from_subscription(bare.as_ref(), "127.0.0.1:5000"),
        ReplayKey::from_subscription(bare.as_ref(), "127.0.0.1:5001")
    );
}

#[test]
fn empty_discover_device_id_does_not_erase_bound_identity() {
    // A refinement discover restating no identity (empty spelling)
    // must not erase the identity an earlier hello/discover bound,
    // matching merge_refined_subscription's no-erase rule for an
    // omitted device_id.
    let existing = sub(Some("term-1"), &["grill"]);
    let refinement = subscription_from_discover(vec!["grill".to_string()], Some(String::default()));
    let merged =
        merge_refined_subscription(Some(existing), refinement).expect("merged subscription");
    assert_eq!(merged.device_id.as_deref(), Some("term-1"));

    let existing = sub(Some("term-1"), &["grill"]);
    let merged = merge_refined_subscription(
        Some(existing),
        subscription_from_discover(vec![], Some(String::default())),
    )
    .expect("merged subscription");
    assert_eq!(merged.device_id.as_deref(), Some("term-1"));
    assert_eq!(merged.station_ids, vec!["grill".to_string()]);
}

#[test]
fn non_empty_discover_device_id_binds_and_keys_replay() {
    let expo = subscription_from_discover(vec![], Some("term-1".to_string()))
        .expect("device id alone subscribes");
    assert_eq!(expo.device_id.as_deref(), Some("term-1"));
    assert_eq!(
        ReplayKey::from_subscription(Some(&expo), "127.0.0.1:5000"),
        ReplayKey::Device("term-1".to_string())
    );
    // Whitespace-only is no identity: device ids are producer-minted
    // and matched verbatim, so a blank/padded spelling is dropped
    // like the empty string, never trimmed into a binding.
    assert!(subscription_from_discover(vec![], Some(" ".to_string())).is_none());
    assert!(subscription_from_discover(vec![], Some(" term-1 ".to_string())).is_none());
    // No fields at all stays the legacy no-subscription discover.
    assert!(subscription_from_discover(vec![], None).is_none());
    let scoped = subscription_from_discover(vec!["grill".to_string()], None)
        .expect("station scope alone subscribes");
    assert_eq!(scoped.device_id, None);
}

#[test]
fn uplink_rate_limiter_allows_burst_then_refills() {
    let t0 = std::time::Instant::now();
    let mut limiter = UplinkRateLimiter::new(t0);
    for i in 0..120 {
        assert!(limiter.allow_at(t0), "burst line {i} must pass");
    }
    assert!(!limiter.allow_at(t0), "line past the burst must drop");
    // 1s later exactly the sustained refill is available, no more.
    let t1 = t0 + std::time::Duration::from_secs(1);
    for i in 0..20 {
        assert!(limiter.allow_at(t1), "refilled line {i} must pass");
    }
    assert!(!limiter.allow_at(t1), "refill must not exceed the rate");
    // The refill rate is exact, not approximate: two seconds after a
    // full drain exactly 40 lines pass. A 20.5/s rate would pass the
    // one-second checks above (the half token never spends alone)
    // and only show here, where the fractions sum to a whole line.
    let mut limiter = UplinkRateLimiter::new(t0);
    for _ in 0..120 {
        assert!(limiter.allow_at(t0));
    }
    let t_2s = t0 + std::time::Duration::from_secs(2);
    for i in 0..40 {
        assert!(
            limiter.allow_at(t_2s),
            "two-second refill line {i} must pass"
        );
    }
    assert!(!limiter.allow_at(t_2s), "refill must be exactly 20/s");
    // Idle time cannot bank more than one burst.
    let t2 = t1 + std::time::Duration::from_secs(3600);
    let mut allowed = 0;
    while limiter.allow_at(t2) {
        allowed += 1;
    }
    assert_eq!(allowed, 120, "tokens must cap at the burst size");
}

#[test]
fn oversized_discover_identity_fields_are_not_bound() {
    // device_id is cloned into replay-queue keys (one clone per buffered
    // event in the eviction index) and logged; station_ids are retained
    // for the connection's life. A 64 KiB discover line must not turn
    // into a 64 KiB identity multiplied across the replay buffer.
    let huge_id = "d".repeat(4096);
    let sub = subscription_from_discover(vec![], Some(huge_id));
    assert!(
        sub.is_none() || sub.unwrap().device_id.is_none(),
        "an oversized device_id must not bind an identity"
    );
    let many_stations: Vec<String> = (0..500).map(|i| format!("station-{i}")).collect();
    let sub =
        subscription_from_discover(many_stations, Some("tablet-1".into())).expect("subscription");
    assert!(
        sub.station_ids.len() <= 64,
        "station_ids retained {} entries",
        sub.station_ids.len()
    );
    assert_eq!(sub.device_id.as_deref(), Some("tablet-1"));
}

#[test]
fn uplink_rate_limiter_counts_only_dropped_lines() {
    // The phase-3 warning cadence keys off `dropped` (first drop, then
    // every thousandth), so the counter must move exactly once per
    // refused line and never for an admitted one.
    let t0 = std::time::Instant::now();
    let mut limiter = UplinkRateLimiter::new(t0);
    assert_eq!(limiter.dropped, 0);
    for _ in 0..120 {
        assert!(limiter.allow_at(t0));
    }
    assert_eq!(limiter.dropped, 0, "admitted lines are not drops");
    for expected in 1..=3 {
        assert!(!limiter.allow_at(t0));
        assert_eq!(limiter.dropped, expected);
    }
    // A refill admits again without touching the drop count, and the
    // next refusal resumes counting from where it left off.
    let t1 = t0 + std::time::Duration::from_secs(1);
    assert!(limiter.allow_at(t1));
    assert_eq!(limiter.dropped, 3);
    for _ in 0..19 {
        assert!(limiter.allow_at(t1));
    }
    assert!(!limiter.allow_at(t1));
    assert_eq!(limiter.dropped, 4);
}

#[test]
fn discover_identity_length_caps_are_inclusive() {
    // The caps refuse oversized identity fields; an id exactly at the
    // cap is a legitimate (if long) identity and must still bind, and
    // one byte past it must not. Pinning only "huge is refused" would
    // let an off-by-one shrink the accepted set unnoticed.
    let at_cap = "d".repeat(MAX_DEVICE_ID_LEN);
    let sub = subscription_from_discover(vec![], Some(at_cap.clone()))
        .expect("device id exactly at the cap binds");
    assert_eq!(sub.device_id.as_deref(), Some(at_cap.as_str()));
    let past_cap = "d".repeat(MAX_DEVICE_ID_LEN + 1);
    assert!(
        subscription_from_discover(vec![], Some(past_cap)).is_none(),
        "device id one byte past the cap binds nothing"
    );

    let station_at_cap = "s".repeat(MAX_STATION_ID_LEN);
    let station_past_cap = "s".repeat(MAX_STATION_ID_LEN + 1);
    let sub = subscription_from_discover(
        vec![
            station_past_cap,
            station_at_cap.clone(),
            "grill".to_string(),
        ],
        None,
    )
    .expect("in-cap stations still subscribe");
    assert_eq!(
        sub.station_ids,
        vec![station_at_cap, "grill".to_string()],
        "only the past-cap station entry is dropped, order kept"
    );
}

#[test]
fn discover_station_cap_keeps_the_first_entries_in_order() {
    // Exactly at the cap every station is retained; one past it, the
    // retained set is the first entries in wire order, not an
    // arbitrary subset.
    let stations: Vec<String> = (0..MAX_STATION_IDS)
        .map(|i| format!("station-{i:02}"))
        .collect();
    let sub = subscription_from_discover(stations.clone(), None).expect("subscription");
    assert_eq!(sub.station_ids, stations, "a full-cap list is kept whole");

    let mut over = stations.clone();
    over.push("station-overflow".to_string());
    let sub = subscription_from_discover(over, None).expect("subscription");
    assert_eq!(
        sub.station_ids, stations,
        "the entry past the cap is the one dropped"
    );

    // Dropped entries do not consume cap slots: empty and oversized
    // spellings ahead of a full valid list leave every valid station
    // bound (filter first, then take — the client twin in
    // build_discover_str is pinned the same way). Taking the cap
    // first would silently unbind the last valid stations.
    let mut junk_first = vec![String::default(), "s".repeat(MAX_STATION_ID_LEN + 1)];
    junk_first.extend(stations.iter().cloned());
    let sub = subscription_from_discover(junk_first, None).expect("subscription");
    assert_eq!(
        sub.station_ids, stations,
        "junk entries ahead of the cap must not displace valid stations"
    );
}

#[test]
fn fuzz_discover_seam_matches_phase_one_refusals() {
    // The fuzz seam must answer exactly as phase 1 does: a discover
    // line yields its opt-ins and normalised subscription, and every
    // other spelling is "not a discover line".
    let (want_queue, want_tables, subscription) = fuzz_parse_discover_msg(
        r#"{"op":"discover","want_queue":true,"want_tables":true,"station_ids":["grill"],"device_id":"tablet-1"}"#,
    )
    .expect("a full discover line parses");
    assert!(want_queue);
    assert!(want_tables);
    let subscription = subscription.expect("station + device bind a subscription");
    assert_eq!(subscription.device_id.as_deref(), Some("tablet-1"));
    assert_eq!(subscription.station_ids, vec!["grill".to_string()]);

    // The two opt-ins are distinct fields, not a pair that can be
    // transposed: asymmetric spellings must come back as sent.
    let (want_queue, want_tables, _) =
        fuzz_parse_discover_msg(r#"{"op":"discover","want_queue":true,"want_tables":false}"#)
            .expect("queue-only discover parses");
    assert!(want_queue, "want_queue must read the want_queue field");
    assert!(!want_tables, "want_tables must read the want_tables field");
    let (want_queue, want_tables, _) =
        fuzz_parse_discover_msg(r#"{"op":"discover","want_queue":false,"want_tables":true}"#)
            .expect("tables-only discover parses");
    assert!(!want_queue, "want_queue must read the want_queue field");
    assert!(want_tables, "want_tables must read the want_tables field");

    let (want_queue, want_tables, subscription) =
        fuzz_parse_discover_msg(r#"{"op":"discover"}"#).expect("legacy discover parses");
    assert!(!want_queue);
    assert!(!want_tables);
    assert!(subscription.is_none(), "legacy discover binds nothing");

    for refused in [
        r#"{"op":"hello"}"#,
        r#"{"op":"discover","want_queue":"yes"}"#,
        r#"{"op":"discover","station_ids":"grill"}"#,
        r#"{"op":"discover","device_id":42}"#,
        "[]",
        "not json",
        "",
    ] {
        assert!(
            fuzz_parse_discover_msg(refused).is_none(),
            "{refused:?} must read as not-a-discover-line"
        );
    }

    // Normalisation rides along: an oversized device_id binds no
    // identity, and an empty one leaves the station scope standing.
    let huge = format!(r#"{{"op":"discover","device_id":"{}"}}"#, "d".repeat(4096));
    let (_, _, subscription) = fuzz_parse_discover_msg(&huge).expect("discover parses");
    assert!(subscription.is_none(), "oversized device_id binds nothing");
    let (_, _, subscription) =
        fuzz_parse_discover_msg(r#"{"op":"discover","station_ids":["bar"],"device_id":""}"#)
            .expect("discover parses");
    let subscription = subscription.expect("station scope survives empty device_id");
    assert_eq!(subscription.device_id, None);
    assert_eq!(subscription.station_ids, vec!["bar".to_string()]);
}

// ── handle_peer phase arms (socket-driving) ─────────────────────────
//
// The decision functions above are pinned field by field; these pin
// the phase arms in `handle_peer_with_auth` that only a real socket
// reaches: a replay flush that fails mid-queue, phase-1/phase-3
// read errors, and the phase-0 selector deadline.

/// Spawn one plain (no-PSK, no-discovery) peer task seeded with
/// `seed` under its legacy `Addr` replay key, retaining the buffer so
/// the test can inspect what a failed flush re-buffered.
async fn spawn_plain_phase_peer(
    handler: Option<UplinkHandler>,
    seed: Vec<String>,
) -> (
    tokio::task::JoinHandle<()>,
    tokio::net::TcpStream,
    OfflineReplayBuffer,
    tokio::sync::broadcast::Sender<String>,
) {
    // Wide ring: the send-timeout test paces hundreds of lines
    // into a non-reading peer, and a narrow ring would lag-close
    // the peer before its send deadline — the behaviour under
    // test — could fire. Lag closure has its own test with its
    // own narrow channel.
    let (tx, rx) = tokio::sync::broadcast::channel(1024);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    for event in seed {
        buffer
            .push(
                &ReplayKey::Addr("phase-peer".to_string()),
                "phase-peer",
                event,
            )
            .await;
    }
    let server_buffer = buffer.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "phase-peer".into(),
            rx,
            server_buffer,
            None,
            None,
            None,
            None,
            None,
            handler,
        )
        .await;
    });
    let client = tokio::net::TcpStream::connect(addr).await.unwrap();
    (server, client, buffer, tx)
}

/// A replay flush that fails part-way must lose nothing: the failed
/// line and every line still queued behind it go back under the key
/// they were drained from, in order, so the next reconnect replays
/// exactly the undelivered suffix. The peer here never reads, so the
/// flush fills the socket buffers and the per-write deadline
/// (`PEER_SEND_TIMEOUT`) is what fails it — the same arm a peer that
/// stops reading mid-replay hits in production.
#[tokio::test]
async fn peer_phase_replay_flush_failure_rebuffers_failed_and_remaining_in_order() {
    // ~11 MiB of replay in deliverable lines (each under the plain
    // cap): far past loopback socket buffers, so the flush cannot
    // complete into a peer that never reads.
    let events: Vec<String> = (0..180)
        .map(|i| format!("event-{i:04}-{}", "x".repeat(65_000)))
        .collect();
    let (server, mut client, buffer, _tx) = spawn_plain_phase_peer(None, events.clone()).await;

    // The write deadline is 8s; allow generous headroom for a loaded
    // host, but a flush that somehow delivered everything would park
    // in phase 3 forever and must fail here, not pass vacuously.
    tokio::time::timeout(std::time::Duration::from_secs(60), server)
        .await
        .expect("peer task must end after the failed replay flush")
        .unwrap();

    // Everything the kernel accepted is still readable up to the FIN.
    // Complete lines received are exactly the events whose write
    // succeeded; the failed event may be partially present after the
    // last newline, but it was not delivered whole.
    let mut received = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
        .await
        .unwrap();
    let complete = received.iter().filter(|&&b| b == b'\n').count();
    assert!(
        complete < events.len(),
        "flush must have failed mid-queue, not delivered all {} events",
        events.len()
    );

    let rebuffered = buffer
        .drain(&ReplayKey::Addr("phase-peer".to_string()))
        .await
        .events;
    assert_eq!(
        rebuffered,
        events[complete..],
        "failed line plus every queued line behind it must be re-buffered in order"
    );
}

/// Phase 3 ignores a non-uplink line without dropping the peer, but
/// a line past the plain cap is a read error: framing is unknown
/// from there, so the peer is dropped instead of streamed to.
#[tokio::test]
async fn peer_phase3_oversized_line_drops_peer_after_ignoring_non_uplink() {
    let (handler, seen) = recorder();
    let (server, mut client, _buffer, _tx) =
        spawn_plain_phase_peer(Some(handler), Vec::new()).await;

    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"not an uplink\n{\"type\":\"kds.order_placed\"}\n",
    )
    .await
    .unwrap();
    // The valid uplink proves the garbage line neither dispatched
    // nor disconnected the peer.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if seen.lock().expect("recorder lock").len() == 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "uplink after a non-uplink line must still dispatch"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        seen.lock().expect("recorder lock")[0],
        "{\"type\":\"kds.order_placed\"}"
    );

    // One line past PLAIN_MAX_LINE (65535): the capped reader errors
    // and the peer task must end, closing the socket.
    let oversized = vec![b'a'; 70_000];
    let _ = tokio::io::AsyncWriteExt::write_all(&mut client, &oversized).await;
    let _ = tokio::io::AsyncWriteExt::write_all(&mut client, b"\n").await;
    let mut received = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received),
    )
    .await
    .expect("oversized phase-3 line must drop the peer (EOF or reset)");
    // The server closes with part of the oversized line still unread
    // in its receive buffer, so the close may surface as a reset
    // rather than a clean EOF; either proves the drop.
    match read {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(e) => panic!("unexpected read error after drop: {e}"),
    }
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end after the read error")
        .unwrap();
    assert_eq!(
        seen.lock().expect("recorder lock").len(),
        1,
        "the oversized line must never reach the handler"
    );
}

/// Phase 0 deadline: a peer that connects to a PSK-configured
/// forwarder and never sends the selector byte is dropped when the
/// handshake timeout fires, receiving nothing — the slowloris arm
/// the pre-auth handshake budget exists for. This crate does not
/// enable tokio's test-util feature, so the 5s deadline runs in
/// real time.
#[tokio::test]
async fn peer_phase0_silent_selector_times_out_and_drops_peer() {
    let (_tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "silent-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            None,
            false,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    // Send nothing: the selector read must time out and end the task.
    tokio::time::timeout(std::time::Duration::from_secs(20), server)
        .await
        .expect("silent peer must be dropped at the handshake deadline")
        .unwrap();
    let mut received = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
        .await
        .unwrap();
    assert!(received.is_empty(), "silent peer must receive nothing");
}

/// Noise phase 1: a first frame whose header claims a length past
/// the frame cap is a read error, not "no discovery request" — the
/// peer is dropped rather than streamed to with unknown framing,
/// and receives no discovery response or event frame.
#[tokio::test]
async fn peer_phase1_noise_oversized_first_frame_drops_peer() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "noise-phase-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            Some(Arc::new(
                "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
            )),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();
    let (_transport, _remote) = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "s3cret",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();

    // Header only: the capped reader refuses on length alone,
    // before any payload is buffered.
    let oversized = ((NOISE_MAX_FRAME + 1) as u32).to_be_bytes();
    tokio::io::AsyncWriteExt::write_all(&mut client, &oversized)
        .await
        .unwrap();
    let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());

    let mut received = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received),
    )
    .await
    .expect("oversized first frame must drop the peer (EOF or reset)");
    match read {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(e) => panic!("unexpected read error after drop: {e}"),
    }
    assert!(
        received.is_empty(),
        "dropped peer must receive no discovery response or event frame"
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end after the discovery read error")
        .unwrap();
}

/// Phase 1 noise AEAD failure: a first frame that does not decrypt
/// (garbage, empty, or a replay from another session) is tampering
/// or desync, not "no discovery request" — the peer is dropped
/// rather than streamed to, exactly as a phase-3 decrypt failure
/// and an oversized first frame already are. Streaming on would
/// hand the full broadcast (and any address-keyed replay) to a
/// session whose first transport frame never authenticated.
#[tokio::test]
async fn peer_phase1_noise_undecryptable_first_frame_drops_peer() {
    for garbage in [vec![0u8; 32], Vec::new()] {
        let (tx, rx) = tokio::sync::broadcast::channel(16);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            handle_peer_with_auth(
                stream,
                "noise-garbage-peer".into(),
                rx,
                OfflineReplayBuffer::new(),
                Some(Arc::new("s3cret".to_string())),
                Some(Arc::new(v2_cfg)),
                true,
                Some(Arc::new(
                    "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
                )),
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .await;
        });
        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let secret = PskV2Config::fresh_static_secret_hex().unwrap();
        let (_transport, _remote) = noise_handshake_initiator_v2_passphrase(
            &mut client,
            "s3cret",
            &secret,
            &mut crate::noise::V2InitiatorCache::default(),
        )
        .await
        .unwrap();

        // A framed payload that is not a valid transport message
        // under this session's keys (the empty frame is the same
        // refusal phase 3 already makes).
        write_frame(&mut client, &garbage).await.unwrap();
        let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());

        let mut received = Vec::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received),
        )
        .await
        .expect("undecryptable first frame must drop the peer (EOF or reset)");
        match read {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            Err(e) => panic!("unexpected read error after drop: {e}"),
        }
        assert!(
            received.is_empty(),
            "dropped peer must receive no discovery response or event frame"
        );
        tokio::time::timeout(std::time::Duration::from_secs(10), server)
            .await
            .expect("peer task must end after the undecryptable first frame")
            .unwrap();
    }
}

/// Phase 1 noise discovery write failure: a discovery response too
/// large for one Noise frame (>64 KiB once the queue/table snapshot
/// is injected) cannot be encrypted or framed. That is a failed
/// discovery answer, not "no discovery request": the peer must be
/// dropped — exactly as the plain branch drops a peer whose
/// discovery write fails or times out — instead of falling through
/// to replay and the broadcast stream, where the client (still
/// waiting for its discovery response) would read event frames as
/// the answer and the subscription bound from the discover line
/// would stay registered for a session that never enrolled.
#[tokio::test]
async fn peer_phase1_noise_oversized_discovery_response_drops_peer() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
    // Past NOISE_MAX_FRAME: no single transport frame can carry it.
    let payload = format!(
        "{{\"store_id\":\"s1\",\"pad\":\"{}\"}}",
        "x".repeat(NOISE_MAX_FRAME)
    );
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "noise-oversized-discovery-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            Some(Arc::new(payload)),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();
    let (mut transport, _remote) = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "s3cret",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();

    let discover = br#"{"op":"discover","device_id":"kds-oversized"}"#;
    let mut out = vec![0u8; discover.len() + 32];
    let n = transport.write_message(discover, &mut out).unwrap();
    write_frame(&mut client, &out[..n]).await.unwrap();
    let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());

    let mut received = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received),
    )
    .await
    .expect("failed discovery answer must drop the peer (EOF or reset), not stream to it");
    match read {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(e) => panic!("unexpected read error after drop: {e}"),
    }
    assert!(
        received.is_empty(),
        "dropped peer must receive no discovery response or event frame"
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end after the failed discovery answer")
        .unwrap();
}

/// Spawn one plain peer task with a discovery payload configured, so
/// phase 1 runs; returns the task, the client socket and the
/// broadcast sender feeding phase 3.
async fn spawn_plain_discovery_peer() -> (
    tokio::task::JoinHandle<()>,
    tokio::net::TcpStream,
    tokio::sync::broadcast::Sender<String>,
) {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "discovery-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            None,
            Some(Arc::new(
                "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
            )),
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let client = tokio::net::TcpStream::connect(addr).await.unwrap();
    (server, client, tx)
}

/// Phase 0 read error: a peer that connects to a PSK-configured
/// forwarder and hangs up before sending the selector byte ends the
/// peer task at once — it must not sit in the handshake budget until
/// the 5s deadline, and nothing is ever written to it.
#[tokio::test]
async fn peer_phase0_selector_eof_drops_peer_promptly() {
    let (_tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "eof-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            None,
            false,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let started = std::time::Instant::now();
    drop(client);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end when the selector read hits EOF")
        .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "EOF must end the task promptly, not at the 5s handshake deadline (took {:?})",
        started.elapsed()
    );
}

/// Phase 3 shutdown: when the forwarder's broadcast channel closes,
/// the peer task ends instead of parking on the heartbeat — in both
/// the uplink and the no-uplink loop, so a stopping forwarder does
/// not leak one task (and connection slot) per connected peer.
#[tokio::test]
async fn peer_phase3_broadcast_close_ends_peer_task_in_both_loops() {
    let (handler, _seen) = recorder();
    for handler in [None, Some(handler)] {
        let (server, _client, _buffer, tx) = spawn_plain_phase_peer(handler, Vec::new()).await;
        drop(tx);
        tokio::time::timeout(std::time::Duration::from_secs(10), server)
            .await
            .expect("broadcast close must end the peer task")
            .unwrap();
    }
}

/// Phase 1 plain EOF: a peer that half-closes without sending a
/// discovery request is not dropped — clean EOF before discovery
/// means "no request", and the peer still receives the event
/// stream (no discovery response precedes it).
#[tokio::test]
async fn peer_phase1_plain_discovery_eof_still_streams_broadcast() {
    let (server, mut client, tx) = spawn_plain_discovery_peer().await;
    tokio::io::AsyncWriteExt::shutdown(&mut client)
        .await
        .unwrap();
    let _ = tx.send("{\"event\":\"after-eof\"}".into());

    let mut reader = tokio::io::BufReader::new(&mut client);
    let mut line = String::default();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
    )
    .await
    .expect("broadcast must reach a peer that EOFed before discovery")
    .unwrap();
    assert_eq!(
        line.trim(),
        "{\"event\":\"after-eof\"}",
        "first line must be the broadcast, with no discovery response before it"
    );
    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end on broadcast close")
        .unwrap();
}

/// Phase 2 replay order across both queues: one reconnecting peer
/// claims its address queue AND its device queue, and the two can
/// hold interleaved slices of one event stream (a session that bound
/// no device_id buffers under the address; the next, bound, buffers
/// under the device). Draining address-then-device delivered that
/// stream out of order -- a table lock released in the address queue
/// could replay before the acquire in the device queue, resurrecting
/// a phantom lock. The merged replay must follow global insertion
/// order, which the buffer's `seq` already records.
#[tokio::test]
async fn peer_phase2_replay_merges_addr_and_device_queues_in_insertion_order() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    let device = ReplayKey::Device("term-1".to_string());
    let address = ReplayKey::Addr("order-peer".to_string());
    buffer.push(&device, "order-peer", "event-1".into()).await;
    buffer.push(&address, "order-peer", "event-2".into()).await;
    buffer.push(&device, "order-peer", "event-3".into()).await;
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "order-peer".into(),
            rx,
            buffer,
            None,
            Some(Arc::new(
                "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
            )),
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"device_id\":\"term-1\"}\n",
    )
    .await
    .unwrap();

    let mut reader = tokio::io::BufReader::new(&mut client);
    let mut lines = Vec::new();
    for _ in 0..4 {
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
        )
        .await
        .expect("discovery response plus three replayed events must arrive")
        .unwrap();
        lines.push(line.trim().to_string());
    }
    assert_eq!(
        lines[1..],
        ["event-1", "event-2", "event-3"],
        "replay must merge both queues in insertion order, got {lines:?}"
    );
    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end on broadcast close")
        .unwrap();
}

/// Same-device double-buffer: a tablet reconnects (fresh session,
/// same `device_id`) before the server notices the old socket is a
/// zombie. Both sessions sit in phase 3 subscribed to the same
/// broadcast, so the fresh session receives each event live -- and
/// when the zombie's write finally fails, it must NOT buffer its
/// copy under the shared device queue, or the next reconnect
/// replays an event the device already received (duplicate KDS /
/// table-lease / CRDT delivery). The newest session owns buffering
/// for the identity; a superseded session's failed live write is
/// dropped, not parked.
#[allow(deprecated)]
#[tokio::test]
async fn peer_superseded_same_device_session_does_not_double_buffer() {
    let (tx, _rx) = tokio::sync::broadcast::channel(16);
    let buffer = OfflineReplayBuffer::new();

    async fn spawn_device_peer(
        tx: &tokio::sync::broadcast::Sender<String>,
        buffer: &OfflineReplayBuffer,
        peer_addr: &str,
    ) -> (
        tokio::task::JoinHandle<()>,
        tokio::io::BufReader<tokio::net::TcpStream>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let rx = tx.subscribe();
        let server_buffer = buffer.clone();
        let peer_addr = peer_addr.to_string();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            handle_peer(
                stream,
                peer_addr,
                rx,
                server_buffer,
                None,
                Some(Arc::new(
                    "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
                )),
                None,
                None,
                None,
                None,
            )
            .await;
        });
        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        tokio::io::AsyncWriteExt::write_all(
            &mut client,
            b"{\"op\":\"discover\",\"device_id\":\"term-1\"}\n",
        )
        .await
        .unwrap();
        let mut reader = tokio::io::BufReader::new(client);
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
        )
        .await
        .expect("discovery response must arrive")
        .unwrap();
        assert!(
            !line.trim().is_empty(),
            "discovery response must not be empty"
        );
        (server, reader)
    }

    async fn read_event(reader: &mut tokio::io::BufReader<tokio::net::TcpStream>) -> String {
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncBufReadExt::read_line(reader, &mut line),
        )
        .await
        .expect("live event must arrive")
        .unwrap();
        line.trim().to_string()
    }

    // Zombie first, then the fresh reconnect of the same device.
    let (zombie_server, mut zombie) = spawn_device_peer(&tx, &buffer, "10.0.0.5:41000").await;
    let (fresh_server, mut fresh) = spawn_device_peer(&tx, &buffer, "10.0.0.5:42000").await;

    // Both sessions in phase 3: both receive the live event.
    tx.send("live-0".to_string()).unwrap();
    assert_eq!(read_event(&mut zombie).await, "live-0");
    assert_eq!(read_event(&mut fresh).await, "live-0");

    // The zombie socket dies with a RST (tablet dropped off Wi-Fi).
    // Its next broadcast write fails; the fresh session keeps
    // receiving every event live, so nothing may be parked for
    // replay -- a parked copy would duplicate-deliver on the next
    // reconnect.
    zombie
        .get_ref()
        .set_linger(Some(std::time::Duration::ZERO))
        .ok();
    drop(zombie);
    for i in 1..=10 {
        if zombie_server.is_finished() {
            break;
        }
        tx.send(format!("live-{i}")).unwrap();
        assert_eq!(read_event(&mut fresh).await, format!("live-{i}"));
    }
    tokio::time::timeout(std::time::Duration::from_secs(10), zombie_server)
        .await
        .expect("zombie peer task must end on its failed write")
        .unwrap();
    assert_eq!(
        buffer.event_count().await,
        0,
        "superseded session must not buffer an event the fresh session received live"
    );
    assert_eq!(
        buffer
            .len_for(&ReplayKey::Device("term-1".to_string()))
            .await,
        0,
        "device queue must hold no duplicate for the next reconnect"
    );

    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), fresh_server)
        .await
        .expect("fresh peer task must end on broadcast close")
        .unwrap();
}

/// Phase 1 plain deadline: a peer that connects, sends no discovery
/// request and stays silent is not dropped at the discovery deadline
/// — it proceeds to the event stream, and a broadcast queued during
/// the wait is delivered once the deadline passes. The elapsed
/// floor pins that delivery really waited for the deadline arm, not
/// an immediate stream.
#[tokio::test]
async fn peer_phase1_silent_plain_peer_streams_after_discovery_deadline() {
    let (server, mut client, tx) = spawn_plain_discovery_peer().await;
    let started = std::time::Instant::now();
    let _ = tx.send("{\"event\":\"after-deadline\"}".into());

    let mut reader = tokio::io::BufReader::new(&mut client);
    let mut line = String::default();
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
    )
    .await
    .expect("silent peer must stream after the discovery deadline")
    .unwrap();
    assert_eq!(line.trim(), "{\"event\":\"after-deadline\"}");
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "delivery must wait for the 5s discovery deadline (took {:?})",
        started.elapsed()
    );
    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end on broadcast close")
        .unwrap();
}

/// Phase 1 noise deadline: same rule on the encrypted transport —
/// a handshaked peer that never sends a discovery frame proceeds to
/// the event stream at the deadline and receives broadcasts as
/// encrypted frames, with no discovery response first.
#[tokio::test]
async fn peer_phase1_silent_noise_peer_streams_after_discovery_deadline() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "noise-silent-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            Some(Arc::new(
                "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
            )),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();
    let (mut transport, _remote) = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "s3cret",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();
    let started = std::time::Instant::now();
    let _ = tx.send("{\"event\":\"noise-after-deadline\"}".into());

    // Send no discovery frame: the first frame back must be the
    // broadcast, arriving only after the discovery deadline.
    let ct = tokio::time::timeout(std::time::Duration::from_secs(20), read_frame(&mut client))
        .await
        .expect("silent noise peer must stream after the discovery deadline")
        .unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    assert_eq!(
        std::str::from_utf8(&pt[..n]).unwrap().trim(),
        "{\"event\":\"noise-after-deadline\"}"
    );
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "delivery must wait for the 5s discovery deadline (took {:?})",
        started.elapsed()
    );
    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end on broadcast close")
        .unwrap();
}

/// Phase 0 stall after the selector: a peer that selects
/// noise-psk-v2, takes the salt announcement and then never sends
/// handshake message 1 is dropped at the handshake deadline,
/// receiving nothing past the public salt frame — the pre-auth
/// slowloris arm one step deeper than a silent selector.
#[tokio::test]
async fn peer_phase0_v2_stall_after_selector_drops_at_deadline() {
    let (_tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "v2-stall-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let started = std::time::Instant::now();
    tokio::io::AsyncWriteExt::write_all(&mut client, &[NOISE_V2_MAGIC_BYTE])
        .await
        .unwrap();
    // The responder announces the public salt before message 1.
    let salt = tokio::time::timeout(std::time::Duration::from_secs(10), read_frame(&mut client))
        .await
        .expect("salt announcement must arrive")
        .unwrap();
    assert_eq!(
        salt.len(),
        crate::noise::LAN_PSK_SALT_LEN,
        "salt frame is the public salt"
    );

    // Send no message 1: the task must end at the deadline and the
    // socket must close with nothing further sent.
    let mut received = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received),
    )
    .await
    .expect("stalled handshake must be dropped at the deadline")
    .unwrap();
    assert!(
        received.is_empty(),
        "nothing past the salt frame may be sent to a stalled peer"
    );
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "drop must wait for the 5s handshake deadline (took {:?})",
        started.elapsed()
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end after the handshake deadline")
        .unwrap();
}

/// Phase 3 heartbeat: an idle peer in either loop (with or without
/// an uplink handler) receives the `{"type":"ping"}` heartbeat once
/// the interval elapses — not immediately on connect — and the
/// stream stays live afterwards, so a quiet KDS terminal can tell a
/// live forwarder from a dead socket. Real time: this crate does not
/// enable tokio's test-util feature.
#[tokio::test]
async fn peer_phase3_heartbeat_pings_idle_peer_in_both_loops() {
    let (handler, _seen) = recorder();
    // Spawn both loops up front so their 5s intervals run in
    // parallel rather than back to back.
    let mut peers = Vec::new();
    for handler in [None, Some(handler)] {
        peers.push(spawn_plain_phase_peer(handler, Vec::new()).await);
    }
    let started = std::time::Instant::now();
    for (server, mut client, _buffer, tx) in peers {
        let mut reader = tokio::io::BufReader::new(&mut client);
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
        )
        .await
        .expect("idle peer must receive a heartbeat ping")
        .unwrap();
        assert_eq!(
            line.trim(),
            "{\"type\":\"ping\"}",
            "first line to an idle peer must be the heartbeat"
        );
        assert!(
            started.elapsed() >= std::time::Duration::from_secs(4),
            "heartbeat must wait for the interval, not fire on connect (took {:?})",
            started.elapsed()
        );
        // The loop is still live after the ping: a broadcast queued
        // now is delivered next, in order.
        let _ = tx.send("{\"event\":\"after-ping\"}".into());
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
        )
        .await
        .expect("broadcast after heartbeat must still be delivered")
        .unwrap();
        assert_eq!(line.trim(), "{\"event\":\"after-ping\"}");
        drop(tx);
        tokio::time::timeout(std::time::Duration::from_secs(10), server)
            .await
            .expect("peer task must end on broadcast close")
            .unwrap();
    }
}

/// Phase 0 fail-closed: when a PSK is required but no noise-psk-v2
/// material could be provisioned, the peer is refused outright —
/// the forwarder must never degrade to a plain session on loopback,
/// so a broadcast queued for the peer is never delivered and the
/// task ends at once instead of waiting out the handshake deadline.
#[tokio::test]
async fn peer_phase0_require_psk_without_v2_material_fails_closed() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "unprovisioned-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            None,
            None,
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let started = std::time::Instant::now();
    let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("unprovisioned require-psk peer must be refused")
        .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "refusal must be immediate, not at the 5s handshake deadline (took {:?})",
        started.elapsed()
    );
    let mut received = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
        .await
        .unwrap();
    assert!(
        received.is_empty(),
        "refused peer must receive no plain event stream"
    );
}

/// Phase 0 selector refusal: a selector byte that is neither
/// noise-psk-v2, the removed v1, nor the legacy cleartext hello is
/// refused with nothing written back — an unknown protocol must not
/// fall through to the plain stream.
#[tokio::test]
async fn peer_phase0_unknown_selector_is_refused() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("s3cret").unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "unknown-selector-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("s3cret".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut client, &[0x7f])
        .await
        .unwrap();
    let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("unknown selector must end the peer task")
        .unwrap();
    let mut received = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
        .await
        .unwrap();
    assert!(
        received.is_empty(),
        "unknown-selector peer must receive nothing, not even the salt frame"
    );
}

/// Phase 3 send deadline, both loops: a peer that stops reading
/// must not pin its task on a broadcast write forever. The write
/// times out, the undelivered event is buffered under the peer's
/// replay identity for its reconnect, and the task ends — in the
/// uplink loop (which distinguishes the timeout from a plain write
/// error) and in the no-uplink loop alike. The clients never read,
/// so one event far past the loopback socket buffers blocks the
/// write until `PEER_SEND_TIMEOUT` fires.
#[tokio::test]
async fn peer_phase3_broadcast_send_timeout_buffers_event_and_disconnects_in_both_loops() {
    let (handler, _seen) = recorder();
    // Spawn both loops up front so their 8s send deadlines run in
    // parallel rather than back to back.
    let mut peers = Vec::new();
    for handler in [None, Some(handler)] {
        peers.push(spawn_plain_phase_peer(handler, Vec::new()).await);
    }
    // Deliverable lines (each under the plain cap) paced into a
    // peer that never reads: once the loopback socket buffer fills,
    // one write blocks past the send deadline. That line — and
    // only it — must be buffered for replay, exactly as a plain
    // write error buffers, and the peer disconnected.
    let mut senders = Vec::new();
    for (_server, _client, _buffer, tx) in &peers {
        let tx = tx.clone();
        senders.push(tokio::spawn(async move {
            let mut sent = Vec::new();
            for i in 0..300 {
                let event = format!("{{\"event\":{i},\"pad\":\"{}\"}}", "x".repeat(60_000));
                if tx.send(event.clone()).is_err() {
                    break;
                }
                sent.push(event);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            sent
        }));
    }

    for ((server, mut client, buffer, _tx), sender) in peers.into_iter().zip(senders) {
        tokio::time::timeout(std::time::Duration::from_secs(60), server)
            .await
            .expect("peer task must end at the broadcast send deadline")
            .unwrap();
        let sent = sender.await.unwrap();

        let mut received = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
            .await
            .unwrap();
        let sent_bytes: usize = sent.iter().map(|e| e.len() + 1).sum();
        assert!(
            received.len() < sent_bytes,
            "stopped-reading peer must not receive everything ({} of {} bytes)",
            received.len(),
            sent_bytes
        );

        let buffered = buffer
            .drain(&ReplayKey::Addr("phase-peer".to_string()))
            .await
            .events;
        // Compare without assert_eq!: lines are 60 KiB and a failure
        // must not dump them into the test log.
        assert!(
            buffered.len() == 1 && sent.contains(&buffered[0]),
            "timed-out broadcast must be buffered for replay, not lost ({} lines buffered)",
            buffered.len()
        );
    }
}

/// Phase 3 heartbeat failure, no-uplink loop: that loop has no
/// read arm, so the heartbeat write is its only dead-peer
/// detector. A peer that vanishes with a RST (linger-0 close, like
/// a tablet dropping off Wi-Fi) must end the task at a heartbeat
/// tick instead of leaking it, and the failed ping must not be
/// buffered as if it were an event. The first post-RST write may
/// still be accepted by the kernel, so detection may take two
/// heartbeat intervals.
#[allow(deprecated)]
#[tokio::test]
async fn peer_phase3_heartbeat_write_failure_ends_no_uplink_peer() {
    let (server, client, buffer, _tx) = spawn_plain_phase_peer(None, Vec::new()).await;
    let started = std::time::Instant::now();
    client.set_linger(Some(std::time::Duration::ZERO)).ok();
    drop(client);

    tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("heartbeat write failure must end the no-uplink peer task")
        .unwrap();
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "detection must wait for a heartbeat tick, not fire on connect (took {:?})",
        started.elapsed()
    );
    let buffered = buffer
        .drain(&ReplayKey::Addr("phase-peer".to_string()))
        .await
        .events;
    assert!(
        buffered.is_empty(),
        "a failed heartbeat ping is not an event and must not be buffered: {buffered:?}"
    );
}

/// Phase 1 plain write deadline: a peer that asks for discovery and
/// then stops reading must not pin its task on the response write,
/// and must not be carried into the event stream afterwards — the
/// failed response ends the connection, so a broadcast queued during
/// the wait is never delivered to it. The payload is far past the
/// loopback socket buffers, so only the write deadline can end the
/// write into a peer that never reads.
#[tokio::test]
async fn peer_phase1_plain_discovery_write_timeout_drops_peer() {
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // ~16 MiB of discovery payload: the response cannot complete
    // into a peer that never reads.
    let payload = format!("{{\"store_name\":\"{}\"}}", "x".repeat(16 * 1024 * 1024));
    let payload_len = payload.len();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "discovery-stalled-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            None,
            Some(Arc::new(payload)),
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let started = std::time::Instant::now();
    tokio::io::AsyncWriteExt::write_all(&mut client, b"{\"op\":\"discover\"}\n")
        .await
        .unwrap();
    // Queued while the response write is stalled: if the peer were
    // carried into phase 3 despite the failed response, this would
    // be delivered once the write gave up.
    let _ = tx.send("{\"event\":\"must-not-arrive\"}".into());

    tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("peer task must end at the discovery write deadline")
        .unwrap();
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "drop must wait for the 5s discovery write deadline (took {:?})",
        started.elapsed()
    );

    // Only a partial response reached the kernel, and the queued
    // broadcast is not in it: the peer was dropped, not streamed to.
    let mut received = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut received)
        .await
        .unwrap();
    assert!(
        received.len() < payload_len && !received.contains(&b'\n'),
        "stalled peer must not receive the whole discovery response ({} of {} bytes)",
        received.len(),
        payload_len
    );
    assert!(
        !received
            .windows(b"must-not-arrive".len())
            .any(|window| window == b"must-not-arrive"),
        "broadcast queued during the stalled response must not be delivered"
    );
}

/// Phase 3 station scope, uplink loop: a peer that bound a station
/// subscription at discover and also uplinks must still only receive
/// broadcasts routed to its stations — the uplink loop applies the
/// same delivery filter as the no-uplink loop, so another station's
/// ticket is skipped (not buffered, not delivered late) while its
/// own ticket and unscoped traffic flow in order.
#[tokio::test]
async fn peer_phase3_scoped_uplink_peer_skips_other_stations_broadcasts() {
    let (handler, _seen) = recorder();
    let (tx, rx) = tokio::sync::broadcast::channel(16);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "scoped-uplink-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            None,
            Some(Arc::new(
                "{\"store_id\":\"s1\",\"store_name\":\"Main\",\"kds_devices\":[]}".to_string(),
            )),
            None,
            None,
            None,
            Some(handler),
        )
        .await;
    });
    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"station_ids\":[\"grill\"],\"device_id\":\"kds-grill\"}\n",
    )
    .await
    .unwrap();

    let mut reader = tokio::io::BufReader::new(&mut client);
    let mut response = String::default();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut response),
    )
    .await
    .expect("discovery response must arrive")
    .unwrap();
    assert!(
        response.contains("\"store_id\":\"s1\""),
        "first line must be the discovery response, got {response:?}"
    );

    // Another station's ticket, then this peer's ticket, then an
    // unscoped line: the first must be skipped outright, so the
    // next two lines are the grill ticket and the sentinel.
    let _ = tx.send(
        "{\"type\":\"kds.order_placed\",\"kds_order_id\":\"fryer-1\",\"stations\":[\"fryer\"]}"
            .into(),
    );
    let _ = tx.send(
        "{\"type\":\"kds.order_placed\",\"kds_order_id\":\"grill-1\",\"stations\":[\"grill\"]}"
            .into(),
    );
    let _ = tx.send("{\"event\":\"sentinel\"}".into());

    for expected in ["grill-1", "sentinel"] {
        let mut line = String::default();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line),
        )
        .await
        .expect("in-scope broadcast must be delivered")
        .unwrap();
        assert!(
            line.contains(expected),
            "expected {expected:?} next (fryer ticket must be skipped), got {line:?}"
        );
    }
    drop(tx);
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("peer task must end on broadcast close")
        .unwrap();
}

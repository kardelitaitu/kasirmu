//! Tests for LAN peer pin enrolment: the pending list an operator
//! approves into the pin list, its expiry window, and the first-seen
//! observer that feeds it exactly once per unseen device key.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn key_hex(byte: u8) -> String {
    hex::encode([byte; 32])
}

const NOW: i64 = 1_800_000_000;

#[test]
fn pending_list_round_trips_through_the_setting_json_shape() {
    let peers = vec![PendingLanPeer {
        key: key_hex(1),
        first_seen: NOW,
        last_seen: NOW + 60,
        addr: "192.168.1.40:51000".into(),
    }];
    let raw = serialize_pending_peers(&peers);
    // The persisted shape is the contract the desktop writer and the
    // bridge doors share: a JSON array of {key, first_seen, last_seen, addr}.
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value[0]["key"], key_hex(1));
    assert_eq!(value[0]["first_seen"], NOW);
    assert_eq!(value[0]["last_seen"], NOW + 60);
    assert_eq!(value[0]["addr"], "192.168.1.40:51000");
    assert_eq!(parse_pending_peers(Some(&raw)).unwrap(), peers);
    assert!(parse_pending_peers(None).unwrap().is_empty());
    assert!(parse_pending_peers(Some("  ")).unwrap().is_empty());
}

#[test]
fn malformed_pending_list_is_refused_not_silently_emptied() {
    for raw in [
        "\"not-an-array\"",
        "[{\"key\":\"zz\",\"first_seen\":1,\"last_seen\":1,\"addr\":\"x\"}]",
        "[{\"key\":\"0011\",\"first_seen\":1,\"last_seen\":1,\"addr\":\"x\"}]",
        "[{\"first_seen\":1}]",
        "not json",
    ] {
        assert!(
            parse_pending_peers(Some(raw)).is_err(),
            "malformed pending list must refuse whole: {raw}"
        );
    }
}

#[test]
fn record_adds_then_dedups_updating_last_seen_and_addr() {
    let mut peers = Vec::new();
    let outcome = record_pending_peer(&mut peers, &[], &key_hex(2), "192.168.1.41:1", NOW).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Added);
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].first_seen, NOW);

    let outcome = record_pending_peer(
        &mut peers,
        &[],
        &key_hex(2).to_uppercase(),
        "192.168.1.42:2",
        NOW + 3600,
    )
    .unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Updated);
    assert_eq!(peers.len(), 1, "same key must not duplicate");
    assert_eq!(peers[0].key, key_hex(2), "keys normalise to lowercase");
    assert_eq!(peers[0].first_seen, NOW, "first_seen anchors the window");
    assert_eq!(peers[0].last_seen, NOW + 3600);
    assert_eq!(peers[0].addr, "192.168.1.42:2");
}

#[test]
fn record_skips_already_pinned_and_drops_its_stale_pending_row() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(3),
        first_seen: NOW,
        last_seen: NOW,
        addr: "192.168.1.43:1".into(),
    }];
    let outcome = record_pending_peer(
        &mut peers,
        &[key_hex(3)],
        &key_hex(3),
        "192.168.1.43:9",
        NOW + 10,
    )
    .unwrap();
    assert_eq!(outcome, PendingRecordOutcome::SkippedPinned);
    assert!(peers.is_empty(), "a pinned key has nothing pending");
}

#[test]
fn record_refuses_invalid_keys_and_caps_the_list() {
    let mut peers = Vec::new();
    assert!(record_pending_peer(&mut peers, &[], "zz", "a", NOW).is_err());
    assert!(record_pending_peer(&mut peers, &[], "0011", "a", NOW).is_err());
    assert!(peers.is_empty());

    for i in 0..MAX_PENDING_LAN_PEERS {
        let key = hex::encode({
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&(i as u64).to_be_bytes());
            bytes
        });
        let outcome = record_pending_peer(&mut peers, &[], &key, "a", NOW).unwrap();
        assert_eq!(outcome, PendingRecordOutcome::Added);
    }
    assert_eq!(peers.len(), MAX_PENDING_LAN_PEERS);
    let outcome = record_pending_peer(&mut peers, &[], &key_hex(0xee), "a", NOW).unwrap();
    assert_eq!(
        outcome,
        PendingRecordOutcome::Full,
        "a flood of new keys must not evict entries awaiting approval"
    );
    assert_eq!(peers.len(), MAX_PENDING_LAN_PEERS);
}

#[test]
fn expired_entries_are_pruned_on_record_and_rerecord_fresh() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(4),
        first_seen: NOW - PENDING_LAN_PEER_TTL_SECS,
        last_seen: NOW - 60,
        addr: "old".into(),
    }];
    // Exactly at the window edge the entry is expired, even though it
    // was seen a minute ago: the window runs from first sighting.
    let outcome = record_pending_peer(&mut peers, &[], &key_hex(5), "new", NOW).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Added);
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].key, key_hex(5));

    // The same device returning after expiry starts a fresh window.
    let outcome = record_pending_peer(&mut peers, &[], &key_hex(4), "back", NOW).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Added);
    let back = peers.iter().find(|p| p.key == key_hex(4)).unwrap();
    assert_eq!(back.first_seen, NOW);
}

#[test]
fn approve_moves_pending_to_pinned_exactly_once() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(6),
        first_seen: NOW,
        last_seen: NOW,
        addr: "a".into(),
    }];
    let mut pinned = vec![key_hex(7)];
    let outcome = approve_pending_peer(&mut peers, &mut pinned, &key_hex(6), NOW + 60).unwrap();
    assert_eq!(outcome, ApproveOutcome::Approved);
    assert!(peers.is_empty());
    assert_eq!(pinned, vec![key_hex(7), key_hex(6)]);

    // Double-approve is idempotent, not an error and not a duplicate pin.
    let outcome = approve_pending_peer(&mut peers, &mut pinned, &key_hex(6), NOW + 120).unwrap();
    assert_eq!(outcome, ApproveOutcome::AlreadyPinned);
    assert_eq!(pinned.len(), 2);
}

#[test]
fn approve_after_expiry_is_refused_and_prunes_the_entry() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(8),
        first_seen: NOW,
        last_seen: NOW + PENDING_LAN_PEER_TTL_SECS,
        addr: "a".into(),
    }];
    let mut pinned = Vec::new();
    let err = approve_pending_peer(
        &mut peers,
        &mut pinned,
        &key_hex(8),
        NOW + PENDING_LAN_PEER_TTL_SECS,
    )
    .expect_err("approval outside the enrolment window must refuse");
    assert_eq!(err, EnrolmentError::Expired);
    assert!(peers.is_empty(), "the expired entry is pruned, not kept");
    assert!(pinned.is_empty(), "nothing was pinned");
}

#[test]
fn future_dated_pending_entry_is_outside_the_enrolment_window() {
    // The window is [first_seen, first_seen + TTL): an entry dated
    // in the future (clock stepped back after the sighting, or a
    // hand-edited setting) is not inside it. Treating it as fresh
    // would let stale evidence be approved at any later date, which
    // is exactly what the expiry window exists to prevent.
    let mut peers = vec![PendingLanPeer {
        key: key_hex(15),
        first_seen: NOW + PENDING_LAN_PEER_TTL_SECS,
        last_seen: NOW + PENDING_LAN_PEER_TTL_SECS,
        addr: "a".into(),
    }];
    let mut pinned = Vec::new();
    let err = approve_pending_peer(&mut peers, &mut pinned, &key_hex(15), NOW)
        .expect_err("a future-dated entry must not be approvable");
    assert_eq!(err, EnrolmentError::Expired);
    assert!(peers.is_empty(), "the future-dated entry is pruned");
    assert!(pinned.is_empty(), "nothing was pinned");

    // The device returning now starts a real window at the real
    // first sighting.
    let outcome = record_pending_peer(&mut peers, &pinned, &key_hex(15), "back", NOW).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Added);
    assert_eq!(peers[0].first_seen, NOW);
}

#[test]
fn approve_unknown_key_is_refused() {
    let mut peers = Vec::new();
    let mut pinned = Vec::new();
    let err = approve_pending_peer(&mut peers, &mut pinned, &key_hex(9), NOW)
        .expect_err("a key nobody saw cannot be approved");
    assert_eq!(err, EnrolmentError::NotPending);
    assert!(approve_pending_peer(&mut peers, &mut pinned, "zz", NOW).is_err());
}

#[test]
fn reject_removes_the_entry_and_unknown_reject_refuses() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(10),
        first_seen: NOW,
        last_seen: NOW,
        addr: "a".into(),
    }];
    reject_pending_peer(&mut peers, &key_hex(10), NOW + 60).unwrap();
    assert!(peers.is_empty());
    let err = reject_pending_peer(&mut peers, &key_hex(10), NOW + 120)
        .expect_err("rejecting a key that is not pending must refuse");
    assert_eq!(err, EnrolmentError::NotPending);
}

#[test]
fn first_seen_observer_invokes_once_per_unseen_key() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_keys = Arc::new(Mutex::new(Vec::new()));
    let observer = {
        let calls = Arc::clone(&calls);
        let seen_keys = Arc::clone(&seen_keys);
        LanPeerEnrolmentObserver::new(Arc::new(move |key: String, addr: String| {
            calls.fetch_add(1, Ordering::SeqCst);
            seen_keys.lock().unwrap().push((key, addr));
        }))
    };
    assert!(observer.observe(&[1u8; 32], "192.168.1.50:1"));
    assert!(
        !observer.observe(&[1u8; 32], "192.168.1.50:2"),
        "the same device reconnecting must not re-invoke"
    );
    assert!(observer.observe(&[2u8; 32], "192.168.1.51:1"));
    // A key whose hex carries a-f letters: the callback hex is the
    // lowercase form the pending/pin lists store and compare, so an
    // uppercased report would not match the pinned identity.
    assert!(observer.observe(&[0xabu8; 32], "192.168.1.52:1"));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    let seen = seen_keys.lock().unwrap();
    assert_eq!(seen[0], (key_hex(1), "192.168.1.50:1".to_string()));
    assert_eq!(seen[1].0, key_hex(2));
    assert_eq!(seen[2], (key_hex(0xab), "192.168.1.52:1".to_string()));
}

#[test]
fn first_seen_set_is_capped_and_evicts_oldest() {
    let mut seen = FirstSeenPeerKeys::new(3);
    assert!(seen.observe([1u8; 32]));
    assert!(seen.observe([2u8; 32]));
    assert!(seen.observe([3u8; 32]));
    assert!(!seen.observe([1u8; 32]));
    assert!(seen.observe([4u8; 32]), "a new key is still reported");
    assert_eq!(seen.len(), 3, "the set never grows past its cap");
    // [1] was evicted as oldest, so it reads as unseen again; the
    // persistence layer dedups, so a re-report is harmless.
    assert!(seen.observe([1u8; 32]));
    assert_eq!(seen.len(), 3);
    assert_eq!(MAX_SEEN_LAN_PEER_KEYS, 256);
    assert_eq!(MAX_PENDING_LAN_PEERS, 256);
    assert_eq!(PENDING_LAN_PEER_TTL_SECS, 7 * 24 * 60 * 60);
}

#[test]
fn poisoned_seen_lock_still_reports_the_sighting() {
    // The observer only reports a first-seen unpinned key for the
    // pending list; it never approves or pins anything. If the
    // first-seen set's lock is poisoned, reporting again is the safe
    // direction (persistence dedups the pending row), while staying
    // silent would lose the enrolment evidence entirely.
    let calls = Arc::new(AtomicUsize::new(0));
    let observer = {
        let calls = Arc::clone(&calls);
        LanPeerEnrolmentObserver::new(Arc::new(move |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
        }))
    };
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = observer.seen.lock().unwrap();
        panic!("poison the first-seen lock");
    }));
    assert!(poisoned.is_err());
    assert!(observer.seen.is_poisoned(), "the lock must be poisoned");

    assert!(
        observer.observe(&[3u8; 32], "192.168.1.61:1"),
        "a poisoned lock must not swallow the sighting report"
    );
    assert!(
        observer.observe(&[3u8; 32], "192.168.1.61:2"),
        "with dedup unavailable the sighting is reported again, not dropped"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn observer_survives_a_panicking_callback() {
    let observer = LanPeerEnrolmentObserver::new(Arc::new(|_, _| panic!("boom")));
    // A broken enrolment sink must not take the peer connection down.
    assert!(observer.observe(&[9u8; 32], "192.168.1.60:1"));
}

#[test]
fn recorded_addr_always_round_trips_through_the_pending_setting() {
    // `record_pending_peer` truncates the addr and
    // `parse_pending_peers` refuses an oversized one whole: the two
    // caps must agree in the same unit, or a list this module itself
    // recorded becomes unparseable evidence on the next read.
    let mut peers = Vec::new();
    let multibyte = "é".repeat(300); // 300 chars, 600 bytes
    let outcome = record_pending_peer(&mut peers, &[], &key_hex(11), &multibyte, NOW).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Added);
    assert!(
        peers[0].addr.len() <= MAX_PENDING_ADDR_LEN,
        "recorded addr is {} bytes, parse cap is {MAX_PENDING_ADDR_LEN}",
        peers[0].addr.len()
    );
    let raw = serialize_pending_peers(&peers);
    assert_eq!(parse_pending_peers(Some(&raw)).unwrap(), peers);

    // The refresh path truncates by the same rule.
    let outcome =
        record_pending_peer(&mut peers, &[], &key_hex(11), &"ü".repeat(300), NOW + 60).unwrap();
    assert_eq!(outcome, PendingRecordOutcome::Updated);
    assert!(peers[0].addr.len() <= MAX_PENDING_ADDR_LEN);
    let raw = serialize_pending_peers(&peers);
    assert_eq!(parse_pending_peers(Some(&raw)).unwrap(), peers);
}

#[test]
fn duplicate_pending_rows_fold_to_earliest_window_and_latest_sighting() {
    // A hand-edited duplicate must not extend the enrolment window:
    // the earliest first_seen wins, while last_seen/addr follow the
    // most recent sighting (a tie goes to the later row).
    let raw = format!(
        "[{{\"key\":\"{}\",\"first_seen\":{},\"last_seen\":{},\"addr\":\"newer\"}},\
          {{\"key\":\"{}\",\"first_seen\":{},\"last_seen\":{},\"addr\":\"other\"}},\
          {{\"key\":\"{}\",\"first_seen\":{},\"last_seen\":{},\"addr\":\"older\"}},\
          {{\"key\":\"{}\",\"first_seen\":{},\"last_seen\":{},\"addr\":\"tie-latest\"}}]",
        key_hex(12),
        NOW,
        NOW + 100,
        key_hex(13),
        NOW,
        NOW,
        key_hex(12).to_uppercase(),
        NOW - 3600,
        NOW + 50,
        key_hex(12),
        NOW + 10,
        NOW + 100,
    );
    let peers = parse_pending_peers(Some(&raw)).unwrap();
    assert_eq!(peers.len(), 2, "duplicate rows fold to one entry");
    assert_eq!(peers[0].key, key_hex(12));
    assert_eq!(peers[0].first_seen, NOW - 3600, "earliest window wins");
    assert_eq!(peers[0].last_seen, NOW + 100);
    assert_eq!(peers[0].addr, "tie-latest");
    assert_eq!(peers[1].key, key_hex(13));
}

#[test]
fn oversized_addr_or_over_cap_pending_list_is_refused_whole() {
    let oversized_addr = format!(
        "[{{\"key\":\"{}\",\"first_seen\":1,\"last_seen\":1,\"addr\":\"{}\"}}]",
        key_hex(14),
        "a".repeat(MAX_PENDING_ADDR_LEN + 1),
    );
    assert_eq!(
        parse_pending_peers(Some(&oversized_addr)).unwrap_err(),
        EnrolmentError::MalformedPendingList,
        "an oversized addr refuses the whole list, not just the row"
    );

    let row = |i: u64| {
        let mut bytes = [0u8; 32];
        bytes[..8].copy_from_slice(&i.to_be_bytes());
        format!(
            "{{\"key\":\"{}\",\"first_seen\":1,\"last_seen\":1,\"addr\":\"a\"}}",
            hex::encode(bytes)
        )
    };
    let over_cap = format!(
        "[{}]",
        (0..=MAX_PENDING_LAN_PEERS as u64)
            .map(row)
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(
        parse_pending_peers(Some(&over_cap)).unwrap_err(),
        EnrolmentError::MalformedPendingList,
        "more distinct keys than the cap refuses whole"
    );

    // The cap applies after folding: many rows for one key are one entry.
    let folded = format!("[{}]", vec![row(7); MAX_PENDING_LAN_PEERS + 44].join(","));
    let peers = parse_pending_peers(Some(&folded)).unwrap();
    assert_eq!(peers.len(), 1);
}

#[test]
fn approve_into_a_full_pin_list_refuses_and_keeps_the_entry_pending() {
    let mut peers = vec![PendingLanPeer {
        key: key_hex(0xaa),
        first_seen: NOW,
        last_seen: NOW,
        addr: "a".into(),
    }];
    let mut pinned: Vec<String> = (0..MAX_PENDING_LAN_PEERS as u64)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&(i + 1).to_be_bytes());
            hex::encode(bytes)
        })
        .collect();
    let err = approve_pending_peer(&mut peers, &mut pinned, &key_hex(0xaa), NOW + 60)
        .expect_err("a full pin list must refuse, not evict a pinned device");
    assert_eq!(err, EnrolmentError::PinnedFull);
    assert_eq!(
        peers.len(),
        1,
        "the entry stays pending for a later decision"
    );
    assert_eq!(pinned.len(), MAX_PENDING_LAN_PEERS);
    assert!(!pinned.contains(&key_hex(0xaa)));
}

#[test]
fn first_seen_set_with_zero_cap_still_remembers_one_key() {
    let mut seen = FirstSeenPeerKeys::new(0);
    assert!(seen.is_empty());
    assert!(seen.observe([1u8; 32]));
    assert!(!seen.is_empty());
    assert!(!seen.observe([1u8; 32]), "the one remembered key dedups");
    assert!(
        seen.observe([2u8; 32]),
        "a new key evicts the remembered one"
    );
    assert_eq!(seen.len(), 1);
    assert!(seen.observe([1u8; 32]), "the evicted key reads as unseen");
}

// --- Mutation-hunt pins (2026-12-29): each test below kills a mutant
// that survived the suite above; see journal for the mutant table.

fn pending(byte: u8, first_seen: i64) -> PendingLanPeer {
    PendingLanPeer {
        key: key_hex(byte),
        first_seen,
        last_seen: first_seen,
        addr: "a".into(),
    }
}

#[test]
fn oversized_and_whitespace_padded_keys_are_judged_exactly() {
    // A 33-byte key is not a device key: accepting it would pin a key
    // no handshake can ever present, and the error must name the
    // actual refusal (InvalidKey, not a lookup miss).
    let mut peers = Vec::new();
    let mut pinned = Vec::new();
    let long_key = hex::encode([7u8; 33]);
    assert_eq!(
        record_pending_peer(&mut peers, &[], &long_key, "a", NOW).unwrap_err(),
        EnrolmentError::InvalidKey
    );
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &long_key, NOW).unwrap_err(),
        EnrolmentError::InvalidKey
    );
    assert_eq!(
        reject_pending_peer(&mut peers, "zz", NOW).unwrap_err(),
        EnrolmentError::InvalidKey
    );
    assert!(peers.is_empty() && pinned.is_empty());

    // An operator pasting a key with surrounding whitespace gets the
    // same normalised entry, not a refusal or a second row.
    let padded = format!("  {}  ", key_hex(21).to_uppercase());
    assert_eq!(
        record_pending_peer(&mut peers, &[], &padded, "a", NOW).unwrap(),
        PendingRecordOutcome::Added
    );
    assert_eq!(peers[0].key, key_hex(21));
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &padded, NOW).unwrap(),
        ApproveOutcome::Approved
    );
    assert_eq!(pinned, vec![key_hex(21)]);
}

#[test]
fn prune_reports_its_count_and_ancient_entries_are_expired() {
    // prune_expired_pending's count is part of its contract, and a
    // hand-edited first_seen at the i64 floor is ancient, not fresh:
    // the subtraction must saturate rather than wrap into the window.
    let mut peers = vec![
        pending(31, NOW),
        pending(32, NOW - PENDING_LAN_PEER_TTL_SECS),
        pending(33, i64::MIN),
        pending(34, NOW + 60),
    ];
    assert_eq!(prune_expired_pending(&mut peers, NOW), 3);
    assert_eq!(peers, vec![pending(31, NOW)]);
    assert_eq!(prune_expired_pending(&mut peers, NOW), 0);
}

#[test]
fn parse_accepts_exactly_the_cap_and_truncation_lands_on_a_boundary() {
    // Exactly MAX distinct keys parse; only past the cap refuses.
    let rows: Vec<String> = (0..MAX_PENDING_LAN_PEERS as u64)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&i.to_be_bytes());
            format!(
                "{{\"key\":\"{}\",\"first_seen\":1,\"last_seen\":1,\"addr\":\"a\"}}",
                hex::encode(bytes)
            )
        })
        .collect();
    let peers = parse_pending_peers(Some(&format!("[{}]", rows.join(",")))).unwrap();
    assert_eq!(peers.len(), MAX_PENDING_LAN_PEERS);

    // A 3-byte char makes the 256-byte cap fall mid-char: truncation
    // must back up to the boundary (255 bytes), never panic or record
    // an addr the parser would refuse whole.
    let mut peers = Vec::new();
    record_pending_peer(&mut peers, &[], &key_hex(41), &"€".repeat(200), NOW).unwrap();
    assert_eq!(peers[0].addr.len(), MAX_PENDING_ADDR_LEN - 1);
    let raw = serialize_pending_peers(&peers);
    assert_eq!(parse_pending_peers(Some(&raw)).unwrap(), peers);
}

#[test]
fn approve_and_reject_act_on_the_named_entry_and_prune_the_rest() {
    // Approving the second entry removes that entry (not the first)
    // and still prunes expired neighbours on the success path.
    let mut peers = vec![
        pending(51, NOW),
        pending(52, NOW),
        pending(53, NOW - PENDING_LAN_PEER_TTL_SECS),
    ];
    let mut pinned = Vec::new();
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &key_hex(52), NOW).unwrap(),
        ApproveOutcome::Approved
    );
    assert_eq!(peers, vec![pending(51, NOW)]);
    assert_eq!(pinned, vec![key_hex(52)]);

    // Same for reject: the named entry goes, expired neighbours are
    // pruned, live neighbours stay.
    let mut peers = vec![
        pending(54, NOW),
        pending(55, NOW),
        pending(56, NOW - PENDING_LAN_PEER_TTL_SECS),
    ];
    reject_pending_peer(&mut peers, &key_hex(55), NOW).unwrap();
    assert_eq!(peers, vec![pending(54, NOW)]);

    // Rejecting an expired entry is still a successful removal (the
    // operator's decision is recorded), not a NotPending refusal.
    let mut peers = vec![pending(57, NOW - PENDING_LAN_PEER_TTL_SECS)];
    reject_pending_peer(&mut peers, &key_hex(57), NOW).unwrap();
    assert!(peers.is_empty());
}

#[test]
fn refusal_paths_still_prune_and_already_pinned_drops_its_row() {
    // Unknown approve/reject refuse, but the expired evidence is
    // pruned on the way out so it cannot be waved through later.
    let expired = || pending(61, NOW - PENDING_LAN_PEER_TTL_SECS);
    let mut peers = vec![pending(62, NOW), expired()];
    let mut pinned = Vec::new();
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &key_hex(63), NOW).unwrap_err(),
        EnrolmentError::NotPending
    );
    assert_eq!(peers, vec![pending(62, NOW)]);

    let mut peers = vec![pending(62, NOW), expired()];
    assert_eq!(
        reject_pending_peer(&mut peers, &key_hex(63), NOW).unwrap_err(),
        EnrolmentError::NotPending
    );
    assert_eq!(peers, vec![pending(62, NOW)]);

    // Approving an already-pinned key drops its stale pending row
    // and prunes expired neighbours, without duplicating the pin.
    let mut peers = vec![pending(64, NOW), pending(62, NOW), expired()];
    let mut pinned = vec![key_hex(64)];
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &key_hex(64), NOW).unwrap(),
        ApproveOutcome::AlreadyPinned
    );
    assert_eq!(peers, vec![pending(62, NOW)]);
    assert_eq!(pinned, vec![key_hex(64)]);
}

#[test]
fn full_list_still_refreshes_and_expiry_beats_a_full_pin_list() {
    // A full pending list refuses NEW keys, but a returning known
    // device still refreshes its row instead of reading as Full.
    let mut peers: Vec<PendingLanPeer> = (0..MAX_PENDING_LAN_PEERS as u64)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&i.to_be_bytes());
            PendingLanPeer {
                key: hex::encode(bytes),
                first_seen: NOW,
                last_seen: NOW,
                addr: "a".into(),
            }
        })
        .collect();
    let known = peers[0].key.clone();
    assert_eq!(
        record_pending_peer(&mut peers, &[], &known, "b", NOW + 60).unwrap(),
        PendingRecordOutcome::Updated
    );
    assert_eq!(peers.len(), MAX_PENDING_LAN_PEERS);
    assert_eq!(peers[0].last_seen, NOW + 60);
    assert_eq!(peers[0].addr, "b");

    // An expired entry approved into a full pin list reports Expired
    // (and is pruned), not PinnedFull with the stale row kept.
    let mut peers = vec![pending(71, NOW - PENDING_LAN_PEER_TTL_SECS)];
    let mut pinned: Vec<String> = (0..MAX_PENDING_LAN_PEERS as u64)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&(i + 1).to_be_bytes());
            hex::encode(bytes)
        })
        .collect();
    assert_eq!(
        approve_pending_peer(&mut peers, &mut pinned, &key_hex(71), NOW).unwrap_err(),
        EnrolmentError::Expired
    );
    assert!(peers.is_empty(), "the expired entry is pruned");
    assert_eq!(pinned.len(), MAX_PENDING_LAN_PEERS);
}

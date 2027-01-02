//! Tests for table-lease announcement decisions (`lan_table_lease.rs`).
//!
//! The decision these pin: the tablet announces only lease transitions its
//! tracker replica accepts. The desktop server re-broadcasts raw uplink
//! frames to peers before judging them, so refused acquires and foreign
//! releases DO arrive here and must not reach the UI as holder changes.

use super::*;
use kasirmu_lan::TableClaimRequested;

const NOW_MS: u64 = 1_800_000_000_000;

fn lock_event(terminal_id: &str) -> TableSyncEvent {
    TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: "table-lease-1".to_string(),
        terminal_id: terminal_id.to_string(),
        terminal_label: None,
        held_cart_id: Some("cart-1".to_string()),
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-29T07:00:00Z".to_string(),
    })
}

fn lock_event_for(table_id: &str, terminal_id: &str, cart_id: &str) -> TableSyncEvent {
    TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: table_id.to_string(),
        terminal_id: terminal_id.to_string(),
        terminal_label: None,
        held_cart_id: Some(cart_id.to_string()),
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-29T07:00:00Z".to_string(),
    })
}

fn release_event(table_id: &str, terminal_id: &str) -> TableSyncEvent {
    TableSyncEvent::LockReleased(TableLockReleased {
        table_id: table_id.to_string(),
        terminal_id: terminal_id.to_string(),
        released_at: "2026-12-29T07:01:00Z".to_string(),
    })
}

fn discovered_lease(terminal_id: &str, expires_at_epoch_ms: u64) -> TableLease {
    TableLease {
        table_id: "table-lease-1".to_string(),
        terminal_id: terminal_id.to_string(),
        terminal_label: None,
        held_cart_id: Some("cart-1".to_string()),
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-29T07:00:00Z".to_string(),
        expires_at_epoch_ms,
    }
}

#[test]
fn conflicting_table_lock_is_not_announced_as_acquired() {
    // A refused acquire must not be announced: the floor plan would show
    // the refused terminal as holder while the desktop tracker (and the
    // discovery payload) still name the first terminal. The holder's own
    // renewal is still announced.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 1_000),
        None,
        "a refused acquire must not be announced to the UI"
    );
    let leases = tracker.active_leases(NOW_MS + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].terminal_id, "terminal-a");
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS + 2_000),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn non_owner_table_release_is_not_announced_as_released() {
    // A foreign or stale release must not clear the holder's conflict
    // warning on screen while the lease stays live in the tracker. The
    // holder's own release is announced and clears the lease, after which
    // another terminal may acquire.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-1", "terminal-b"),
            NOW_MS + 1_000,
        ),
        None,
        "a refused release must not be announced to the UI"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 1_000).len(),
        1,
        "the holder's lease survives a foreign release"
    );
    assert!(matches!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-1", "terminal-a"),
            NOW_MS + 2_000,
        ),
        Some(TableLeaseAnnouncement::Released(_))
    ));
    assert!(tracker.active_leases(NOW_MS + 2_000).is_empty());
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 3_000),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn release_keyed_by_held_cart_clears_the_tracked_lease() {
    // The tablet release door carries only the cart/tab id, while a claim
    // is keyed by the table id and names the cart in `held_cart_id`. A
    // holder release in that shape must still clear the replica; a
    // foreign release in the same shape must not. The announcement must
    // name the table that actually freed, not the cart key the frame
    // carried: the UI keys its table-to-lease mapping by table_id, so
    // announcing "cart-1" left that mapping stale while the tracker
    // freed "table-lease-1" (mirrors the desktop uplink arm).
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("cart-1", "terminal-b"),
            NOW_MS + 1_000,
        ),
        None,
        "a foreign cart-keyed release must not be announced"
    );
    assert_eq!(tracker.active_leases(NOW_MS + 1_000).len(), 1);
    match apply_table_lease_event(
        &mut tracker,
        &release_event("cart-1", "terminal-a"),
        NOW_MS + 2_000,
    ) {
        Some(TableLeaseAnnouncement::Released(rel)) => {
            assert_eq!(rel.table_id, "table-lease-1");
            assert_eq!(rel.terminal_id, "terminal-a");
        }
        other => panic!("expected the holder release to be announced, got {other:?}"),
    }
    assert!(tracker.active_leases(NOW_MS + 2_000).is_empty());
}

#[test]
fn discovery_snapshot_replaces_stale_replica_and_seeds_refusals() {
    // On reconnect the snapshot is authoritative: a lease this tablet
    // tracked before the drop but the desktop no longer holds must not
    // refuse the snapshot holder, the snapshot holder must then refuse a
    // rival, and the snapshot lease keeps its remaining ttl rather than
    // gaining a fresh one.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-stale"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let snapshot = vec![discovered_lease("terminal-a", NOW_MS + 60_000)];
    let announced = reconcile_discovered_leases(&mut tracker, &snapshot, NOW_MS + 1_000).acquired;
    assert_eq!(announced.len(), 1);
    assert_eq!(announced[0].terminal_id, "terminal-a");
    assert_eq!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 2_000),
        None,
        "the snapshot holder refuses a rival acquire"
    );
    // Remaining ttl: the lease dies at its snapshot expiry, not 300s after
    // the reconnect, so a rival may acquire once it lapses.
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 60_001),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn exactly_expired_snapshot_entry_is_skipped_without_seeding_the_tracker() {
    // Equality reaches the explicit zero-remaining-ttl guard, distinct from
    // the underflow path exercised by an expiry before the snapshot clock.
    let mut tracker = TableLeaseTracker::new();
    let expired = discovered_lease("terminal-a", NOW_MS);
    let outcome = reconcile_discovered_leases(&mut tracker, &[expired], NOW_MS);
    assert!(outcome.acquired.is_empty());
    assert!(outcome.released.is_empty());
    assert!(tracker.active_leases(NOW_MS).is_empty());
}

#[test]
fn expired_or_conflicting_snapshot_entries_are_not_announced() {
    // An already-expired snapshot lease announces nothing and seeds no
    // refusal; conflicting duplicates inside one snapshot refuse every
    // copy (the duplicate verdict below), rather than the first entry
    // winning by wire order as live frames do.
    let mut tracker = TableLeaseTracker::new();
    let snapshot = vec![
        discovered_lease("terminal-a", NOW_MS - 1),
        discovered_lease("terminal-b", NOW_MS + 60_000),
        discovered_lease("terminal-c", NOW_MS + 60_000),
    ];
    let announced = reconcile_discovered_leases(&mut tracker, &snapshot, NOW_MS).acquired;
    assert!(announced.is_empty());
    assert!(tracker.active_leases(NOW_MS).is_empty());
}

#[test]
fn non_lease_events_announce_nothing() {
    let mut tracker = TableLeaseTracker::new();
    let claim = TableSyncEvent::ClaimRequested(TableClaimRequested {
        table_id: "table-lease-1".to_string(),
        requester_terminal_id: "terminal-b".to_string(),
        requested_at: "2026-12-29T07:02:00Z".to_string(),
    });
    assert_eq!(apply_table_lease_event(&mut tracker, &claim, NOW_MS), None);
    assert!(tracker.active_leases(NOW_MS).is_empty());
}

#[test]
fn discovery_snapshot_announces_remaining_ttl_not_the_original_full_ttl() {
    // The snapshot lease is re-acquired with its remaining ttl so the
    // replica cannot extend it; the announcement must carry that same
    // remaining ttl, because the UI counts the announced `lease_ttl_ms`
    // from receipt. Announcing the original full ttl would keep the
    // conflict warning on screen long after the tracked lease lapses
    // (a phantom holder on a free table). A remaining ttl beyond the
    // tracker ceiling announces the clamped grant, not the raw span.
    let mut tracker = TableLeaseTracker::new();
    let mut far = discovered_lease("terminal-b", NOW_MS + 900_000);
    far.table_id = "table-lease-2".to_string();
    let snapshot = vec![discovered_lease("terminal-a", NOW_MS + 60_000), far];
    let announced = reconcile_discovered_leases(&mut tracker, &snapshot, NOW_MS + 1_000).acquired;
    assert_eq!(announced.len(), 2);
    let near = announced
        .iter()
        .find(|lease| lease.table_id == "table-lease-1")
        .expect("near-expiry snapshot lease announced");
    assert_eq!(
        near.lease_ttl_ms, 59_000,
        "announced ttl is the remaining ttl, not the original 300s"
    );
    assert_eq!(near.expires_at_epoch_ms, NOW_MS + 60_000);
    let far = announced
        .iter()
        .find(|lease| lease.table_id == "table-lease-2")
        .expect("far-expiry snapshot lease announced");
    assert_eq!(
        far.lease_ttl_ms, 600_000,
        "announced ttl is clamped to the tracker ceiling"
    );
    assert_eq!(far.expires_at_epoch_ms, NOW_MS + 1_000 + 600_000);
}

#[test]
fn cart_keyed_release_matching_two_tables_is_refused_as_ambiguous() {
    // One terminal can hold the same cart against two tables (the tab was
    // claimed again under a second table key without the first lease being
    // released). A cart-keyed release then names no single lease: picking
    // the first tracker match would free an arbitrary table (tracker
    // iteration order is hash order) and announce a release while the
    // other lease still refuses the next holder. Refuse the ambiguous
    // frame whole; a table-keyed release still clears its exact lease.
    let mut tracker = TableLeaseTracker::new();
    for table_id in ["table-lease-1", "table-lease-2"] {
        assert!(matches!(
            apply_table_lease_event(
                &mut tracker,
                &lock_event_for(table_id, "terminal-a", "cart-1"),
                NOW_MS,
            ),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }
    assert_eq!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("cart-1", "terminal-a"),
            NOW_MS + 1_000,
        ),
        None,
        "an ambiguous cart-keyed release must not be announced"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 1_000).len(),
        2,
        "an ambiguous cart-keyed release clears neither lease"
    );
    assert!(matches!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-1", "terminal-a"),
            NOW_MS + 2_000,
        ),
        Some(TableLeaseAnnouncement::Released(_))
    ));
    let leases = tracker.active_leases(NOW_MS + 2_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].table_id, "table-lease-2");
}

#[test]
fn cart_fallback_never_announces_a_release_for_a_live_foreign_table() {
    // `held_cart_id` is wire-supplied and unvalidated at acquire, so a
    // peer can claim its own table while naming the victim's table id as
    // its held cart. Its release frame for that id is refused exact
    // (foreign holder) but the cart fallback used to match the peer's
    // own lease, clear it, and announce Released for the victim's table
    // -- clearing the holder's conflict warning on screen while the
    // victim lease stays live. When the id names a live table lease,
    // the exact judgement stands and no cart reinterpretation happens.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert!(matches!(
        apply_table_lease_event(
            &mut tracker,
            &lock_event_for("table-lease-2", "terminal-b", "table-lease-1"),
            NOW_MS,
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-1", "terminal-b"),
            NOW_MS + 1_000,
        ),
        None,
        "a release naming a live foreign table must not be announced via the cart fallback"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 1_000).len(),
        2,
        "neither lease is cleared by the reinterpreted release"
    );
    // The peer can still release its own lease by its exact table key,
    // and the victim holder is untouched.
    assert!(matches!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-2", "terminal-b"),
            NOW_MS + 2_000,
        ),
        Some(TableLeaseAnnouncement::Released(_))
    ));
    let leases = tracker.active_leases(NOW_MS + 2_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].terminal_id, "terminal-a");
}

#[test]
fn discovery_snapshot_refuses_garbled_stamp_or_held_cart_leases() {
    // The direct receive arms refuse a garbled `acquired_at` (the
    // tracker ordering guards fail open against an unparseable epoch)
    // and a present-but-blank/padded `held_cart_id` (matched verbatim
    // downstream, so it squats uncheckably). A discovery snapshot is
    // equally wire-supplied: reconciling such entries installed and
    // announced a phantom holder refusing rivals until expiry, with
    // no cart-keyed release able to clear the garbled-cart lease.
    // Refuse those entries whole; a legitimate lease with an absent
    // cart still reconciles and announces.
    let mut garbled_stamp = discovered_lease("terminal-a", NOW_MS + 60_000);
    garbled_stamp.acquired_at = "not-a-stamp".to_string();
    let mut garbled_cart = discovered_lease("terminal-b", NOW_MS + 60_000);
    garbled_cart.table_id = "table-lease-2".to_string();
    garbled_cart.held_cart_id = Some(" cart-2 ".to_string());
    let mut legitimate = discovered_lease("terminal-c", NOW_MS + 60_000);
    legitimate.table_id = "table-lease-3".to_string();
    legitimate.held_cart_id = None;
    let snapshot = vec![garbled_stamp, garbled_cart, legitimate];
    let mut tracker = TableLeaseTracker::new();
    let announced = reconcile_discovered_leases(&mut tracker, &snapshot, NOW_MS).acquired;
    assert_eq!(announced.len(), 1, "only the legitimate lease announces");
    assert_eq!(announced[0].table_id, "table-lease-3");
    let leases = tracker.active_leases(NOW_MS);
    assert_eq!(leases.len(), 1, "garbled snapshot entries install nothing");
    assert_eq!(leases[0].terminal_id, "terminal-c");
    // The refused tables stay free for a real holder.
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-d"), NOW_MS + 1_000),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn garbled_terminal_label_drops_to_none_but_lease_still_holds() {
    // `terminal_label` is display-only: the UI names the holder from
    // it (`terminal_label || terminal_id`), and no tracker verdict
    // keys on it. A whitespace-only label is truthy in the UI, so
    // the conflict warning named an invisible holder staff cannot
    // find to ask or take over from; a control/newline label can
    // forge extra warning text. Refusing the lease whole over a
    // display field would be worse -- the table would read free
    // while the holder edits, inviting the duplicate edit the lease
    // exists to prevent. So a present-but-blank/padded/control
    // label drops to absent (the UI falls back to `terminal_id`),
    // the lease still installs and refuses rivals, and a
    // legitimate interior-whitespace label survives verbatim.
    let mut tracker = TableLeaseTracker::new();
    let mut blank = lock_event("terminal-a");
    if let TableSyncEvent::LockAcquired(lock) = &mut blank {
        lock.terminal_label = Some("   ".to_string());
    }
    let announced = apply_table_lease_event(&mut tracker, &blank, NOW_MS);
    let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
        panic!("a garbled label must not refuse the lease");
    };
    assert_eq!(lock.terminal_label, None, "blank label drops to absent");
    assert_eq!(tracker.active_leases(NOW_MS)[0].terminal_label, None);
    assert_eq!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 1_000),
        None,
        "the cleaned lease still refuses a rival"
    );

    // Same rule on the discovery snapshot, and a real label is kept.
    let mut control = discovered_lease("terminal-c", NOW_MS + 60_000);
    control.terminal_label = Some("Counter\n1 is free".to_string());
    let mut legitimate = discovered_lease("terminal-d", NOW_MS + 60_000);
    legitimate.table_id = "table-lease-2".to_string();
    legitimate.terminal_label = Some("Waiter Tablet 1".to_string());
    let mut snapshot_tracker = TableLeaseTracker::new();
    let announced =
        reconcile_discovered_leases(&mut snapshot_tracker, &[control, legitimate], NOW_MS).acquired;
    assert_eq!(announced.len(), 2, "both snapshot leases still hold");
    assert_eq!(announced[0].terminal_label, None, "control label drops");
    assert_eq!(
        announced[1].terminal_label.as_deref(),
        Some("Waiter Tablet 1"),
        "a legitimate label survives verbatim"
    );
    let held = snapshot_tracker.active_leases(NOW_MS);
    assert_eq!(held.len(), 2);
    assert!(
        held.iter()
            .all(|lease| lease.terminal_label.as_deref() != Some("Counter\n1 is free")),
        "the tracker replica never stores the garbled label"
    );
}

#[test]
fn announced_lease_ttl_matches_the_granted_lease() {
    // The announcement is what the UI counts the conflict warning
    // from, so it must carry the ttl the tracker actually granted,
    // not the wire value: a zero ttl states no duration and the
    // tracker defaults it, and an over-long ttl clamps to the
    // remote ceiling. Announcing the raw wire value disagreed with
    // the installed lease in both directions -- zero announced a
    // lease already lapsed while the replica still refused rivals,
    // and a huge ttl announced a phantom holder long after the
    // replica lease lapses. The discovery arm already announces
    // the granted ttl; the live arm must match it.
    for (wire_ttl_ms, granted_ttl_ms) in [(0, 300_000), (u64::MAX, 600_000)] {
        let mut tracker = TableLeaseTracker::new();
        let mut event = lock_event("terminal-a");
        if let TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.lease_ttl_ms = wire_ttl_ms;
        }
        let announced = apply_table_lease_event(&mut tracker, &event, NOW_MS);
        let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
            panic!("a normalised ttl must not refuse the lease");
        };
        assert_eq!(
            lock.lease_ttl_ms, granted_ttl_ms,
            "announced ttl must be the granted ttl for wire ttl {wire_ttl_ms}"
        );
        let held = tracker.active_leases(NOW_MS);
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].lease_ttl_ms, granted_ttl_ms);
        assert_eq!(held[0].expires_at_epoch_ms, NOW_MS + granted_ttl_ms);
    }
}

#[test]
fn garbled_label_renewal_drops_label_but_keeps_lease_and_granted_ttl() {
    // Renewal is the re-broadcast shape: the holder re-announces the
    // same lease (equal stamp, heartbeat resend) and the replica
    // replaces the stored lease wholesale. A garbled label arriving
    // on that renewal must not resurrect in the stored lease or the
    // announcement just because a legitimate label was there before,
    // and the announced ttl must stay the granted ttl (zero defaults,
    // over-long clamps), not the wire value. The lease itself still
    // holds and refuses rivals throughout.
    let mut tracker = TableLeaseTracker::new();
    let mut acquire = lock_event("terminal-a");
    if let TableSyncEvent::LockAcquired(lock) = &mut acquire {
        lock.terminal_label = Some("Waiter Tablet 1".to_string());
    }
    let announced = apply_table_lease_event(&mut tracker, &acquire, NOW_MS);
    let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
        panic!("the initial acquire must be announced");
    };
    assert_eq!(lock.terminal_label.as_deref(), Some("Waiter Tablet 1"));

    for (offset_ms, garbled, wire_ttl_ms, granted_ttl_ms) in [
        (1_000, "Counter\n1 is free", u64::MAX, 600_000),
        (2_000, "   ", 0, 300_000),
    ] {
        let mut renewal = lock_event("terminal-a");
        if let TableSyncEvent::LockAcquired(lock) = &mut renewal {
            lock.terminal_label = Some(garbled.to_string());
            lock.lease_ttl_ms = wire_ttl_ms;
        }
        let announced = apply_table_lease_event(&mut tracker, &renewal, NOW_MS + offset_ms);
        let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
            panic!("a garbled label must not refuse the renewal");
        };
        assert_eq!(
            lock.terminal_label, None,
            "renewal garbled label drops to absent, not the prior label"
        );
        assert_eq!(
            lock.lease_ttl_ms, granted_ttl_ms,
            "renewal announces the granted ttl, not wire ttl {wire_ttl_ms}"
        );
        let held = tracker.active_leases(NOW_MS + offset_ms);
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].terminal_label, None);
        assert_eq!(held[0].lease_ttl_ms, granted_ttl_ms);
        assert_eq!(
            held[0].expires_at_epoch_ms,
            NOW_MS + offset_ms + granted_ttl_ms
        );
        assert_eq!(
            apply_table_lease_event(
                &mut tracker,
                &lock_event("terminal-b"),
                NOW_MS + offset_ms + 1,
            ),
            None,
            "the renewed lease still refuses a rival"
        );
    }
}

#[test]
fn unbelievable_acquire_stamp_is_refused_whole_and_table_stays_free() {
    // NOW_MS is 2027-01-15T08:00:00Z. A parseable stamp far ahead of
    // this clock (or before the 2000 floor) installs an epoch the
    // holder's real-stamped renewal and release both lose against,
    // wedging the table to TTL -- the desktop uplink arm refuses
    // such stamps whole (300s skew tolerance); the replica must too.
    // A stamp inside the tolerance is legitimate clock skew.
    for acquired_at in ["9999-01-01T00:00:00Z", "1999-12-31T23:59:59Z"] {
        let mut tracker = TableLeaseTracker::new();
        let TableSyncEvent::LockAcquired(mut lock) = lock_event("terminal-a") else {
            panic!("lock_event builds an acquire");
        };
        lock.acquired_at = acquired_at.to_string();
        assert_eq!(
            apply_table_lease_event(&mut tracker, &TableSyncEvent::LockAcquired(lock), NOW_MS),
            None,
            "acquire stamped {acquired_at} must not announce"
        );
        assert!(
            tracker.active_leases(NOW_MS).is_empty(),
            "acquire stamped {acquired_at} installs nothing"
        );
        assert!(matches!(
            apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 1_000),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }
    let mut tracker = TableLeaseTracker::new();
    let TableSyncEvent::LockAcquired(mut lock) = lock_event("terminal-a") else {
        panic!("lock_event builds an acquire");
    };
    lock.acquired_at = "2027-01-15T08:05:00Z".to_string();
    assert!(
        matches!(
            apply_table_lease_event(&mut tracker, &TableSyncEvent::LockAcquired(lock), NOW_MS),
            Some(TableLeaseAnnouncement::Acquired(_))
        ),
        "a stamp exactly at the 300s skew bound still acquires"
    );
}

#[test]
fn future_dated_release_does_not_clear_the_lease() {
    // A release stamped far in the future never predates any epoch,
    // so replayed after the holder re-claims it would clear the
    // newer lease mid-edit. Refuse it whole; the holder's
    // real-stamped release still clears.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let future_release = TableSyncEvent::LockReleased(TableLockReleased {
        table_id: "table-lease-1".to_string(),
        terminal_id: "terminal-a".to_string(),
        released_at: "9999-01-01T00:00:00Z".to_string(),
    });
    assert_eq!(
        apply_table_lease_event(&mut tracker, &future_release, NOW_MS + 1_000),
        None,
        "a future-dated release must not announce"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 1_000).len(),
        1,
        "the lease survives a future-dated release"
    );
    assert!(matches!(
        apply_table_lease_event(
            &mut tracker,
            &release_event("table-lease-1", "terminal-a"),
            NOW_MS + 2_000,
        ),
        Some(TableLeaseAnnouncement::Released(_))
    ));
}

#[test]
fn discovery_snapshot_refuses_future_dated_lease() {
    // Same bound on the snapshot door: a future-stamped entry would
    // install the wedged epoch at (re)connect and announce a holder
    // whose real renewal/release then lose against it.
    let mut future = discovered_lease("terminal-a", NOW_MS + 60_000);
    future.acquired_at = "9999-01-01T00:00:00Z".to_string();
    let mut tracker = TableLeaseTracker::new();
    let announced = reconcile_discovered_leases(&mut tracker, &[future], NOW_MS).acquired;
    assert!(
        announced.is_empty(),
        "future-stamped snapshot entry announces nothing"
    );
    assert!(
        tracker.active_leases(NOW_MS).is_empty(),
        "future-stamped snapshot entry installs nothing"
    );
}

#[test]
fn direct_acquire_with_garbled_held_cart_is_refused_whole() {
    // The discovery arm refuses a present-but-blank/padded/control
    // `held_cart_id` because it is matched verbatim downstream: such
    // a lease squats uncheckably, with no cart-keyed release able to
    // clear it (the release door names the trimmed cart). The direct
    // receive arm carried no such gate, so the same frame arriving
    // live installed and announced the phantom holder, refusing
    // rivals until TTL expiry. Refuse it whole, exactly as the
    // snapshot arm does; an absent cart stays legitimate.
    for garbled in ["", "   ", " cart-1 ", "cart-\u{7}1"] {
        let mut tracker = TableLeaseTracker::new();
        assert_eq!(
            apply_table_lease_event(
                &mut tracker,
                &lock_event_for("table-lease-1", "terminal-a", garbled),
                NOW_MS,
            ),
            None,
            "garbled held_cart_id {garbled:?} must not announce"
        );
        assert!(
            tracker.active_leases(NOW_MS).is_empty(),
            "garbled held_cart_id {garbled:?} must install nothing"
        );
        // The table stays free for a real holder.
        assert!(matches!(
            apply_table_lease_event(&mut tracker, &lock_event("terminal-b"), NOW_MS + 1_000),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }
    let mut tracker = TableLeaseTracker::new();
    let mut absent = lock_event("terminal-a");
    if let TableSyncEvent::LockAcquired(lock) = &mut absent {
        lock.held_cart_id = None;
    }
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &absent, NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn discovery_snapshot_announces_release_of_lease_gone_while_disconnected() {
    // A lease announced before the drop, then released or expired on the
    // desktop while this tablet was disconnected, is absent from the
    // reconnect snapshot. Reconcile replaced the replica but announced
    // only snapshot acquires, so the UI kept the phantom holder (and its
    // conflict warning) until the announced TTL ran out, up to ten
    // minutes after the table actually freed. The snapshot is
    // authoritative: a previously active lease it no longer carries
    // must announce its release, naming the old holder so the UI
    // owner check clears exactly that entry. A lease the snapshot
    // still carries (same table, holder and cart) announces no
    // release, only its refreshed acquire.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut kept = discovered_lease("terminal-b", NOW_MS + 120_000);
    kept.table_id = "table-lease-2".to_string();
    kept.held_cart_id = Some("cart-2".to_string());
    let first = reconcile_discovered_leases(&mut tracker, &[kept.clone()], NOW_MS + 1_000);
    assert_eq!(first.acquired.len(), 1);
    assert_eq!(
        first.released.len(),
        1,
        "the vanished lease must announce its release"
    );
    assert_eq!(first.released[0].table_id, "table-lease-1");
    assert_eq!(first.released[0].terminal_id, "terminal-a");
    assert!(
        foundation::timestamp::parse_stamp(&first.released[0].released_at).is_some(),
        "the announced release carries a parseable stamp"
    );
    let second = reconcile_discovered_leases(&mut tracker, &[kept], NOW_MS + 2_000);
    assert_eq!(second.acquired.len(), 1);
    assert!(
        second.released.is_empty(),
        "a lease the snapshot still carries announces no release"
    );
}

#[test]
fn discovery_snapshot_refuses_duplicated_table_lease_ids_per_id() {
    // The snapshot is one capture of the desktop tracker, whose leases
    // are keyed by table_id, so one table appearing twice is wire
    // drift or a forged cleartext batch -- the same duplicate verdict
    // the KDS queue and table snapshots already reach. Applying the
    // copies sequentially had no sound winner: rival holders were
    // decided by wire order alone (first copy installed, second
    // refused as a conflict), and same-holder copies naming different
    // carts both announced, the tracker ending on the second cart
    // while the UI was told about both. Refusing every copy keeps
    // the table free in the replica and announces the previous
    // holder's release; an unambiguous lease beside them still lands.
    // A copy already refused on its own (expired here) does not
    // incriminate its clean twin.
    let mut tracker = TableLeaseTracker::new();
    assert!(matches!(
        apply_table_lease_event(&mut tracker, &lock_event("terminal-a"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let rival = discovered_lease("terminal-b", NOW_MS + 120_000);
    let mut rival_cart = discovered_lease("terminal-b", NOW_MS + 120_000);
    rival_cart.held_cart_id = Some("cart-9".to_string());
    let mut clean = discovered_lease("terminal-c", NOW_MS + 120_000);
    clean.table_id = "table-lease-2".to_string();
    clean.held_cart_id = Some("cart-2".to_string());
    let outcome =
        reconcile_discovered_leases(&mut tracker, &[rival, rival_cart, clean], NOW_MS + 1_000);
    assert_eq!(
        outcome.acquired.len(),
        1,
        "both duplicated copies refuse; the unambiguous lease lands"
    );
    assert_eq!(outcome.acquired[0].table_id, "table-lease-2");
    assert_eq!(
        outcome.released.len(),
        1,
        "the previous holder of the duplicated table announces released"
    );
    assert_eq!(outcome.released[0].terminal_id, "terminal-a");
    assert!(
        tracker
            .active_leases(NOW_MS + 1_000)
            .iter()
            .all(|lease| lease.table_id != "table-lease-1"),
        "no duplicated copy installs in the replica"
    );

    // An expired copy is refused on its own and does not incriminate
    // its clean twin.
    let expired = discovered_lease("terminal-b", NOW_MS + 500);
    let clean_twin = discovered_lease("terminal-b", NOW_MS + 120_000);
    let outcome = reconcile_discovered_leases(&mut tracker, &[expired, clean_twin], NOW_MS + 1_000);
    assert_eq!(outcome.acquired.len(), 1);
    assert_eq!(outcome.acquired[0].terminal_id, "terminal-b");
}

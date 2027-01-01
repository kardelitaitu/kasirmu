use super::*;

fn sample_table() -> Table {
    Table {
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
        created_at: "2026-10-06T00:00:00Z".into(),
        updated_at: "2026-10-06T01:00:00Z".into(),
    }
}

#[test]
fn table_sync_event_serialisation_matches_tag_prefix() {
    let event = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: sample_table(),
        occurred_at: "2026-10-06T01:00:00Z".into(),
    });

    let json = serde_json::to_string(&event).unwrap();
    assert!(
        json.starts_with(TABLE_EVENT_TAG_PREFIX),
        "serialized JSON {json} must start with {TABLE_EVENT_TAG_PREFIX}"
    );

    let deserialized: TableSyncEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(deserialized.tag(), EVENT_TABLE_STATUS_CHANGED);
    match deserialized {
        TableSyncEvent::StatusChanged(sc) => {
            assert_eq!(sc.table.id, "tbl-1");
            assert_eq!(sc.table.status, "occupied");
            assert_eq!(sc.occurred_at, "2026-10-06T01:00:00Z");
        }
        _ => panic!("expected StatusChanged variant"),
    }
}

#[test]
fn table_sync_handler_broadcasts_json() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = TableSyncHandler { tx };

    let event = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: sample_table(),
        occurred_at: "2026-10-06T01:00:00Z".into(),
    });

    handler.handle(&event).unwrap();

    let received = rx.try_recv().unwrap();
    assert!(received.contains("\"table.status_changed\""));
    assert!(received.contains("\"tbl-1\""));
    assert!(received.contains("\"occupied\""));
}

fn table_lock(table_id: &str, terminal_id: &str) -> TableLockAcquired {
    TableLockAcquired {
        table_id: table_id.into(),
        terminal_id: terminal_id.into(),
        terminal_label: None,
        held_cart_id: None,
        lease_ttl_ms: DEFAULT_TABLE_LEASE_TTL_MS,
        acquired_at: "2026-12-24T00:00:00Z".into(),
    }
}

#[test]
fn table_lock_acquired_and_released_serde_roundtrip() {
    let acquire_event = TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: "tbl-5".into(),
        terminal_id: "tablet-waiter-1".into(),
        terminal_label: Some("Waiter Tablet 1".into()),
        held_cart_id: Some("cart-77".into()),
        lease_ttl_ms: 180_000,
        acquired_at: "2026-10-07T03:50:00Z".into(),
    });

    let json = serde_json::to_string(&acquire_event).unwrap();
    assert!(json.starts_with(TABLE_EVENT_TAG_PREFIX));
    assert!(json.contains("table.lock_acquired"));
    assert!(json.contains("Waiter Tablet 1"));

    let back: TableSyncEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(back.tag(), EVENT_TABLE_LOCK_ACQUIRED);
    match back {
        TableSyncEvent::LockAcquired(acq) => {
            assert_eq!(acq.table_id, "tbl-5");
            assert_eq!(acq.terminal_id, "tablet-waiter-1");
            assert_eq!(acq.lease_ttl_ms, 180_000);
        }
        _ => panic!("wrong variant"),
    }

    let release_event = TableSyncEvent::LockReleased(TableLockReleased {
        table_id: "tbl-5".into(),
        terminal_id: "tablet-waiter-1".into(),
        released_at: "2026-10-07T03:52:00Z".into(),
    });
    let json_rel = serde_json::to_string(&release_event).unwrap();
    assert!(json_rel.starts_with(TABLE_EVENT_TAG_PREFIX));
    assert!(json_rel.contains("table.lock_released"));

    let claim_event = TableSyncEvent::ClaimRequested(TableClaimRequested {
        table_id: "tbl-5".into(),
        requester_terminal_id: "pos-counter".into(),
        requested_at: "2026-10-07T03:51:00Z".into(),
    });
    let json_claim = serde_json::to_string(&claim_event).unwrap();
    assert!(json_claim.starts_with(TABLE_EVENT_TAG_PREFIX));
    assert!(json_claim.contains("table.claim_requested"));
}

#[test]
fn table_lease_tracker_acquire_conflict_and_expiration() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000;

    let acq = TableLockAcquired {
        table_id: "tbl-10".into(),
        terminal_id: "tablet-a".into(),
        terminal_label: Some("Tablet A".into()),
        held_cart_id: None,
        lease_ttl_ms: 60_000,
        acquired_at: "2026-10-07T03:50:00Z".into(),
    };

    // Initial acquire succeeds
    let lease = tracker
        .try_acquire(acq.clone(), now)
        .expect("acquire should succeed");
    assert_eq!(lease.expires_at_epoch_ms, now + 60_000);
    assert_eq!(tracker.active_leases(now).len(), 1);

    // Another terminal attempts to acquire before expiration -> conflict
    let acq_b = TableLockAcquired {
        table_id: "tbl-10".into(),
        terminal_id: "tablet-b".into(),
        terminal_label: Some("Tablet B".into()),
        held_cart_id: None,
        lease_ttl_ms: 60_000,
        acquired_at: "2026-10-07T03:50:30Z".into(),
    };
    let conflict = tracker
        .try_acquire(acq_b.clone(), now + 30_000)
        .expect_err("should conflict");
    assert_eq!(conflict.terminal_id, "tablet-a");

    // Same terminal renews -> succeeds
    let renewed = tracker
        .try_acquire(acq, now + 30_000)
        .expect("renew should succeed");
    assert_eq!(renewed.expires_at_epoch_ms, now + 30_000 + 60_000);

    // Wrong terminal cannot release
    let fake_release = TableLockReleased {
        table_id: "tbl-10".into(),
        terminal_id: "tablet-b".into(),
        released_at: "2026-10-07T03:51:00Z".into(),
    };
    assert!(!tracker.release(&fake_release));
    assert!(tracker.get_lease("tbl-10", now + 30_000).is_some());

    // Correct terminal releases
    let real_release = TableLockReleased {
        table_id: "tbl-10".into(),
        terminal_id: "tablet-a".into(),
        released_at: "2026-10-07T03:51:00Z".into(),
    };
    assert!(tracker.release(&real_release));
    assert!(tracker.get_lease("tbl-10", now + 30_000).is_none());

    // Terminal B can now acquire
    let granted_b = tracker
        .try_acquire(acq_b, now + 35_000)
        .expect("now B should succeed");
    assert_eq!(granted_b.terminal_id, "tablet-b");

    // After TTL passes, lease expires automatically
    assert!(tracker.get_lease("tbl-10", now + 35_000 + 70_000).is_none());
    assert_eq!(tracker.active_leases(now + 35_000 + 70_000).len(), 0);
}

/// LANTBL-LEASE-TTL-UNBOUNDED-01: a wire-supplied TTL cannot mint a permanent lock.
///
/// `lease_ttl_ms` used to be used as-is, so `u64::MAX` saturated the expiry to
/// `u64::MAX`: `prune_expired` never removed the lease, and every other terminal was
/// refused on that table for the life of the database — a phantom lock that was also
/// re-broadcast and served in discovery.
#[test]
fn an_over_long_lease_ttl_is_clamped_and_still_expires() {
    let mut tracker = TableLeaseTracker::default();
    let now = 1_000_000u64;
    let mut lock = table_lock("t-1", "term-a");
    lock.lease_ttl_ms = u64::MAX;

    let lease = tracker.try_acquire(lock, now).expect("first acquisition");
    assert_eq!(
        lease.expires_at_epoch_ms,
        now + MAX_REMOTE_LEASE_TTL_MS,
        "the expiry must be the clamped TTL, not a saturated u64::MAX"
    );
    assert_eq!(
        lease.lease_ttl_ms, MAX_REMOTE_LEASE_TTL_MS,
        "the lease must report the TTL it actually holds"
    );

    // Just past the clamp the table is reclaimable by another terminal — the
    // property the phantom lock destroyed.
    let later = now + MAX_REMOTE_LEASE_TTL_MS + 1;
    assert!(
        tracker.get_lease("t-1", later).is_none(),
        "the clamped lease must expire"
    );
    let mut other = table_lock("t-1", "term-b");
    other.lease_ttl_ms = DEFAULT_TABLE_LEASE_TTL_MS;
    tracker
        .try_acquire(other, later)
        .expect("the table must be reclaimable after the clamp expires");
}

/// The clamp must not touch a legitimate lease: the default 5-minute TTL is stored as
/// asked, so the heartbeat cadence the terminals rely on is unchanged.
#[test]
fn a_normal_lease_ttl_is_kept_as_requested() {
    let mut tracker = TableLeaseTracker::default();
    let now = 1_000_000u64;
    let lease = tracker
        .try_acquire(table_lock("t-2", "term-a"), now)
        .expect("first acquisition");
    assert_eq!(lease.lease_ttl_ms, DEFAULT_TABLE_LEASE_TTL_MS);
    assert_eq!(lease.expires_at_epoch_ms, now + DEFAULT_TABLE_LEASE_TTL_MS);
}

/// A missing `lease_ttl_ms` on the wire takes the documented default (the
/// serde default fn), so an older peer that never sends the field still
/// mints a five-minute lease rather than a zero-length one.
#[test]
fn a_missing_lease_ttl_deserialises_to_the_default() {
    let lock: TableLockAcquired = serde_json::from_str(
        r#"{"table_id":"t-1","terminal_id":"term-a","acquired_at":"2026-12-25T00:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(lock.lease_ttl_ms, DEFAULT_TABLE_LEASE_TTL_MS);
    assert_eq!(default_lease_ttl(), DEFAULT_TABLE_LEASE_TTL_MS);
}

/// An explicit `lease_ttl_ms: 0` is wire-supplied nonsense of the same
/// family as the clamped `u64::MAX`: it used to return `Ok` for a lease
/// that was already expired at the instant it was granted
/// (`expires_at == now`, and every reader filters `expires_at > now`), so
/// the claiming terminal believed it held the table while every peer saw
/// it as free. Zero means "no duration stated", exactly like a missing
/// field, so it takes the default.
#[test]
fn a_zero_lease_ttl_takes_the_default_instead_of_expiring_instantly() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    let mut lock = table_lock("t-zero", "term-a");
    lock.lease_ttl_ms = 0;
    let lease = tracker.try_acquire(lock, now).expect("acquire");
    assert_eq!(lease.lease_ttl_ms, DEFAULT_TABLE_LEASE_TTL_MS);
    assert_eq!(lease.expires_at_epoch_ms, now + DEFAULT_TABLE_LEASE_TTL_MS);
    assert!(
        tracker.get_lease("t-zero", now).is_some(),
        "a granted lease must be visible to its holder at grant time"
    );
    // And it really holds against another terminal.
    assert!(
        tracker
            .try_acquire(table_lock("t-zero", "term-b"), now + 1)
            .is_err()
    );
}

/// Expiry is exclusive: at `now == expires_at` the lease is already gone
/// for readers, the active list, prune, and a rival acquisition.
#[test]
fn a_lease_is_expired_at_its_exact_expiry_instant() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    let mut lock = table_lock("t-exact", "term-a");
    lock.lease_ttl_ms = 60_000;
    tracker.try_acquire(lock, now).unwrap();
    let expiry = now + 60_000;
    assert!(tracker.get_lease("t-exact", expiry - 1).is_some());
    assert!(tracker.get_lease("t-exact", expiry).is_none());
    assert_eq!(tracker.active_leases(expiry).len(), 0);
    let mut pruned = tracker.clone();
    pruned.prune_expired(expiry);
    assert!(
        pruned.active_leases(expiry - 1).is_empty(),
        "prune at the boundary removes the lease outright"
    );
    // A rival acquiring at the exact expiry instant wins the table.
    let granted = tracker
        .try_acquire(table_lock("t-exact", "term-b"), expiry)
        .expect("expired at the boundary means reclaimable");
    assert_eq!(granted.terminal_id, "term-b");
}

/// Renewal by the holder replaces label/cart/expiry wholesale; a refused
/// rival attempt leaves the held lease untouched.
#[test]
fn renewal_replaces_lease_fields_and_conflict_changes_nothing() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    tracker
        .try_acquire(table_lock("t-renew", "term-a"), now)
        .unwrap();

    let mut rival = table_lock("t-renew", "term-b");
    rival.terminal_label = Some("Rival".into());
    assert!(tracker.try_acquire(rival, now + 1_000).is_err());
    let held = tracker.get_lease("t-renew", now + 1_000).unwrap();
    assert_eq!(held.terminal_id, "term-a");
    assert_eq!(held.terminal_label, None);

    let mut renew = table_lock("t-renew", "term-a");
    renew.terminal_label = Some("Tablet A".into());
    renew.held_cart_id = Some("cart-9".into());
    renew.lease_ttl_ms = 120_000;
    let renewed = tracker.try_acquire(renew, now + 2_000).unwrap();
    assert_eq!(renewed.terminal_label.as_deref(), Some("Tablet A"));
    assert_eq!(renewed.held_cart_id.as_deref(), Some("cart-9"));
    assert_eq!(renewed.expires_at_epoch_ms, now + 2_000 + 120_000);
    assert_eq!(tracker.active_leases(now + 2_000).len(), 1);
}

/// `force_release` is the manager-override path: it removes whoever holds
/// the lease and reports what it removed; an unknown table is `None`.
#[test]
fn force_release_removes_any_holder_and_reports_it() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    assert!(tracker.force_release("t-none").is_none());
    tracker
        .try_acquire(table_lock("t-force", "term-a"), now)
        .unwrap();
    let removed = tracker.force_release("t-force").expect("held lease");
    assert_eq!(removed.terminal_id, "term-a");
    assert!(tracker.get_lease("t-force", now).is_none());
    assert!(
        tracker.force_release("t-force").is_none(),
        "second force is a no-op"
    );
    // The table is immediately claimable by anyone.
    tracker
        .try_acquire(table_lock("t-force", "term-b"), now)
        .unwrap();
}

/// Pin: `release` carries no clock, so releasing an expired-but-unpruned
/// lease still returns `true` and cleans the entry up. Callers ignore the
/// boolean on the wire path and broadcast the release either way, so this
/// is harmless cleanup, not a phantom hold.
#[test]
fn releasing_an_expired_unpruned_lease_still_cleans_it_up() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    let mut lock = table_lock("t-stale", "term-a");
    lock.lease_ttl_ms = 1_000;
    tracker.try_acquire(lock, now).unwrap();
    // Long past expiry, but nothing pruned it (no acquire since).
    assert!(tracker.get_lease("t-stale", now + 999_999).is_none());
    let release = TableLockReleased {
        table_id: "t-stale".into(),
        terminal_id: "term-a".into(),
        released_at: "2026-12-25T01:00:00Z".into(),
    };
    assert!(
        tracker.release(&release),
        "holder release cleans up even when expired"
    );
    assert!(!tracker.release(&release), "and only once");
    // Wrong holder and unknown table both refuse.
    tracker
        .try_acquire(table_lock("t-stale", "term-a"), now)
        .unwrap();
    let wrong = TableLockReleased {
        terminal_id: "term-b".into(),
        ..release.clone()
    };
    assert!(!tracker.release(&wrong));
    assert!(tracker.get_lease("t-stale", now).is_some());
}

/// A lease naming no terminal is a shared identity, not a holder: the
/// uplink gate treats an empty `terminal_id` claim as claiming nothing,
/// so an unbound peer could acquire under `""`, block every real
/// terminal on that table, and renew or release it from any other
/// empty-claim connection. The tracker is the last door every replica
/// (desktop, tablet, discovery snapshot) shares, so it must refuse a
/// blank/padded table or terminal identity outright and store nothing.
/// A human table name with interior whitespace stays legitimate: the
/// claim doors key leases by `table_number` (e.g. "Table 1").
#[test]
fn a_lease_with_no_terminal_identity_is_refused_and_blocks_nobody() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;

    assert!(
        tracker
            .try_acquire(table_lock("tbl-blank", ""), now)
            .is_err(),
        "empty terminal_id must not be granted a lease"
    );
    assert!(tracker.get_lease("tbl-blank", now).is_none());
    assert!(tracker.active_leases(now).is_empty());

    // The refused phantom blocks nobody: a real terminal claims the
    // same table immediately, and an empty-claim release cannot
    // clear that real holder.
    tracker
        .try_acquire(table_lock("tbl-blank", "term-b"), now)
        .expect("real terminal acquires after refused phantom");
    let blank_release = TableLockReleased {
        table_id: "tbl-blank".into(),
        terminal_id: String::default(),
        released_at: "2026-12-30T00:00:00Z".into(),
    };
    assert!(!tracker.release(&blank_release));
    assert_eq!(
        tracker
            .get_lease("tbl-blank", now)
            .map(|lease| lease.terminal_id.as_str()),
        Some("term-b")
    );

    // Padded spellings name a distinct key no producer door mints;
    // blank table ids name no table at all.
    for lock in [
        table_lock("tbl-padded", " term-c "),
        table_lock("", "term-a"),
        table_lock(" tbl-padded ", "term-a"),
        table_lock("   ", "term-a"),
    ] {
        let table_id = lock.table_id.clone();
        assert!(
            tracker.try_acquire(lock, now).is_err(),
            "malformed lease identity for {table_id:?} must be refused"
        );
        assert!(tracker.get_lease(&table_id, now).is_none());
    }

    // Interior whitespace is a real table name, not padding.
    tracker
        .try_acquire(table_lock("Table 1", "term-a"), now)
        .expect("human table name still acquires");
}

/// Failure injection (replay): a release frame from a PRIOR lease epoch
/// must not evict the holder's newer lease. The uplink queue survives
/// reconnects (client.rs mpsc is created once and carried across
/// connections), so a release queued before a drop can be delivered
/// after the same terminal re-claimed the table for a new bill.
/// `release` matched only table+terminal and never compared
/// `released_at` against the current lease's `acquired_at`, so the
/// stale replay freed the table mid-edit and a rival could claim it,
/// leaving two terminals editing one bill. Both stamps come from the
/// same terminal's clock, so ordering them needs no cross-terminal
/// clock agreement.
#[test]
fn a_stale_release_replay_does_not_evict_the_newer_lease() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;

    // Epoch 1: claim and release.
    let mut epoch1 = table_lock("tbl-replay", "term-a");
    epoch1.held_cart_id = Some("cart-1".into());
    epoch1.acquired_at = "2026-12-30T03:00:00.000Z".into();
    tracker.try_acquire(epoch1, now).unwrap();
    let epoch1_release = TableLockReleased {
        table_id: "tbl-replay".into(),
        terminal_id: "term-a".into(),
        released_at: "2026-12-30T03:01:00.000Z".into(),
    };
    assert!(tracker.release(&epoch1_release));

    // Epoch 2: same terminal re-claims for a new bill.
    let mut epoch2 = table_lock("tbl-replay", "term-a");
    epoch2.held_cart_id = Some("cart-2".into());
    epoch2.acquired_at = "2026-12-30T03:02:00.000Z".into();
    tracker.try_acquire(epoch2, now + 120_000).unwrap();

    // The epoch-1 release is redelivered (stale uplink queue flush).
    assert!(
        !tracker.release(&epoch1_release),
        "a release stamped before the current lease was acquired is a stale replay"
    );
    let held = tracker
        .get_lease("tbl-replay", now + 120_000)
        .expect("the newer lease must survive the stale release");
    assert_eq!(held.held_cart_id.as_deref(), Some("cart-2"));
    assert_eq!(held.acquired_at, "2026-12-30T03:02:00.000Z");

    // A release stamped after the current acquisition still works.
    let epoch2_release = TableLockReleased {
        released_at: "2026-12-30T03:03:00.000Z".into(),
        ..epoch1_release
    };
    assert!(tracker.release(&epoch2_release));
    assert!(tracker.get_lease("tbl-replay", now + 120_000).is_none());
}

/// Failure injection (replay), acquire twin: a claim frame from a prior
/// epoch redelivered over the current lease must not overwrite it.
/// `try_acquire` replaced the holder's lease wholesale, so the stale
/// frame re-pointed the lease at the settled cart and could shorten
/// its expiry to the old frame's TTL. The stale frame below is spelled
/// with a UTC offset that sorts AFTER the current stamp as text but is
/// the earlier instant, so a lexical comparison would miss it; stamps
/// must be ordered as instants. An equal-stamp resend stays a renewal
/// (heartbeat), and a newer-stamp claim still replaces the lease.
#[test]
fn a_stale_acquire_replay_does_not_overwrite_the_newer_lease() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;

    let mut current = table_lock("tbl-replay-acq", "term-a");
    current.held_cart_id = Some("cart-2".into());
    current.acquired_at = "2026-12-30T03:00:00.000Z".into();
    let granted = tracker.try_acquire(current, now).unwrap();
    assert_eq!(
        granted.expires_at_epoch_ms,
        now + DEFAULT_TABLE_LEASE_TTL_MS
    );

    // 09:30+07:00 is 02:30Z — half an hour BEFORE the current claim.
    let mut stale = table_lock("tbl-replay-acq", "term-a");
    stale.held_cart_id = Some("cart-1".into());
    stale.lease_ttl_ms = 60_000;
    stale.acquired_at = "2026-12-30T09:30:00.000+07:00".into();
    let refused = tracker
        .try_acquire(stale, now + 10_000)
        .expect_err("a claim stamped before the current lease is a stale replay");
    assert_eq!(refused.held_cart_id.as_deref(), Some("cart-2"));
    let held = tracker.get_lease("tbl-replay-acq", now + 10_000).unwrap();
    assert_eq!(held.held_cart_id.as_deref(), Some("cart-2"));
    assert_eq!(held.acquired_at, "2026-12-30T03:00:00.000Z");
    assert_eq!(
        held.expires_at_epoch_ms,
        now + DEFAULT_TABLE_LEASE_TTL_MS,
        "the stale frame must not shorten the live lease"
    );

    // Equal-stamp resend is the heartbeat renewal shape: still extends.
    let mut heartbeat = table_lock("tbl-replay-acq", "term-a");
    heartbeat.held_cart_id = Some("cart-2".into());
    heartbeat.acquired_at = "2026-12-30T03:00:00.000Z".into();
    let renewed = tracker.try_acquire(heartbeat, now + 20_000).unwrap();
    assert_eq!(
        renewed.expires_at_epoch_ms,
        now + 20_000 + DEFAULT_TABLE_LEASE_TTL_MS
    );

    // A genuinely newer claim still replaces the lease wholesale.
    let mut newer = table_lock("tbl-replay-acq", "term-a");
    newer.held_cart_id = Some("cart-3".into());
    newer.acquired_at = "2026-12-30T03:05:00.000Z".into();
    let replaced = tracker.try_acquire(newer, now + 30_000).unwrap();
    assert_eq!(replaced.held_cart_id.as_deref(), Some("cart-3"));
}

/// A release stamped in the same MILLISECOND as its acquisition is not a
/// replay: release stamps are emitted at millisecond precision while an
/// acquisition keeps nanoseconds, so ordering them naively reads the
/// release as up to 999 us older than the lease it clears. Measured
/// 2026-12-30 as an intermittent failure (8 of 30 runs) of the desktop
/// case both_lease_doors_recover_a_poisoned_tracker_lock.
#[test]
fn a_release_in_the_same_millisecond_still_clears_its_lease() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    let mut lock = table_lock("tbl-samems", "term-a");
    lock.acquired_at = "2026-12-30T03:00:00.123456789Z".into();
    tracker.try_acquire(lock, now).unwrap();

    let release = TableLockReleased {
        table_id: "tbl-samems".into(),
        terminal_id: "term-a".into(),
        released_at: "2026-12-30T03:00:00.123Z".into(),
    };
    assert!(
        tracker.release(&release),
        "a release truncated to the acquisition millisecond must clear the lease"
    );
    assert!(tracker.get_lease("tbl-samems", now).is_none());
}

/// The tolerance is a millisecond-scale allowance, not a licence to clear
/// a lease from an earlier epoch: a release seconds before the current
/// acquisition is still refused, which is what the replay guard exists for.
#[test]
fn a_release_beyond_the_skew_tolerance_is_still_refused() {
    let mut tracker = TableLeaseTracker::new();
    let now = 1_000_000u64;
    let mut lock = table_lock("tbl-late", "term-a");
    lock.acquired_at = "2026-12-30T03:00:05.000Z".into();
    tracker.try_acquire(lock, now).unwrap();

    let release = TableLockReleased {
        table_id: "tbl-late".into(),
        terminal_id: "term-a".into(),
        released_at: "2026-12-30T03:00:02.000Z".into(),
    };
    assert!(
        !tracker.release(&release),
        "three seconds of lead is a replayed release, not clock truncation"
    );
    assert!(tracker.get_lease("tbl-late", now).is_some());
}

/// The skew tolerance is inclusive at its edge: a release stamped
/// exactly `RELEASE_STAMP_SKEW_MS` before the acquisition predates it
/// by the tolerance, not by more than the tolerance, so it still
/// clears; one millisecond further and the replay guard refuses.
/// Mutation pin (2026-12-31): `<` -> `<=` in `release_predates_lease`
/// survived the suite before this boundary was asserted.
#[test]
fn a_release_exactly_at_the_skew_tolerance_still_clears() {
    let now = 1_000_000u64;
    for (released_at, clears) in [
        ("2026-12-30T03:00:03.000Z", true),
        ("2026-12-30T03:00:02.999Z", false),
    ] {
        let mut tracker = TableLeaseTracker::new();
        let mut lock = table_lock("tbl-skew-edge", "term-a");
        lock.acquired_at = "2026-12-30T03:00:05.000Z".into();
        tracker.try_acquire(lock, now).unwrap();
        let release = TableLockReleased {
            table_id: "tbl-skew-edge".into(),
            terminal_id: "term-a".into(),
            released_at: released_at.into(),
        };
        assert_eq!(
            tracker.release(&release),
            clears,
            "release at {released_at} against a 03:00:05.000 acquisition"
        );
        assert_eq!(
            tracker.get_lease("tbl-skew-edge", now).is_none(),
            clears,
            "lease presence after release at {released_at}"
        );
    }
}

// --- Mutation-hunt pins (2027-01-01): each test below kills a mutant
// that survived the suite above (30 mutants on table_sync.rs, 13
// killed outright; the conflict-check Inclusive boundary is
// equivalent because try_acquire prunes expired leases first, so an
// at-expiry lease never reaches that check).

#[test]
fn wire_constants_and_event_tags_are_exact() {
    // Callers compare against these constants, so a drifted value
    // would pass every relative assertion above while breaking the
    // wire contract peers and the client fast-path rely on.
    assert_eq!(TABLE_EVENT_TAG_PREFIX, r#"{"type":"table."#);
    assert_eq!(EVENT_TABLE_STATUS_CHANGED, "table.status_changed");
    assert_eq!(EVENT_TABLE_LOCK_ACQUIRED, "table.lock_acquired");
    assert_eq!(EVENT_TABLE_LOCK_RELEASED, "table.lock_released");
    assert_eq!(EVENT_TABLE_CLAIM_REQUESTED, "table.claim_requested");
    assert_eq!(DEFAULT_TABLE_LEASE_TTL_MS, 300_000);
    assert_eq!(MAX_REMOTE_LEASE_TTL_MS, 600_000);

    let events = [
        (
            TableSyncEvent::StatusChanged(TableStatusChanged {
                table: sample_table(),
                occurred_at: "2026-10-06T01:00:00Z".into(),
            }),
            "table.status_changed",
        ),
        (
            TableSyncEvent::LockAcquired(table_lock("t-1", "term-a")),
            "table.lock_acquired",
        ),
        (
            TableSyncEvent::LockReleased(TableLockReleased {
                table_id: "t-1".into(),
                terminal_id: "term-a".into(),
                released_at: "2026-12-24T00:01:00Z".into(),
            }),
            "table.lock_released",
        ),
        (
            TableSyncEvent::ClaimRequested(TableClaimRequested {
                table_id: "t-1".into(),
                requester_terminal_id: "term-b".into(),
                requested_at: "2026-12-24T00:01:00Z".into(),
            }),
            "table.claim_requested",
        ),
    ];
    for (event, tag) in events {
        assert_eq!(event.tag(), tag);
        assert_eq!(event.event_name(), "table.sync");
    }
}

#[test]
fn unparseable_stamps_prove_no_ordering_and_do_not_wedge_the_lease() {
    // stamp_is_before / release_predates_lease fail open on a stamp
    // no producer in this system mints: ordering is unprovable, so a
    // renewal or release from the holder proceeds rather than the
    // lease wedging behind garbage until its TTL.
    let now = 1_000_000u64;

    // Renewal carrying an unparseable stamp still renews.
    let mut tracker = TableLeaseTracker::new();
    let mut current = table_lock("t-garbage", "term-a");
    current.acquired_at = "2026-12-30T03:00:00.000Z".into();
    tracker.try_acquire(current, now).unwrap();
    let mut renew = table_lock("t-garbage", "term-a");
    renew.acquired_at = "not-a-stamp".into();
    renew.held_cart_id = Some("cart-2".into());
    renew.lease_ttl_ms = 60_000;
    let renewed = tracker
        .try_acquire(renew, now + 1_000)
        .expect("unparseable renewal stamp must not read as a stale replay");
    assert_eq!(renewed.held_cart_id.as_deref(), Some("cart-2"));
    assert_eq!(renewed.expires_at_epoch_ms, now + 1_000 + 60_000);

    // A lease acquired under an unparseable stamp can still be
    // renewed by a parseable claim, however old that claim looks.
    let mut tracker = TableLeaseTracker::new();
    let mut current = table_lock("t-garbage", "term-a");
    current.acquired_at = "not-a-stamp".into();
    tracker.try_acquire(current, now).unwrap();
    let mut renew = table_lock("t-garbage", "term-a");
    renew.acquired_at = "2020-01-01T00:00:00.000Z".into();
    tracker
        .try_acquire(renew, now + 1_000)
        .expect("no ordering is provable against an unparseable stamp");

    // Releases fail open the same way, on either side's stamp.
    for (acquired_at, released_at) in [
        ("2026-12-30T03:00:00.000Z", "not-a-stamp"),
        ("not-a-stamp", "2020-01-01T00:00:00.000Z"),
    ] {
        let mut tracker = TableLeaseTracker::new();
        let mut lock = table_lock("t-garbage", "term-a");
        lock.acquired_at = acquired_at.into();
        tracker.try_acquire(lock, now).unwrap();
        let release = TableLockReleased {
            table_id: "t-garbage".into(),
            terminal_id: "term-a".into(),
            released_at: released_at.into(),
        };
        assert!(
            tracker.release(&release),
            "release {released_at:?} against acquisition {acquired_at:?} must clear"
        );
        assert!(tracker.get_lease("t-garbage", now).is_none());
    }
}

#[test]
fn identity_refusal_reports_the_holder_or_an_already_expired_lease() {
    let now = 1_000_000u64;

    // No live holder: the refusal carries the request itself as an
    // already-expired lease (ttl 0, expiry at the refusal instant),
    // so it can never be mistaken for an active hold, while label
    // and cart survive for the caller's report.
    let mut tracker = TableLeaseTracker::new();
    let mut blank = table_lock("t-blank", "");
    blank.terminal_label = Some("No Identity".into());
    blank.held_cart_id = Some("cart-1".into());
    let refused = tracker.try_acquire(blank, now).unwrap_err();
    assert_eq!(
        refused,
        TableLease {
            table_id: "t-blank".into(),
            terminal_id: String::default(),
            terminal_label: Some("No Identity".into()),
            held_cart_id: Some("cart-1".into()),
            lease_ttl_ms: 0,
            acquired_at: "2026-12-24T00:00:00Z".into(),
            expires_at_epoch_ms: now,
        }
    );

    // A live holder on the table: the refusal names that holder.
    let held = tracker
        .try_acquire(table_lock("t-blank", "term-a"), now)
        .unwrap();
    let refused = tracker
        .try_acquire(table_lock("t-blank", ""), now + 1_000)
        .unwrap_err();
    assert_eq!(refused, held);

    // An expired holder is pruned before the identity check, so the
    // refusal is the synthetic expired lease again, not the corpse.
    let mut tracker = TableLeaseTracker::new();
    let mut short = table_lock("t-blank", "term-a");
    short.lease_ttl_ms = 1_000;
    tracker.try_acquire(short, now).unwrap();
    let refused = tracker
        .try_acquire(table_lock("t-blank", ""), now + 2_000)
        .unwrap_err();
    assert_eq!(refused.terminal_id, "");
    assert_eq!(refused.lease_ttl_ms, 0);
    assert_eq!(refused.expires_at_epoch_ms, now + 2_000);
    assert!(tracker.force_release("t-blank").is_none());
}

#[test]
fn acquiring_prunes_expired_leases_on_other_tables() {
    // try_acquire prunes first: an expired lease elsewhere is gone
    // afterwards, not merely filtered from readers, so a later
    // force_release cannot resurrect-report it.
    let now = 1_000_000u64;
    let mut tracker = TableLeaseTracker::new();
    let mut short = table_lock("t-short", "term-a");
    short.lease_ttl_ms = 1_000;
    tracker.try_acquire(short, now).unwrap();
    tracker
        .try_acquire(table_lock("t-other", "term-b"), now + 2_000)
        .unwrap();
    assert!(tracker.force_release("t-short").is_none());
    assert!(tracker.get_lease("t-other", now + 2_000).is_some());

    // The prune happens even when the acquisition is then refused
    // for a blank identity.
    let mut tracker = TableLeaseTracker::new();
    let mut short = table_lock("t-short", "term-a");
    short.lease_ttl_ms = 1_000;
    tracker.try_acquire(short, now).unwrap();
    assert!(
        tracker
            .try_acquire(table_lock("t-other", ""), now + 2_000)
            .is_err()
    );
    assert!(tracker.force_release("t-short").is_none());
}

#[test]
fn leases_on_other_tables_are_independent_and_grants_are_exact() {
    let now = 1_000_000u64;
    let mut tracker = TableLeaseTracker::new();
    let granted_a = tracker
        .try_acquire(table_lock("t-a", "term-a"), now)
        .unwrap();
    assert_eq!(
        granted_a,
        TableLease {
            table_id: "t-a".into(),
            terminal_id: "term-a".into(),
            terminal_label: None,
            held_cart_id: None,
            lease_ttl_ms: DEFAULT_TABLE_LEASE_TTL_MS,
            acquired_at: "2026-12-24T00:00:00Z".into(),
            expires_at_epoch_ms: now + DEFAULT_TABLE_LEASE_TTL_MS,
        },
        "the granted lease names its own table and terms exactly"
    );
    tracker
        .try_acquire(table_lock("t-b", "term-b"), now)
        .unwrap();
    let mut short = table_lock("t-c", "term-c");
    short.lease_ttl_ms = 1_000;
    tracker.try_acquire(short, now).unwrap();

    // Two live leases are both listed; the expired third is not.
    let mut active: Vec<String> = tracker
        .active_leases(now + 2_000)
        .into_iter()
        .map(|lease| lease.table_id)
        .collect();
    active.sort();
    assert_eq!(active, vec!["t-a".to_string(), "t-b".to_string()]);

    // Releasing one table leaves the other held.
    let release = TableLockReleased {
        table_id: "t-a".into(),
        terminal_id: "term-a".into(),
        released_at: "2026-12-24T00:01:00Z".into(),
    };
    assert!(tracker.release(&release));
    assert!(tracker.get_lease("t-a", now + 2_000).is_none());
    assert_eq!(
        tracker
            .get_lease("t-b", now + 2_000)
            .map(|lease| lease.terminal_id.as_str()),
        Some("term-b")
    );

    // Acquiring a further table evicts nobody.
    tracker
        .try_acquire(table_lock("t-d", "term-d"), now + 2_000)
        .unwrap();
    let mut active: Vec<String> = tracker
        .active_leases(now + 2_000)
        .into_iter()
        .map(|lease| lease.table_id)
        .collect();
    active.sort();
    assert_eq!(active, vec!["t-b".to_string(), "t-d".to_string()]);
}

#[test]
fn expiry_saturates_instead_of_wrapping_at_the_epoch_ceiling() {
    // A clock reading near u64::MAX must not wrap the expiry into
    // the past, which would grant a lease readers judge already
    // dead while the holder believes it owns the table.
    let now = u64::MAX - 1_000;
    let mut tracker = TableLeaseTracker::new();
    let lease = tracker
        .try_acquire(table_lock("t-max", "term-a"), now)
        .unwrap();
    assert_eq!(lease.expires_at_epoch_ms, u64::MAX);
    assert_eq!(lease.lease_ttl_ms, DEFAULT_TABLE_LEASE_TTL_MS);
    assert!(tracker.get_lease("t-max", now).is_some());
    assert!(
        tracker
            .try_acquire(table_lock("t-max", "term-b"), now)
            .is_err(),
        "the saturated lease still holds against a rival"
    );
}

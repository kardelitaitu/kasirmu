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
        terminal_id: String::new(),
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

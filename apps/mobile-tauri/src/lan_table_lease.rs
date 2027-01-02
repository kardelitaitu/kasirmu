//! Table-lease announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the lease receive arms lived where no test could reach them (same
//! extraction as `lan_dial` and `lan_raw_event`).
//!
//! The desktop LAN server re-broadcasts every uplink frame to the other
//! peers before its own lease tracker judges it, so a tablet can receive a
//! lock frame the store already refused: a second terminal's acquire while
//! the first lease is live, or a foreign/stale release. Forwarding those
//! frames whole to the UI showed the refused terminal as the holder (and
//! let a foreign release clear the holder's conflict warning) while the
//! desktop tracker and its discovery payload kept naming the holder. The
//! tablet therefore keeps its own tracker replica and announces only the
//! transitions that replica accepts, mirroring the desktop uplink arms.

use kasirmu_lan::{
    TableLease, TableLeaseTracker, TableLockAcquired, TableLockReleased, TableSyncEvent,
};

/// A table-lease transition the tracker accepted, to announce to the UI.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TableLeaseAnnouncement {
    Acquired(TableLockAcquired),
    Released(TableLockReleased),
}

/// The holder label a lease may carry into the replica and the UI
/// announcement, or `None` when the wire label is garbled.
///
/// `terminal_label` is display-only -- no tracker verdict keys on
/// it, and the UI falls back to `terminal_id` when it is absent --
/// so unlike a garbled stamp or held cart it must not refuse the
/// lease whole: the table would read free while the holder edits.
/// But a present-but-blank/padded/control label is not a name: a
/// whitespace-only label is truthy in the UI, so the conflict
/// warning named an invisible holder staff cannot find, and a
/// control/newline label can forge extra warning text. Drop such
/// labels to absent; interior whitespace ("Waiter Tablet 1") is a
/// legitimate label and survives verbatim.
fn clean_terminal_label(label: Option<String>) -> Option<String> {
    label.filter(|label| {
        foundation::identity::validate_optional_identity_exact(
            "terminal_label",
            Some(label.as_str()),
        )
        .is_ok()
    })
}

/// Whether a wire lease stamp may be believed against this clock.
///
/// The tracker orders epochs by stamp and fails open on a stamp it
/// cannot parse, so a garbled stamp installs an epoch no ordering
/// guard can judge. A parseable stamp must also be believable: one
/// far ahead of this clock (or before the stamp floor) installs an
/// epoch the holder's real-stamped renewal and release both lose
/// against, wedging the table to TTL, and a future-dated release
/// never predates any epoch, so replayed after a re-claim it would
/// clear the newer lease. The bound is the desktop uplink arm's
/// five-minute skew tolerance; unbelievable stamps refuse whole.
fn stamp_believable(stamp: &str, now_ms: u64) -> bool {
    chrono::DateTime::from_timestamp_millis(now_ms as i64)
        .is_some_and(|now| foundation::timestamp::bounded_stamp_at(stamp, now, 300).is_ok())
}

/// Apply one replicated table-lease event to the lease tracker replica.
///
/// Only a transition the tracker ACCEPTED is returned for announcement; a
/// refused acquire or a non-holder release returns `None` and leaves the
/// tracked holder untouched. Non-lease events return `None`.
pub(crate) fn apply_table_lease_event(
    tracker: &mut TableLeaseTracker,
    event: &TableSyncEvent,
    now_ms: u64,
) -> Option<TableLeaseAnnouncement> {
    match event {
        TableSyncEvent::LockAcquired(lock) => {
            // The snapshot arm's gates, on the live frame too: an
            // unbelievable stamp installs an epoch ordering cannot
            // judge, and a present-but-blank/padded/control
            // `held_cart_id` (matched verbatim downstream) squats
            // uncheckably -- no cart-keyed release names the garbled
            // spelling, so rivals are refused until TTL expiry.
            // Refuse either whole; an absent cart stays legitimate.
            if !stamp_believable(&lock.acquired_at, now_ms)
                || foundation::identity::validate_optional_identity_exact(
                    "cart",
                    lock.held_cart_id.as_deref(),
                )
                .is_err()
            {
                tracing::warn!(
                    table_id = %lock.table_id,
                    terminal = %lock.terminal_id,
                    acquired_at = %lock.acquired_at,
                    "refusing a replicated table acquire with an unbelievable stamp or held cart id"
                );
                return None;
            }
            let mut lock = lock.clone();
            lock.terminal_label = clean_terminal_label(lock.terminal_label);
            match tracker.try_acquire(lock.clone(), now_ms) {
                Ok(granted) => {
                    // Announce the grant the tracker actually holds,
                    // not the wire ttl: zero defaults and an
                    // over-long ttl clamps in `try_acquire`, and the
                    // UI counts the announced `lease_ttl_ms` from
                    // receipt -- announcing the raw value disagreed
                    // with the installed lease in both directions,
                    // like the discovery arm below already avoids.
                    let mut lock = lock;
                    lock.lease_ttl_ms = granted.lease_ttl_ms;
                    Some(TableLeaseAnnouncement::Acquired(lock))
                }
                Err(holder) => {
                    tracing::warn!(
                        table_id = %lock.table_id,
                        holder = %holder.terminal_id,
                        requester = %lock.terminal_id,
                        "refusing a replicated table lock held by another terminal"
                    );
                    None
                }
            }
        }
        TableSyncEvent::LockReleased(rel) => {
            if !stamp_believable(&rel.released_at, now_ms) {
                tracing::warn!(
                    table_id = %rel.table_id,
                    terminal = %rel.terminal_id,
                    released_at = %rel.released_at,
                    "refusing a replicated table release with an unbelievable stamp"
                );
                return None;
            }
            if let Some(released) = release_tracked_lease(tracker, rel, now_ms) {
                Some(TableLeaseAnnouncement::Released(released))
            } else {
                tracing::warn!(
                    table_id = %rel.table_id,
                    terminal = %rel.terminal_id,
                    "refusing a replicated table release from a non-holder"
                );
                None
            }
        }
        _ => None,
    }
}

/// Release the tracked lease a release frame names, holder-checked.
///
/// A claim is keyed by the table id, but the tablet release door carries
/// only the cart/tab id, which the claim named in `held_cart_id` — resolve
/// that shape to the tracked table before releasing, or a legitimate
/// holder release would be refused as foreign and the lease would linger
/// in the replica until TTL expiry, refusing the next holder meanwhile.
///
/// The cart resolution must name exactly ONE lease, and the frame id
/// must not name a live table lease. One terminal can hold the same cart
/// against two tables (claimed again under a second table key), where
/// picking the first tracker match would free an arbitrary table in
/// hash order and announce a release while the other lease still
/// refuses the next holder. And `held_cart_id` is wire-supplied, so a
/// peer can claim its own table while naming a victim's table id as its
/// held cart: reinterpreting its refused foreign release as a cart
/// release would announce `Released` for the victim's table and clear
/// the holder's conflict warning while that lease stays live. An
/// ambiguous or colliding frame is refused whole; the leases linger
/// until a table-keyed release or TTL expiry, the safe side.
///
/// Returns the release to announce -- naming the table that
/// actually freed, which for a cart-keyed frame is the resolved
/// table, not the cart key the frame carried -- or `None` when
/// the frame was refused whole.
fn release_tracked_lease(
    tracker: &mut TableLeaseTracker,
    rel: &TableLockReleased,
    now_ms: u64,
) -> Option<TableLockReleased> {
    if tracker.release(rel) {
        return Some(rel.clone());
    }
    let active = tracker.active_leases(now_ms);
    if active.iter().any(|lease| lease.table_id == rel.table_id) {
        // The id names a live table lease the exact release just
        // refused (foreign holder, or a stale-stamped replay): that
        // judgement stands, never reinterpret the frame as a cart id.
        return None;
    }
    let mut matches = active.into_iter().filter(|lease| {
        lease.held_cart_id.as_deref() == Some(rel.table_id.as_str())
            && lease.terminal_id == rel.terminal_id
    });
    let Some(held) = matches.next() else {
        return None;
    };
    if matches.next().is_some() {
        tracing::warn!(
            cart_id = %rel.table_id,
            terminal = %rel.terminal_id,
            "refusing an ambiguous cart-keyed table release matching multiple leases"
        );
        return None;
    }
    let resolved = TableLockReleased {
        table_id: held.table_id,
        terminal_id: rel.terminal_id.clone(),
        released_at: rel.released_at.clone(),
    };
    tracker.release(&resolved).then_some(resolved)
}

/// What one discovery-snapshot reconcile may announce to the UI.
pub(crate) struct DiscoveredLeaseReconciliation {
    /// Snapshot leases the replica accepted, to announce as acquired.
    pub(crate) acquired: Vec<TableLease>,
    /// Leases the replica held before the snapshot that the snapshot no
    /// longer carries, to announce as released.
    pub(crate) released: Vec<TableLockReleased>,
}

/// Reconcile the tracker replica with a discovery snapshot.
///
/// The snapshot is the desktop tracker's accepted set at (re)connect, so it
/// replaces whatever this tablet tracked before the connection dropped:
/// leases absent from the snapshot are gone, and each snapshot lease is
/// re-acquired with its REMAINING ttl (never a fresh full ttl, which would
/// extend a lease the holder may already have let lapse). Returns the
/// snapshot leases that were accepted and may be announced to the UI;
/// expired or conflicting snapshot entries are dropped silently.
///
/// A lease active in the replica before the snapshot but absent from the
/// accepted set -- released or expired on the desktop while this tablet
/// was disconnected, or re-claimed under a different holder or cart --
/// returns as a release to announce, naming the old holder so the UI
/// owner check clears exactly that entry. Announcing only acquires left
/// the phantom holder and its conflict warning on screen until the
/// previously announced TTL ran out. A lease the snapshot still carries
/// (same table, holder and cart) announces no release, only its
/// refreshed acquire; an already-expired replica lease announces
/// nothing, as the UI expiry for it has already passed. Callers emit
/// releases before acquires so a holder change clears the old entry
/// before the new one lands.
pub(crate) fn reconcile_discovered_leases(
    tracker: &mut TableLeaseTracker,
    leases: &[TableLease],
    now_ms: u64,
) -> DiscoveredLeaseReconciliation {
    let previously_active = tracker.active_leases(now_ms);
    *tracker = TableLeaseTracker::new();
    // A table id carried twice among the applyable entries refuses
    // every copy, the KDS queue and table snapshots' duplicate
    // verdict: the snapshot is one capture of a tracker keyed by
    // table_id, so a repeat is wire drift or a forged batch, and
    // applying the copies sequentially has no sound winner -- rival
    // holders are decided by wire order alone, and same-holder
    // copies naming different carts both announce while the replica
    // ends on the second. Refusing every copy keeps the table free
    // in the replica (the previous holder still announces released
    // below); unambiguous leases still land. A copy already refused
    // on its own -- unbelievable stamp, garbled cart or identity,
    // expired -- does not incriminate its clean twin: duplication is
    // judged among applyable entries only.
    let mut seen = std::collections::HashSet::with_capacity(leases.len());
    let mut duplicated = std::collections::HashSet::new();
    for lease in leases.iter().filter(|lease| {
        stamp_believable(&lease.acquired_at, now_ms)
            && foundation::identity::validate_optional_identity_exact(
                "cart",
                lease.held_cart_id.as_deref(),
            )
            .is_ok()
            && foundation::identity::validate_identity_exact("table_id", &lease.table_id).is_ok()
            && foundation::identity::validate_identity_exact("terminal_id", &lease.terminal_id)
                .is_ok()
            && foundation::time_verdict::deadline_verdict(
                now_ms,
                lease.expires_at_epoch_ms,
                foundation::time_verdict::Boundary::Exclusive,
            )
            .is_live()
    }) {
        if !seen.insert(lease.table_id.as_str()) {
            duplicated.insert(lease.table_id.as_str());
        }
    }
    let mut announced = Vec::new();
    for lease in leases {
        if duplicated.contains(lease.table_id.as_str()) {
            tracing::warn!(
                table_id = %lease.table_id,
                terminal_id = %lease.terminal_id,
                "refusing a discovered table lease duplicated in one snapshot"
            );
            continue;
        }
        // The snapshot is wire-supplied exactly like a live frame, so
        // it carries the direct arms' gates: a garbled or
        // unbelievable `acquired_at` would install a lease whose
        // epoch both tracker ordering guards fail open against (or
        // that real-stamped renewal/release lose against), and a
        // present-but-blank/padded
        // `held_cart_id` (matched verbatim downstream) would squat
        // uncheckably with no cart-keyed release able to clear it.
        // Refuse such entries whole; an absent cart stays legitimate.
        if !stamp_believable(&lease.acquired_at, now_ms)
            || foundation::identity::validate_optional_identity_exact(
                "cart",
                lease.held_cart_id.as_deref(),
            )
            .is_err()
        {
            tracing::warn!(
                table_id = %lease.table_id,
                terminal_id = %lease.terminal_id,
                acquired_at = %lease.acquired_at,
                "refusing a discovered table lease with an unbelievable stamp or held cart id"
            );
            continue;
        }
        let Some(remaining_ttl_ms) = lease.expires_at_epoch_ms.checked_sub(now_ms) else {
            continue;
        };
        if remaining_ttl_ms == 0 {
            continue;
        }
        // The grant the tracker will actually hold: remaining ttl,
        // clamped to the same ceiling `try_acquire` applies. The
        // announcement must carry this grant, not the snapshot's
        // original full ttl -- the UI counts the announced
        // `lease_ttl_ms` from receipt, so announcing the original
        // would keep the conflict warning up long after the tracked
        // lease lapses, a phantom holder on a free table.
        let granted_ttl_ms = remaining_ttl_ms.min(kasirmu_lan::table_sync::MAX_REMOTE_LEASE_TTL_MS);
        let lock = TableLockAcquired {
            table_id: lease.table_id.clone(),
            terminal_id: lease.terminal_id.clone(),
            terminal_label: clean_terminal_label(lease.terminal_label.clone()),
            held_cart_id: lease.held_cart_id.clone(),
            lease_ttl_ms: granted_ttl_ms,
            acquired_at: lease.acquired_at.clone(),
        };
        if tracker.try_acquire(lock, now_ms).is_ok() {
            let mut announced_lease = lease.clone();
            announced_lease.terminal_label = clean_terminal_label(announced_lease.terminal_label);
            announced_lease.lease_ttl_ms = granted_ttl_ms;
            announced_lease.expires_at_epoch_ms = now_ms.saturating_add(granted_ttl_ms);
            announced.push(announced_lease);
        }
    }
    let released_at = chrono::DateTime::from_timestamp_millis(now_ms as i64)
        .map(|now| now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default();
    let released = previously_active
        .into_iter()
        .filter(|old| {
            !announced.iter().any(|new| {
                new.table_id == old.table_id
                    && new.terminal_id == old.terminal_id
                    && new.held_cart_id == old.held_cart_id
            })
        })
        .map(|old| TableLockReleased {
            table_id: old.table_id,
            terminal_id: old.terminal_id,
            released_at: released_at.clone(),
        })
        .collect();
    DiscoveredLeaseReconciliation {
        acquired: announced,
        released,
    }
}

#[cfg(test)]
#[path = "lan_table_lease_tests.rs"]
mod tests;

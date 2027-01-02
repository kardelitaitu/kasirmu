//! LAN uplink event construction for tablet-originated KDS and table
//! transitions.
//!
//! The tablet is a LAN client: a status change committed here reaches the
//! desktop and peer tablets only as a raw JSON frame handed to
//! `send_lan_uplink`, whose global handle has no test seam. The
//! construction used to live inline in `commands::kds`, where no test
//! could reach it; it now lives here (same extraction as `lan_kds`), and
//! the command only sends what this returns.
//!
//! The rule mirrors the desktop producer: a committed transition to
//! `ready` publishes `kds.order_ready`; a move back to `preparing` or
//! `pending` publishes `kds.order_recalled` with the recall-to status in
//! the event. Every other status (`served`, `cancelled`, anything
//! unrecognised) publishes nothing — those tickets leave peers' boards
//! through the discovery snapshot, not an uplink frame. Stations stay
//! empty (broadcast to every peer): tablet tickets are untargeted, the
//! same legacy path `create_kds_order_from_sale_scoped` documents. A
//! line-item bump publishes only when its parent ticket resolved, so
//! the frame always names the sale it belongs to (desktop parity).

use kasirmu_core::{KdsLineItem, KdsOrder, Table};

/// The uplink frame for one committed KDS status transition, serialised
/// ready for `send_lan_uplink`, or `None` when the resulting status
/// publishes nothing. `terminal_id` is the bumping terminal (ready frames
/// only; recalled frames carry no bumper on the wire), normalised like
/// every cached terminal identity: the cache can hold a legacy
/// provisioning row verbatim, and peers bind the claimed bumper
/// exactly, so a padded spelling names no bound terminal while a
/// blank/garbled one is absent (desktop parity). `occurred_at` is
/// the transition instant, both supplied by the caller so the frame is
/// deterministic under test; it is judged with the required-stamp
/// outcome, like the desktop status builder and the line-bump
/// builder below: it has no absent spelling on either arm, desktop
/// and mobile recall receivers refuse an unbelievable stamp whole
/// (and the desktop defers its re-broadcast), and reconnect
/// consumers order replayed events against the snapshot
/// `generated_at` as text, so a blank, padded, garbled, pre-floor,
/// or far-future stamp publishes nothing on the ready arm or the
/// recall arm and a believable one publishes canonical, not an
/// offset spelling that sorts on the wrong side. The carried
/// ticket/sale identities get
/// the same normalisation: peers apply the frame by exact
/// `kds_order_id` match, so a legacy row holding padded spellings
/// published a frame no peer could match while the local transition
/// answered Ok, and a blank/garbled identity names no ticket a peer
/// holds, so nothing publishes. The ready frame's informational
/// fields get the believability judgement the placed/discovered
/// doors apply, with the bumper's outcome: a non-positive
/// `display_number` (daily counter from 1, or `None` legacy) and a
/// blank, garbled, pre-floor, or far-future `ready_at` publish as
/// absent rather than verbatim -- shapes every other KDS door
/// refuses as implausible must not leave this producer for a
/// consumer to trust -- while the transition itself still reaches
/// peers, who apply it by ticket identity. A believable stamp
/// publishes in the canonical spelling peers store and compare as
/// text, not an offset spelling that sorts on the wrong side.
pub(crate) fn kds_status_uplink(
    order: &KdsOrder,
    terminal_id: Option<String>,
    occurred_at: String,
) -> Option<String> {
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    let kds_order_id =
        foundation::identity::trimmed_identity_strict_control(Some(order.id.clone()))?;
    let sale_id =
        foundation::identity::trimmed_identity_strict_control(Some(order.sale_id.clone()))?;
    let event = match order.status.as_str() {
        "ready" => kasirmu_lan::KdsSyncEvent::OrderReady(kasirmu_lan::KdsOrderReady {
            kds_order_id,
            sale_id,
            stations: vec![],
            display_number: order.display_number.filter(|n| *n >= 1),
            ready_at: order
                .ready_at
                .as_deref()
                .filter(|stamp| !stamp.trim().is_empty())
                .and_then(|stamp| foundation::timestamp::bounded_stamp(stamp).ok()),
            bumped_by: foundation::identity::trimmed_identity_strict_control(terminal_id),
            occurred_at,
        }),
        "preparing" | "pending" => {
            kasirmu_lan::KdsSyncEvent::Recalled(kasirmu_lan::KdsOrderRecalled {
                kds_order_id,
                sale_id,
                line_item_id: None,
                stations: vec![],
                recall_to: order.status.clone(),
                reason: None,
                occurred_at,
            })
        }
        _ => return None,
    };
    serde_json::to_string(&event).ok()
}

/// The uplink frame for one committed KDS line-item bump, serialised
/// ready for `send_lan_uplink`, or `None` when the bump cannot be
/// attributed to a sale. `sale_id` is the parent ticket's sale as
/// resolved by the caller: `None` when the parent lookup missed or
/// failed, and a blank value is the same unattributable bump (core
/// refuses blank sale ids at ticket creation); a padded value is
/// normalised through `foundation::identity`, as every other shell
/// identity is; the bumper gets the same cached-terminal-identity
/// normalisation as the ready frame. Either way nothing
/// publishes — peers must never receive a bump they cannot attribute,
/// which is the desktop producer's rule; this shell used to emit the
/// frame with an empty `sale_id` instead. The carried (ticket, line)
/// pair peers scope the bump by gets the same normalisation as the
/// sale, and a garbled sale identity is unattributable the same way
/// a blank one is. The bump target is judged like the table status
/// below: core's line writer mints only the `KdsStatus` vocabulary
/// and every peer's receive door refuses anything else, so a row
/// carrying an unknown, blank, padded, or garbled `item_status`
/// publishes nothing rather than a frame every peer refuses while
/// the local bump answers Ok. `occurred_at` is judged with the
/// required-stamp outcome, like the desktop line-bump builder: it
/// has no absent spelling and reconnect consumers order replayed
/// events against the snapshot `generated_at` as text, so a blank,
/// padded, garbled, pre-floor, or far-future stamp publishes
/// nothing and a believable one publishes canonical, not an offset
/// spelling that sorts on the wrong side. Stations stay empty
/// (broadcast), as in `kds_status_uplink`.
pub(crate) fn kds_line_bumped_uplink(
    item: &KdsLineItem,
    sale_id: Option<String>,
    terminal_id: Option<String>,
    occurred_at: String,
) -> Option<String> {
    if kasirmu_core::KdsStatus::from_str(&item.item_status).is_none() {
        return None;
    }
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    let sale_id = foundation::identity::trimmed_identity_strict_control(sale_id)?;
    let kds_order_id =
        foundation::identity::trimmed_identity_strict_control(Some(item.kds_order_id.clone()))?;
    let line_item_id =
        foundation::identity::trimmed_identity_strict_control(Some(item.id.clone()))?;
    let event = kasirmu_lan::KdsSyncEvent::LineItemBumped(kasirmu_lan::KdsLineItemBumped {
        kds_order_id,
        sale_id,
        line_item_id,
        stations: vec![],
        to_status: item.item_status.clone(),
        bumped_by: foundation::identity::trimmed_identity_strict_control(terminal_id),
        occurred_at,
    });
    serde_json::to_string(&event).ok()
}

/// The uplink frame for one committed table status change, serialised
/// ready for `send_lan_uplink`. Peers replace their floor-plan row with
/// the carried table verbatim, so the whole row travels, not a delta.
/// The carried identities get the same normalisation as the KDS
/// frames: peers apply by exact `table.id` lookup and store
/// `active_sale_id` verbatim, so a legacy row holding padded spellings
/// published a frame no peer could match -- or wedged the peer row to
/// a sale no peer holds -- while the local transition answered Ok,
/// and a blank/garbled identity names no row or sale a peer holds, so
/// nothing publishes. An absent sale link stays absent (a free table);
/// a present-but-blank link is not published as absent, which would
/// hand peers an occupied row with no sale. The (status, sale link)
/// pair itself is judged the same way: it is the state peers store
/// verbatim (core's remote apply writes both and judges only the
/// status vocabulary), so an occupied row with no sale wedged the
/// peer floor plan occupied-yet-unopenable and a free status
/// carrying a link wedged it free-yet-owned, while an unknown status
/// is a frame every peer refuses. Core's doors never mint either
/// shape (TBL-01: occupied is reached only through assign, which
/// links the sale; leaving occupied with a link is refused), so a
/// row carrying one -- a legacy or discovery-ingested row whose pair
/// no door reconciled -- publishes nothing rather than wedging
/// every peer; publishing it as available/absent would invent a
/// transition that never committed. The carried geometry is judged
/// for finiteness only, the one whole-row field that can break the
/// frame itself: JSON has no non-finite number, so `serde_json`
/// spells a NaN or infinite position/size as `null` and every
/// peer's `Table` deserialisation refuses the frame whole, while
/// the local door answered Ok. Core's create/update/discovery
/// doors refuse non-finite geometry (TBL-08), but the
/// status/assign/release doors carry a legacy row's geometry
/// through unjudged. Finite geometry outside the discovery
/// bounds, a blank name, and a negative capacity still publish
/// verbatim: the status receivers judge only the stamp and the
/// pair above and core writes only those fields, so withholding
/// them would lose a transition every peer would have applied.
/// `occurred_at` is judged with the required-stamp outcome, like
/// the desktop table-status builder and the KDS builders above: it
/// has no absent spelling and peers store it as the row
/// `updated_at` under a freshness rule, so a blank, padded,
/// garbled, pre-floor, or far-future stamp publishes nothing
/// (gated peers refuse it whole; an ungated peer would wedge on
/// it, beating every later legitimate transition) and a
/// believable one publishes canonical, not an offset spelling
/// that sorts on the wrong side.
pub(crate) fn table_status_uplink(table: &Table, occurred_at: String) -> Option<String> {
    if kasirmu_core::TableStatus::from_str(&table.status).is_none()
        || (table.status == "occupied") != table.active_sale_id.is_some()
        || ![table.pos_x, table.pos_y, table.width, table.height]
            .iter()
            .all(|value| value.is_finite())
    {
        return None;
    }
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    let mut table = table.clone();
    table.id = foundation::identity::trimmed_identity_strict_control(Some(table.id))?;
    table.active_sale_id = match table.active_sale_id {
        Some(sale_id) => Some(foundation::identity::trimmed_identity_strict_control(
            Some(sale_id),
        )?),
        None => None,
    };
    let event = kasirmu_lan::TableSyncEvent::StatusChanged(kasirmu_lan::TableStatusChanged {
        table,
        occurred_at,
    });
    serde_json::to_string(&event).ok()
}

/// The uplink frame for a table-lease claim, plus the table key the
/// claim broadcasts under. The lease is keyed by the table number when
/// the UI names one (peers match it against their floor plan) and by
/// the tab id otherwise; `held_cart_id` always carries the tab so a
/// peer can raise its conflict warning against the open bill. The
/// caller remembers the returned key so the release door, which only
/// carries the tab id, can publish under the same key.
///
/// The carried identities get the same normalisation as the other
/// uplink frames: peers key the lease by exact table/terminal match,
/// so padded spellings published a claim no peer could match (or
/// release) while the local door answered Ok. A blank/garbled tab,
/// table number or terminal names nothing a peer holds, so nothing
/// publishes and the returned key is empty -- the refused sentinel
/// the release builder also refuses, so no frame ever carries it. A
/// present-but-blank table number must not fall back to the tab key:
/// that would claim a lease under the wrong identity. Only an absent
/// table number keys on the (trimmed) tab. `acquired_at` is judged
/// with the required-stamp outcome, like the other uplink builders:
/// it has no absent spelling and lease receivers refuse an
/// unbelievable stamp whole, so a blank, padded, garbled, pre-floor,
/// or far-future stamp publishes nothing and returns the refused
/// empty key (the matching release then withholds too, rather than
/// freeing a lease no peer took), and a believable one publishes
/// canonical, not an offset spelling receivers compare as text on
/// the wrong side.
pub(crate) fn table_lease_claim_uplink(
    tab_id: &str,
    table_number: Option<&str>,
    terminal_id: &str,
    acquired_at: String,
) -> (String, Option<String>) {
    let refused = || (String::new(), None);
    let Some(tab_id) =
        foundation::identity::trimmed_identity_strict_control(Some(tab_id.to_string()))
    else {
        return refused();
    };
    let Some(terminal_id) =
        foundation::identity::trimmed_identity_strict_control(Some(terminal_id.to_string()))
    else {
        return refused();
    };
    let Ok(acquired_at) = foundation::timestamp::bounded_stamp(&acquired_at) else {
        return refused();
    };
    let table_id = match table_number {
        Some(table_number) => {
            match foundation::identity::trimmed_identity_strict_control(Some(
                table_number.to_string(),
            )) {
                Some(table_id) => table_id,
                None => return refused(),
            }
        }
        None => tab_id.clone(),
    };
    let event = kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
        table_id: table_id.clone(),
        terminal_label: Some(terminal_id.clone()),
        terminal_id,
        held_cart_id: Some(tab_id),
        lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
        acquired_at,
    });
    (table_id, serde_json::to_string(&event).ok())
}

/// The uplink frame releasing a table lease. `table_id` must be the
/// key the claim broadcast under (see `table_lease_claim_uplink`): a
/// peer tracker clears only a lease whose table and terminal both
/// match, so publishing the tab id for a table-number claim would
/// leave the lease standing until its TTL. Both identities normalise
/// exactly as the claim normalised them, so a release spelling either
/// padded still frees what the claim took; a blank/garbled spelling
/// (including the claim's refused empty key) names no lease a peer
/// holds, so nothing publishes. `released_at` gets the claim's
/// required-stamp judgement for the same reason: an unbelievable
/// stamp is a frame every lease receiver refuses whole, and a
/// believable one publishes canonical.
pub(crate) fn table_lease_release_uplink(
    table_id: &str,
    terminal_id: &str,
    released_at: String,
) -> Option<String> {
    let table_id =
        foundation::identity::trimmed_identity_strict_control(Some(table_id.to_string()))?;
    let terminal_id =
        foundation::identity::trimmed_identity_strict_control(Some(terminal_id.to_string()))?;
    let released_at = foundation::timestamp::bounded_stamp(&released_at).ok()?;
    let event = kasirmu_lan::TableSyncEvent::LockReleased(kasirmu_lan::TableLockReleased {
        table_id,
        terminal_id,
        released_at,
    });
    serde_json::to_string(&event).ok()
}

#[cfg(test)]
#[path = "lan_uplink_tests.rs"]
mod tests;

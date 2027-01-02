//! Building and vetting local ticket rows from LAN KDS ingress: the
//! `kds.order_placed` event, the discovery queue snapshot, and the
//! `kds.order_recalled` receive arm.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! this construction lived where no test could reach it — same extraction as
//! `lan_backoff` and `sync_origin`. The event is wire input: in cleartext
//! mode (no LAN PSK configured) any device on the store network can send
//! one, and `KdsLineItem::qty` is documented as at least 1, so a ticket
//! whose quantities are zero, negative, or sum past `i64` is not a ticket a
//! producer minted. Refusing it whole keeps a wrapped or negative
//! `item_count` (and a summary like "-5x Soup") out of the kitchen queue;
//! the unchecked sum also panicked the LAN daemon task in debug builds.

use kasirmu_core::{KdsLineItem, KdsOrder};
use kasirmu_lan::{KdsLineItemBumped, KdsOrderPlaced, KdsOrderRecalled, KdsQueueTicket};
use rusqlite::OptionalExtension as _;

/// The pending ticket row for a placed event, or `None` when its lines
/// cannot describe a real ticket: no lines at all (the count and
/// summary are derived from the lines, so an empty event would build a
/// phantom pending ticket with `item_count` 0 — and on re-place,
/// ingest would overwrite a real ticket's summary/count with those
/// empties), impossible quantities, a line naming another ticket
/// (ingest upserts lines by id and rewrites `kds_order_id` from the
/// payload, so a foreign line would be moved off its real ticket
/// here), two lines sharing one id (the upsert would collapse
/// them to a single stored row while the count and summary derived
/// here still counted both, and a bump naming that id would be
/// ambiguous), or a line not in `pending` (the producer publishes
/// at creation from rows it just minted; a line claiming a later or
/// unknown status under this pending header would be stored
/// verbatim and the forward-only bump machine could never progress
/// it, so the dish would never be cooked), or a whitespace-only,
/// padded, or ASCII-lowercase `ticket_prefix` (the producer
/// stamps it through core normalization -- trimmed,
/// ASCII-uppercased, blank stamped as the empty no-prefix
/// sentinel -- so any other spelling is wire drift; ingest
/// upserts it verbatim, so a re-place carrying one relabelled a
/// resident ticket, a blank spelling blanking its branch
/// identity), or a blank `table_number` (copied from the
/// bound `tables` row, whose write doors refuse blank names, or
/// `None` for takeaway; ingest upserts it verbatim, so a
/// re-place carrying a blank one lost where the dish goes), or a
/// non-positive `display_number` (minted from a daily counter
/// starting at 1 and legacy tickets carry `None`; ingest upserts it
/// verbatim, so a re-place carrying zero or negative would relabel
/// a real ticket), or a negative or duplicated `line_position`
/// (the producer enumerates the ticket's lines, so positions are
/// 0-based and unique, and the board orders by course then
/// position with no tiebreak; ingest upserts the position
/// verbatim, so a negative would jump its dish ahead of position
/// 0 within its course and a duplicate would leave dish order --
/// and which same-sku line a later item replacement carries
/// progress onto, FIFO in position order -- ambiguous), or a
/// blank, padded, or legacy-spelled line `course` (the producer
/// normalizes it at assignment -- trimmed, blank cleared to
/// `None`, "drinks" rewritten to "beverage" -- so any of those
/// shapes sorts into the board's after-beverage bucket instead of
/// its course slot, and a re-place carrying one demoted a resident
/// appetizer behind the whole ticket), or a
/// blank, padded, or over-long line `display_name` (the producer
/// mints it from the product row, whose name every product write
/// path stores trimmed, non-empty, and at most 255 characters,
/// falling back to the sku; a name outside that shape put an
/// unnamed dish on the board -- summary "2x " -- and a re-place
/// carrying one overwrote a real ticket's stored line name and
/// summary with the blank), or an unbelievable `occurred_at`
/// (it becomes `received_at`, which the board orders by as text: a garbled stamp sorts after every
/// RFC-3339 year and buries the ticket behind the whole queue, a
/// pre-floor stamp jumps it to the front, and a far-future stamp
/// buries it just as surely and pins it past retention; the
/// announce gate already judged the stamp parseable, but apply ran
/// regardless, so the ticket landed with the wedge in it). A
/// believable stamp is stored in the canonical UTC spelling, never
/// the offset spelling the wire used, which would misorder against
/// every locally stamped row. The same judgement covers the lines'
/// own stamps (`created_at` required, the progress stamps blank-or-
/// believable): ingest stores them verbatim and the progress merge
/// never replaces a stamped value, so a garbled or far-future line
/// stamp would wedge that line against every later legitimate
/// stamp, and a believable one lands canonical, never in the wire
/// spelling.
pub(crate) fn order_from_placed(placed: &KdsOrderPlaced) -> Option<KdsOrder> {
    let mut line_ids = std::collections::HashSet::with_capacity(placed.items.len());
    let mut line_positions = std::collections::HashSet::with_capacity(placed.items.len());
    if !ticket_prefix_believable(&placed.ticket_prefix)
        || !table_number_believable(placed.table_number.as_deref())
        || placed.display_number.is_some_and(|n| n < 1)
        || placed.items.iter().any(|i| {
            i.kds_order_id != placed.kds_order_id
                || i.item_status != "pending"
                || i.line_position < 0
                || !line_course_believable(i)
                || !line_display_name_believable(i)
                || !line_stamps_believable(i)
                || !line_ids.insert(i.id.as_str())
                || !line_positions.insert(i.line_position)
        })
    {
        return None;
    }
    let item_count = line_item_count(&placed.items)?;
    if item_count < 1 {
        return None;
    }
    // The foundation default tolerance (24h), not the lease doors'
    // five minutes: a ticket is a kitchen order, and refusing a real
    // one over a peer clock six minutes fast loses the dish, while a
    // stamp a day or more ahead of this clock is no honest placement.
    let received_at = foundation::timestamp::bounded_stamp(&placed.occurred_at).ok()?;
    Some(KdsOrder {
        id: placed.kds_order_id.clone(),
        sale_id: placed.sale_id.clone(),
        store_id: placed.store_id.clone(),
        target_instance_id: placed.stations.first().cloned(),
        status: "pending".to_string(),
        items_summary: placed
            .items
            .iter()
            .map(|i| format!("{}x {}", i.qty, i.display_name))
            .collect::<Vec<_>>()
            .join(", "),
        item_count,
        display_number: placed.display_number,
        ticket_prefix: placed.ticket_prefix.clone(),
        received_at,
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: Some("kitchen".to_string()),
        notes: placed.notes.clone(),
        table_number: placed.table_number.clone(),
        priority: placed.priority,
    })
}

/// Apply one replicated `kds.order_placed` event to the local store,
/// reporting whether the ticket landed.
///
/// Kept here, out of `setup_lan` (`cfg(not(test))`), so the receive arm
/// is testable against a real store without a Tauri app. The caller
/// holds the db lock across the arm, so the residency check and the
/// ingest cannot be split by another LAN event. The verdict is the
/// announce decision's input, as on the bumped/recalled arms: an
/// implausible ticket, a carrier of a line resident on another
/// ticket, and an ingest failure all landed nothing and must not
/// announce a board change; a re-place refresh that ingests reports
/// landed, as it did when plausibility alone gated the announcement.
pub(crate) fn apply_placed(db: &rusqlite::Connection, placed: &KdsOrderPlaced) -> bool {
    // Wire quantities are validated in `order_from_placed`: a zero,
    // negative or overflowing line quantity refuses the whole ticket
    // rather than landing a wrapped item_count on the kitchen queue.
    let Some(order) = order_from_placed(placed) else {
        tracing::warn!(
            order = %placed.kds_order_id,
            "refusing a replicated KDS ticket with impossible quantities, foreign lines, or an unbelievable stamp"
        );
        return false;
    };
    // The board-resident twin of the discovery gate: the event is
    // self-consistent, but a line id it carries may already live on
    // the board under a different ticket, and ingest upserts lines
    // by id rewriting `kds_order_id` -- applying it would move the
    // line off its resident ticket and strand that header. A
    // producer mints a line under one ticket and never moves it, so
    // the carrier is refused whole; carrying its own resident lines
    // is the normal re-place refresh and applies.
    if placed
        .items
        .iter()
        .any(|line| line_resident_elsewhere(db, &line.id, &placed.kds_order_id))
    {
        tracing::warn!(
            order = %placed.kds_order_id,
            "refusing a replicated KDS ticket carrying a line resident on another ticket"
        );
        return false;
    }
    let store = kasirmu_core::db::Store::new(db);
    // Plausibility bounded the line stamps; land their canonical
    // spelling, never the wire's, as the header stamp above.
    let items: Vec<KdsLineItem> = placed.items.iter().map(canonical_line).collect();
    match store.ingest_kds_order(&order, &items, &placed.stations) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, order = %order.id, "failed to ingest a replicated KDS ticket");
            false
        }
    }
}

/// Apply one replicated `kds.order_recalled` event to the local store,
/// reporting whether the ticket header actually moved.
///
/// Kept here, out of `setup_lan` (`cfg(not(test))`), so the receive arm
/// is testable against a real store without a Tauri app. The verdict
/// is the announce decision's input: a refused line-scoped recall, an
/// implausible target, a stale recall the core discards, and a
/// same-status no-op all changed nothing and must not announce a
/// board change (the desktop arm judges Applied vs NotApplied the
/// same way).
pub(crate) fn apply_recalled(db: &rusqlite::Connection, recalled: &KdsOrderRecalled) -> bool {
    // The wire contract scopes this event by `line_item_id`:
    // `Some(..)` recalls ONE line, `None` the whole ticket. This arm
    // used to ignore the field and always run the whole-ticket
    // writer, so a peer recalling a single dish un-served the entire
    // ticket here. There is no core line-recall writer to route to
    // yet (the line writer is forward-only), so a line-scoped recall
    // is refused loudly rather than silently escalated to
    // whole-ticket scope; `Some(blank)` names no line and is refused
    // the same way.
    if let Some(line_item_id) = &recalled.line_item_id {
        tracing::warn!(
            order = %recalled.kds_order_id,
            line = %line_item_id,
            "refusing a line-scoped KDS recall: no line-recall writer, not escalating it to a whole-ticket recall"
        );
        return false;
    }
    // Both producers publish Recalled only for a resulting status of
    // preparing or pending (ready has its own OrderReady event;
    // served/cancelled publish nothing). The core router sends a
    // non-served ticket through the forward-only writer, so an
    // implausible recall_to was not refused there: cancelled
    // cancelled a live ticket, served served a ready one, and ready
    // un-served a served ticket under a spelling no producer emits.
    // Refuse wire drift whole, mirroring the desktop arm (5934fefa9).
    if !matches!(recalled.recall_to.as_str(), "preparing" | "pending") {
        tracing::warn!(
            order = %recalled.kds_order_id,
            recall_to = %recalled.recall_to,
            "refusing a KDS recall with an implausible target status"
        );
        return false;
    }
    // The stamp is the stale-recall guard's only input: core
    // discards a recall no newer than `served_at`, and an
    // unreadable stamp counts as not newer -- but a far-future
    // stamp defeats the guard outright, so a recall generated
    // before the ticket was served, buffered by a peer whose
    // clock is broken far ahead, read as newer than any
    // `served_at` and un-served the finished ticket. The
    // pending -> preparing spelling has no core stamp check at
    // all. Refuse an unbelievable stamp whole, mirroring the
    // desktop recall arm; the foundation default tolerance
    // (24h) still admits a peer clock minutes fast, and the
    // canonical spelling is what core compares.
    let occurred_at = match foundation::timestamp::bounded_stamp(&recalled.occurred_at) {
        Ok(stamp) => stamp,
        Err(fault) => {
            tracing::warn!(
                order = %recalled.kds_order_id,
                occurred_at = %recalled.occurred_at,
                fault = %fault,
                "refusing a KDS recall with an unbelievable stamp"
            );
            return false;
        }
    };
    let store = kasirmu_core::db::Store::new(db);
    // KDS-03: a served ticket must take the recall writer, not the
    // forward-only one. The writer also returns Ok with the unchanged
    // row for a stale recall (served after the event) and a
    // same-status no-op, so the verdict is whether the header status
    // actually moved, mirroring the desktop arm.
    let before = store
        .get_kds_order(&recalled.kds_order_id)
        .ok()
        .flatten()
        .map(|order| order.status);
    match store.apply_remote_kds_recall_at(
        &recalled.kds_order_id,
        &recalled.recall_to,
        Some(occurred_at.as_str()),
    ) {
        Ok(order) => before.as_deref() != Some(order.status.as_str()),
        Err(e) => {
            tracing::warn!(
                error = %e,
                order = %recalled.kds_order_id,
                "failed to apply a replicated KDS recall"
            );
            false
        }
    }
}

/// Apply one replicated `kds.line_item_bumped` event to the local
/// store, reporting whether the line actually moved.
///
/// Kept here, out of `setup_lan` (`cfg(not(test))`), so the receive arm
/// is testable against a real store without a Tauri app. The verdict
/// is the announce decision's input: a replayed bump the forward-only
/// machine absorbs and a bump naming another ticket changed nothing
/// and must not announce a board change (the desktop arm judges
/// Applied vs NotApplied the same way).
pub(crate) fn apply_line_bumped(db: &rusqlite::Connection, bump: &KdsLineItemBumped) -> bool {
    let store = kasirmu_core::db::Store::new(db);
    // The wire contract scopes this event by (kds_order_id, line_item_id):
    // the producer always names the line's parent ticket. This arm used
    // only line_item_id, so a bump claiming one ticket moved a line on
    // another — and a blank or unknown ticket scope moved it too. The
    // caller holds the db lock across the arm, so the membership check
    // and the write cannot be split by another LAN event. A line this
    // board has not ingested under the named ticket is refused loudly
    // rather than applied wherever the line id happens to live.
    let before = store
        .get_kds_order_lines(&bump.kds_order_id)
        .ok()
        .and_then(|lines| {
            lines
                .into_iter()
                .find(|l| l.id == bump.line_item_id)
                .map(|l| l.item_status)
        });
    if before.is_none() {
        tracing::warn!(
            order = %bump.kds_order_id,
            line = %bump.line_item_id,
            "refusing a KDS line bump whose line does not belong to the named ticket"
        );
        return false;
    }
    match store.try_apply_remote_kds_line_bump(&bump.line_item_id, &bump.to_status) {
        // A refusal is a stale replay the state machine absorbed
        // (`Ok(false)`); only a real failure deserves a log line. A
        // same-status replay is a true no-op in the writer but still
        // reports `Ok(true)`, so the verdict also requires the line
        // status to have actually moved, as the recall arm judges
        // its header.
        Ok(applied) => applied && before.as_deref() != Some(bump.to_status.as_str()),
        Err(e) => {
            tracing::warn!(
                error = %e,
                line = %bump.line_item_id,
                "failed to apply a replicated KDS line bump"
            );
            false
        }
    }
}

/// Apply one discovery queue snapshot to the local store, reporting
/// how many tickets landed.
///
/// Kept here, out of `setup_lan` (`cfg(not(test))`), so the batch arm
/// is testable against a real store without a Tauri app. Each ticket
/// passes the same plausibility gate as a placed event before ingest.
///
/// A ticket id appearing twice in one snapshot refuses both copies:
/// the snapshot is one capture, so a repeat is wire drift or a forged
/// cleartext batch, and ingest cannot reconcile two copies -- the
/// header upsert is last-wins but keeps the first copy's `sale_id`,
/// while lines and station targets union, leaving a hybrid ticket
/// whose header counts one copy's dishes over both copies' lines,
/// routed to stations neither copy alone chose, with a phantom sale
/// row minted for the losing copy. Refusing both keeps whatever the
/// board already holds; unambiguous tickets in the batch still apply.
/// The same refusal covers one line id carried by two different
/// tickets: each is plausible alone, but ingest upserts lines by id
/// and rewrites `kds_order_id`, so applying both would move the line
/// onto the second ticket and strand the first header counting it.
/// It also covers a line id already resident on the board under a
/// different ticket, whether or not that ticket is in the batch: a
/// producer mints a line under one ticket and never moves it, so a
/// carrier naming another ticket is the same drift, and applying it
/// would strand the resident header the same way. A ticket carrying
/// its own resident lines is the normal snapshot refresh and applies.
/// The landed count is the announce decision's input: a snapshot
/// whose every ticket was refused (duplicated, implausible,
/// board-resident, or a store failure at ingest) landed nothing and
/// must not announce a board change.
pub(crate) fn apply_discovered_queue(
    db: &rusqlite::Connection,
    tickets: &[KdsQueueTicket],
) -> usize {
    let mut seen = std::collections::HashSet::with_capacity(tickets.len());
    let mut duplicated = std::collections::HashSet::new();
    let mut line_owner = std::collections::HashMap::new();
    for ticket in tickets {
        if !seen.insert(ticket.order.id.as_str()) {
            duplicated.insert(ticket.order.id.as_str());
        }
        for line in ticket
            .line_items
            .iter()
            .filter(|l| l.kds_order_id == ticket.order.id)
        {
            if let Some(owner) = line_owner.insert(line.id.as_str(), ticket.order.id.as_str())
                && owner != ticket.order.id
            {
                duplicated.insert(owner);
                duplicated.insert(ticket.order.id.as_str());
            }
        }
    }
    // Board residency is read before any ticket in the batch ingests,
    // so the verdict cannot depend on batch order. A line whose
    // stored owner is a different ticket refuses its carrier; a
    // lookup that fails refuses too, rather than ingesting blind.
    for ticket in tickets {
        for line in ticket
            .line_items
            .iter()
            .filter(|l| l.kds_order_id == ticket.order.id)
        {
            if line_resident_elsewhere(db, &line.id, &ticket.order.id) {
                duplicated.insert(ticket.order.id.as_str());
            }
        }
    }
    let store = kasirmu_core::db::Store::new(db);
    let mut landed = 0;
    for ticket in tickets {
        if duplicated.contains(ticket.order.id.as_str()) {
            tracing::warn!(
                order = %ticket.order.id,
                "refusing a discovered KDS ticket duplicated in one snapshot or carrying a line resident on another ticket"
            );
            continue;
        }
        if !discovered_ticket_plausible(&ticket.order, &ticket.line_items) {
            tracing::warn!(
                order = %ticket.order.id,
                "refusing a discovered KDS ticket with impossible quantities, foreign lines, or unbelievable stamps"
            );
            continue;
        }
        // Plausibility bounded the header stamps; land their
        // canonical spelling, never the wire's, so text ordering
        // against locally stamped rows is time ordering. A blank
        // optional stamp is the legacy spelling of absent and
        // lands absent, not as text sorting before every stamp.
        let mut order = ticket.order.clone();
        if let Ok(received_at) = foundation::timestamp::bounded_stamp(&order.received_at) {
            order.received_at = received_at;
        }
        order.started_at =
            foundation::timestamp::canonical_optional_stamp(order.started_at.as_deref());
        order.ready_at = foundation::timestamp::canonical_optional_stamp(order.ready_at.as_deref());
        order.served_at =
            foundation::timestamp::canonical_optional_stamp(order.served_at.as_deref());
        let line_items: Vec<KdsLineItem> = ticket.line_items.iter().map(canonical_line).collect();
        match store.ingest_kds_order(&order, &line_items, &ticket.stations) {
            Ok(()) => landed += 1,
            Err(e) => {
                tracing::warn!(error = %e, order = %ticket.order.id, "failed to ingest a discovered KDS ticket");
            }
        }
    }
    landed
}

#[cfg(test)]
#[path = "kds_ticket_tests.rs"]
mod tests;

/// Whether `line_id` already lives on the board under a ticket other
/// than `owner_id`. Fail-closed: a lookup that fails counts as
/// resident elsewhere, rather than ingesting blind over a line that
/// may belong to another ticket.
fn line_resident_elsewhere(db: &rusqlite::Connection, line_id: &str, owner_id: &str) -> bool {
    let resident_owner: Result<Option<String>, rusqlite::Error> = db
        .query_row(
            "SELECT kds_order_id FROM kds_line_items WHERE id = ?1",
            rusqlite::params![line_id],
            |row| row.get(0),
        )
        .optional();
    match resident_owner {
        Ok(Some(owner)) => owner != owner_id,
        Ok(None) => false,
        Err(_) => true,
    }
}

/// Whether a discovery-snapshot ticket can describe a real ticket: a
/// positive header count, a non-blank `items_summary` (both core
/// doors that mint one -- ticket creation and the summary-only item
/// update -- refuse a trim-empty summary, and the fanout derives it
/// from the lines; ingest upserts it verbatim, so a blank one put a
/// counted ticket naming no dishes on the board and a refresh
/// carrying one blanked a resident ticket's stored summary; padding
/// is not judged, the core doors store a padded summary verbatim),
/// every line naming this ticket (ingest would otherwise move a
/// foreign line off its real ticket), no two lines
/// sharing one id (ingest upserts by id, so a repeat would collapse
/// to one stored row under a header counting both), and, for
/// structured lines, each quantity at least 1 with a sum that fits
/// `i64`, and header/line statuses in the kitchen vocabulary (an
/// unknown status would be stored verbatim and never surface on
/// the queue, which only shows pending/preparing/ready, while its
/// lines stay resident), a whitespace-only, padded, or
/// ASCII-lowercase `ticket_prefix` (stamped through core
/// normalization -- trimmed, ASCII-uppercased, blank as the
/// empty sentinel -- as on the placed door; ingested verbatim it
/// would relabel or blank a resident ticket's branch identity),
/// a blank `table_number` (copied from the bound `tables` row
/// or `None` for takeaway, as on the placed door; verbatim it
/// would blank a resident ticket's table), a non-positive
/// `display_number` (daily
/// counter from 1, or `None` legacy), a negative
/// `prep_time_seconds` (only ever 0 or a clamped duration), a
/// negative or duplicated `line_position` (producer-enumerated
/// 0-based and unique per ticket; the board orders by course
/// then position with no tiebreak, so either would reorder or
/// ambiguously order the ticket's dishes), a blank, padded, or
/// legacy-spelled line `course` (normalized at
/// assignment, as on the placed door; verbatim it would demote a
/// resident line behind the beverage course), a blank, padded, or
/// over-long line `display_name` (minted from the product row:
/// trimmed, non-empty, at most 255 characters, as on the placed
/// door; ingested verbatim it would blank a resident ticket's
/// dish name and summary), or an unbelievable
/// header stamp (`received_at` is the board's text ordering key
/// and the progress stamps feed text comparisons in the merge
/// and recall doors, so a garbled, pre-floor, or far-future
/// stamp wedges the ticket exactly as on the placed-event door;
/// a blank optional stamp is the legacy spelling of absent), or
/// an unbelievable line stamp (the lines' `created_at` and
/// progress stamps reach ingest verbatim and the progress merge
/// never replaces a stamped value, so a garbled or far-future
/// line stamp wedges that line exactly as a header stamp wedges
/// the ticket; believable line stamps land canonical).
/// The foundation default tolerance (24h) applies, as there: a
/// snapshot is a kitchen queue, and refusing a real ticket over
/// a peer clock minutes fast loses the dish.
/// Header-only legacy tickets (no lines) keep
/// their positive
/// header count. The header count is not required to equal the line
/// sum: a summary-only item update can legitimately set it
/// independently of the stored lines.
pub(crate) fn discovered_ticket_plausible(order: &KdsOrder, lines: &[KdsLineItem]) -> bool {
    let mut line_ids = std::collections::HashSet::with_capacity(lines.len());
    let mut line_positions = std::collections::HashSet::with_capacity(lines.len());
    order.item_count >= 1
        && !order.items_summary.trim().is_empty()
        && foundation::timestamp::bounded_stamp(&order.received_at).is_ok()
        && [
            order.started_at.as_deref(),
            order.ready_at.as_deref(),
            order.served_at.as_deref(),
        ]
        .iter()
        .all(|stamp| {
            stamp.is_none_or(|stamp| {
                stamp.trim().is_empty() || foundation::timestamp::bounded_stamp(stamp).is_ok()
            })
        })
        && ticket_prefix_believable(&order.ticket_prefix)
        && table_number_believable(order.table_number.as_deref())
        && order.display_number.is_none_or(|n| n >= 1)
        && order.prep_time_seconds >= 0
        && kds_status_known(&order.status)
        && lines.iter().all(|l| {
            l.kds_order_id == order.id
                && kds_status_known(&l.item_status)
                && l.line_position >= 0
                && line_course_believable(l)
                && line_display_name_believable(l)
                && line_stamps_believable(l)
                && line_ids.insert(l.id.as_str())
                && line_positions.insert(l.line_position)
        })
        && line_item_count(lines).is_some()
}

/// Whether a line's `course` is a shape the producer can mint:
/// every assignment door runs it through
/// `foundation::cart::normalize_course` (via `CartLine::set_course`),
/// which trims surrounding whitespace, clears a blank course to
/// `None`, and rewrites the legacy "drinks" spelling to
/// "beverage". The vocabulary is not judged -- normalization bounds
/// the shape, not the words, so a trimmed custom course still
/// lands -- and neither is length, which no producer door bounds.
fn line_course_believable(line: &KdsLineItem) -> bool {
    line.course.as_deref().is_none_or(|course| {
        !course.trim().is_empty() && course.trim() == course && course != "drinks"
    })
}

/// Whether a line's `display_name` is a shape the producer can
/// mint: it resolves the name from the product row
/// (`product_name_by_sku`, falling back to the sku), and every
/// product write path stores that name trimmed, non-empty, and at
/// most 255 characters. Control characters are not judged here:
/// the product doors do not refuse them, so a name carrying one
/// can be producer-minted and must still land.
fn line_display_name_believable(line: &KdsLineItem) -> bool {
    let name = &line.display_name;
    !name.trim().is_empty() && name.trim() == name && name.chars().count() <= 255
}

/// Whether a ticket's `ticket_prefix` is a shape the producer can
/// mint: it stamps the location config through core
/// `normalize_ticket_prefix`, which trims surrounding whitespace,
/// ASCII-uppercases, and stamps a blank config as the empty
/// no-prefix sentinel -- so a believable prefix is a fixed point
/// of that normalization. The vocabulary, length, and non-ASCII
/// case are not judged: normalization bounds none of them, so an
/// internal-space or non-ASCII-lowercase prefix can be
/// producer-minted and must still land.
fn ticket_prefix_believable(prefix: &str) -> bool {
    prefix.trim() == prefix && prefix.to_ascii_uppercase() == prefix
}

/// Whether a ticket's `table_number` is a shape the producer can
/// mint: it copies the `tables` row bound to the sale (core
/// `complete_sale_to_kds_fanout`), or `None` for takeaway, and
/// every table write door refuses a blank name -- so a present
/// table is never blank. Padding and length are not judged: the
/// table doors store the name untrimmed and unbounded, so a
/// padded or long name can be producer-minted and must land.
fn table_number_believable(table_number: Option<&str>) -> bool {
    table_number.is_none_or(|table| !table.trim().is_empty())
}

/// Whether a line's own stamps can be believed: `created_at` is
/// required (the producer mints it, the column is NOT NULL), so it
/// must bound like a header `received_at`; the progress stamps are
/// blank-or-absent legacy or must bound, like the header's. The
/// foundation default tolerance (24h) applies, as on both doors.
fn line_stamps_believable(line: &KdsLineItem) -> bool {
    foundation::timestamp::bounded_stamp(&line.created_at).is_ok()
        && [
            line.started_at.as_deref(),
            line.ready_at.as_deref(),
            line.served_at.as_deref(),
        ]
        .iter()
        .all(|stamp| {
            stamp.is_none_or(|stamp| {
                stamp.trim().is_empty() || foundation::timestamp::bounded_stamp(stamp).is_ok()
            })
        })
}

/// The line with its stamps in the canonical spelling to store:
/// `created_at` re-rendered (the gate already bounded it), a blank
/// optional stamp absent. Callers gate with
/// [`line_stamps_believable`] first.
fn canonical_line(line: &KdsLineItem) -> KdsLineItem {
    let mut line = line.clone();
    if let Ok(created_at) = foundation::timestamp::bounded_stamp(&line.created_at) {
        line.created_at = created_at;
    }
    line.started_at = foundation::timestamp::canonical_optional_stamp(line.started_at.as_deref());
    line.ready_at = foundation::timestamp::canonical_optional_stamp(line.ready_at.as_deref());
    line.served_at = foundation::timestamp::canonical_optional_stamp(line.served_at.as_deref());
    line
}

/// Whether a wire status is in the kitchen vocabulary a producer
/// can store (`KdsStatus::as_str` values).
fn kds_status_known(status: &str) -> bool {
    matches!(
        status,
        "pending" | "preparing" | "ready" | "served" | "cancelled"
    )
}

/// Sum of line quantities, or `None` when any quantity is below 1 or the
/// sum overflows `i64`.
fn line_item_count(lines: &[KdsLineItem]) -> Option<i64> {
    let mut item_count: i64 = 0;
    for item in lines {
        if item.qty < 1 {
            return None;
        }
        item_count = item_count.checked_add(item.qty)?;
    }
    Some(item_count)
}

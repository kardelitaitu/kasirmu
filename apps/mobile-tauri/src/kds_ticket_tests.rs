use super::{
    apply_discovered_queue, apply_line_bumped, apply_placed, apply_recalled,
    discovered_ticket_plausible, order_from_placed,
};
use kasirmu_core::KdsLineItem;
use kasirmu_core::KdsOrder;
use kasirmu_lan::{KdsLineItemBumped, KdsOrderPlaced, KdsOrderRecalled, KdsQueueTicket};

fn line(id: &str, qty: i64) -> KdsLineItem {
    KdsLineItem {
        id: id.into(),
        kds_order_id: "kds-1".into(),
        sku: "SOUP".into(),
        display_name: "Soup".into(),
        qty,
        course: None,
        modifiers: vec![],
        line_position: 0,
        item_status: "pending".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2026-12-28T10:00:00Z".into(),
    }
}

fn line_at(id: &str, qty: i64, line_position: i64) -> KdsLineItem {
    let mut item = line(id, qty);
    item.line_position = line_position;
    item
}

fn placed(items: Vec<KdsLineItem>) -> KdsOrderPlaced {
    KdsOrderPlaced {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: None,
        stations: vec!["kitchen-1".into()],
        display_number: Some(7),
        table_number: Some("T5".into()),
        ticket_prefix: String::default(),
        items,
        notes: String::default(),
        priority: false,
        occurred_at: "2026-12-28T10:00:00Z".into(),
    }
}

#[test]
fn a_real_ticket_builds_with_its_item_count_and_summary() {
    let order = order_from_placed(&placed(vec![line("l-1", 2), line_at("l-2", 3, 1)]))
        .expect("positive quantities describe a real ticket");
    assert_eq!(order.item_count, 5);
    assert_eq!(order.items_summary, "2x Soup, 3x Soup");
    assert_eq!(order.status, "pending");
    assert_eq!(order.target_instance_id.as_deref(), Some("kitchen-1"));
}

#[test]
fn zero_or_negative_quantities_refuse_the_whole_ticket() {
    // qty is documented at least 1; a zero or negative line is wire drift
    // or a forged cleartext event, and ingesting it puts a negative
    // item_count on the kitchen queue.
    assert!(order_from_placed(&placed(vec![line("l-1", 0)])).is_none());
    assert!(order_from_placed(&placed(vec![line("l-1", 2), line_at("l-2", -5, 1)])).is_none());
}

#[test]
fn quantities_summing_past_i64_refuse_instead_of_wrapping() {
    assert!(
        order_from_placed(&placed(vec![line("l-1", i64::MAX), line_at("l-2", 1, 1)])).is_none(),
        "an overflowing item_count must refuse, not wrap negative or panic"
    );
}

fn discovered(item_count: i64) -> KdsOrder {
    KdsOrder {
        id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: None,
        target_instance_id: None,
        status: "pending".into(),
        items_summary: "Soup".into(),
        item_count,
        display_number: Some(7),
        received_at: "2026-12-28T10:00:00Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: Some("kitchen".into()),
        notes: String::default(),
        table_number: None,
        priority: false,
        ticket_prefix: String::default(),
    }
}

#[test]
fn discovered_tickets_with_impossible_quantities_are_refused() {
    // The discovery snapshot is the twin of the placed event: it reaches
    // ingest whole, so a zero/negative line, an overflowing line sum, or
    // a non-positive header count would land verbatim on the queue.
    assert!(discovered_ticket_plausible(
        &discovered(5),
        &[line("l-1", 2), line_at("l-2", 3, 1)]
    ));
    assert!(
        discovered_ticket_plausible(&discovered(5), &[]),
        "header-only legacy"
    );
    assert!(!discovered_ticket_plausible(
        &discovered(0),
        &[line("l-1", 1)]
    ));
    assert!(!discovered_ticket_plausible(&discovered(-3), &[]));
    assert!(!discovered_ticket_plausible(
        &discovered(1),
        &[line("l-1", 0)]
    ));
    assert!(!discovered_ticket_plausible(
        &discovered(1),
        &[line("l-1", 2), line_at("l-2", -5, 1)]
    ));
    assert!(!discovered_ticket_plausible(
        &discovered(i64::MAX),
        &[line("l-1", i64::MAX), line_at("l-2", 1, 1)]
    ));
}

fn seed_served_ticket(db: &rusqlite::Connection) {
    let order = KdsOrder {
        id: "kds-line-recall".into(),
        sale_id: "sale-line-recall".into(),
        store_id: None,
        target_instance_id: None,
        status: "served".into(),
        items_summary: "Steak".into(),
        item_count: 1,
        display_number: Some(7),
        ticket_prefix: String::default(),
        received_at: "2026-12-28T09:00:00Z".into(),
        started_at: Some("2026-12-28T09:05:00Z".into()),
        ready_at: Some("2026-12-28T09:20:00Z".into()),
        served_at: Some("2026-12-28T09:25:00Z".into()),
        prep_time_seconds: 900,
        kitchen_zone: Some("kitchen".into()),
        notes: String::default(),
        table_number: None,
        priority: false,
    };
    let mut served_line = line("kds-line-recall-line", 1);
    served_line.kds_order_id = "kds-line-recall".into();
    served_line.item_status = "served".into();
    served_line.started_at = Some("2026-12-28T09:05:00Z".into());
    served_line.ready_at = Some("2026-12-28T09:20:00Z".into());
    served_line.served_at = Some("2026-12-28T09:25:00Z".into());
    kasirmu_core::db::Store::new(db)
        .ingest_kds_order(&order, &[served_line], &[])
        .unwrap();
}

fn recalled(line_item_id: Option<&str>) -> KdsOrderRecalled {
    KdsOrderRecalled {
        kds_order_id: "kds-line-recall".into(),
        sale_id: "sale-line-recall".into(),
        line_item_id: line_item_id.map(str::to_string),
        stations: Vec::new(),
        recall_to: "preparing".into(),
        reason: None,
        occurred_at: "2026-12-28T10:00:00Z".into(),
    }
}

fn ticket_status(db: &rusqlite::Connection) -> String {
    kasirmu_core::db::Store::new(db)
        .get_kds_order("kds-line-recall")
        .unwrap()
        .expect("seeded ticket")
        .status
}

#[test]
fn line_scoped_recall_does_not_recall_the_whole_ticket() {
    // The wire contract: `line_item_id: Some(..)` recalls ONE line,
    // `None` recalls the whole ticket. The receive arm ignored the
    // field and always ran the whole-ticket recall writer, so a peer
    // recalling a single dish un-served the entire ticket on this
    // board — every line back to preparing, served_at cleared.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_recalled(&db, &recalled(Some("kds-line-recall-line")));
    assert_eq!(
        ticket_status(&db),
        "served",
        "a line-scoped recall must not recall the whole ticket"
    );
}

#[test]
fn blank_line_scoped_recall_does_not_recall_the_whole_ticket() {
    // `Some("  ")` names no line; it is wire drift, not a whole-ticket
    // recall (that spelling is `None`).
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_recalled(&db, &recalled(Some("  ")));
    assert_eq!(ticket_status(&db), "served");
}

#[test]
fn whole_ticket_recall_still_applies() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_recalled(&db, &recalled(None));
    assert_eq!(ticket_status(&db), "preparing");
}

fn recalled_to(recall_to: &str) -> KdsOrderRecalled {
    let mut event = recalled(None);
    event.recall_to = recall_to.to_string();
    event
}

#[test]
fn recall_with_an_implausible_target_status_moves_nothing() {
    // Both producers publish Recalled only for a resulting status of
    // preparing or pending (ready has its own OrderReady event;
    // served/cancelled publish nothing). This arm passed recall_to
    // straight to the core router, which routes a non-served ticket
    // through the forward-only writer -- so a recall claiming
    // cancelled cancelled a live ticket, one claiming served served
    // a ready ticket, and one claiming ready un-served a served
    // ticket under a spelling no producer emits. Implausible target
    // statuses are wire drift, refused whole (desktop twin 5934fefa9).
    for (seeded, recall_to) in [
        ("preparing", "cancelled"),
        ("ready", "served"),
        ("served", "ready"),
        ("preparing", "bogus"),
        ("preparing", ""),
    ] {
        let db = kasirmu_core::migrations::fresh_db();
        seed_served_ticket(&db);
        db.execute(
            "UPDATE kds_orders SET status = ?1 WHERE id = 'kds-line-recall'",
            [seeded],
        )
        .unwrap();
        apply_recalled(&db, &recalled_to(recall_to));
        assert_eq!(
            ticket_status(&db),
            seeded,
            "recall_to {recall_to:?} must not move a {seeded} ticket"
        );
    }
    // The legitimate producer spellings still apply.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    db.execute(
        "UPDATE kds_orders SET status = 'pending' WHERE id = 'kds-line-recall'",
        [],
    )
    .unwrap();
    apply_recalled(&db, &recalled_to("pending"));
    assert_eq!(ticket_status(&db), "pending");
    apply_recalled(&db, &recalled_to("preparing"));
    assert_eq!(ticket_status(&db), "preparing");
}

#[test]
fn recall_with_an_unbelievable_stamp_moves_nothing() {
    // The stamp is the stale-recall guard's only input: core discards
    // a recall no newer than `served_at`, and an unreadable stamp
    // counts as not newer -- but a far-future stamp defeats the
    // guard outright, so a recall generated before the ticket was
    // served, buffered by a peer whose clock is broken far ahead,
    // read as newer than any `served_at` and un-served the finished
    // ticket on this board. The pending -> preparing spelling has
    // no core stamp check at all, so a garbled stamp moved it too.
    // Refuse an unbelievable stamp whole, mirroring the desktop
    // recall arm; the foundation default tolerance (24h) still
    // admits a peer clock minutes fast.
    for stamp in [
        "9999-12-31T23:59:59Z",
        "not-a-timestamp",
        "1999-12-31T23:59:59Z",
        "",
        " 2026-12-28T10:00:00Z",
    ] {
        let db = kasirmu_core::migrations::fresh_db();
        seed_served_ticket(&db);
        let mut event = recalled(None);
        event.occurred_at = stamp.into();
        assert!(
            !apply_recalled(&db, &event),
            "stamp {stamp:?} must not report a board change"
        );
        assert_eq!(
            ticket_status(&db),
            "served",
            "stamp {stamp:?} must not un-serve the ticket"
        );
    }
    // No core stamp check guards the forward spelling either.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    db.execute(
        "UPDATE kds_orders SET status = 'pending' WHERE id = 'kds-line-recall'",
        [],
    )
    .unwrap();
    let mut event = recalled(None);
    event.occurred_at = "not-a-timestamp".into();
    assert!(!apply_recalled(&db, &event));
    assert_eq!(ticket_status(&db), "pending");
    // A believable stamp still applies.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    assert!(apply_recalled(&db, &recalled(None)));
    assert_eq!(ticket_status(&db), "preparing");
}

fn seed_pending_ticket(db: &rusqlite::Connection, order_id: &str, line_id: &str) {
    let mut order = discovered(1);
    order.id = order_id.into();
    order.sale_id = format!("sale-{order_id}");
    let mut pending_line = line(line_id, 1);
    pending_line.kds_order_id = order_id.into();
    kasirmu_core::db::Store::new(db)
        .ingest_kds_order(&order, &[pending_line], &[])
        .unwrap();
}

fn bumped(kds_order_id: &str, line_item_id: &str) -> KdsLineItemBumped {
    KdsLineItemBumped {
        kds_order_id: kds_order_id.into(),
        sale_id: "sale-kds-1".into(),
        line_item_id: line_item_id.into(),
        stations: Vec::new(),
        to_status: "preparing".into(),
        bumped_by: None,
        occurred_at: "2026-12-28T10:00:00Z".into(),
    }
}

fn line_status(db: &rusqlite::Connection, order_id: &str, line_id: &str) -> String {
    kasirmu_core::db::Store::new(db)
        .get_kds_order_lines(order_id)
        .unwrap()
        .into_iter()
        .find(|l| l.id == line_id)
        .expect("seeded line")
        .item_status
}

#[test]
fn line_bump_naming_another_ticket_does_not_bump_this_line() {
    // The wire contract scopes the event by (kds_order_id, line_item_id):
    // the producer always names the line's parent ticket. The receive arm
    // used only line_item_id, so a bump claiming ticket A moved a line on
    // ticket B — the line-scoped twin of the whole-ticket recall bug.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    seed_pending_ticket(&db, "kds-b", "line-b");
    apply_line_bumped(&db, &bumped("kds-a", "line-b"));
    assert_eq!(
        line_status(&db, "kds-b", "line-b"),
        "pending",
        "a bump naming another ticket must not move this ticket's line"
    );
    assert_eq!(line_status(&db, "kds-a", "line-a"), "pending");
}

#[test]
fn line_bump_naming_its_own_ticket_still_applies() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    apply_line_bumped(&db, &bumped("kds-a", "line-a"));
    assert_eq!(line_status(&db, "kds-a", "line-a"), "preparing");
}

#[test]
fn line_bump_with_blank_or_unknown_scope_moves_nothing() {
    // Blank scope names no ticket; an unknown ticket is a bump for a
    // ticket this board never ingested. Neither may move a line.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    apply_line_bumped(&db, &bumped("", "line-a"));
    apply_line_bumped(&db, &bumped("kds-a", ""));
    apply_line_bumped(&db, &bumped("kds-ghost", "line-a"));
    assert_eq!(line_status(&db, "kds-a", "line-a"), "pending");
}

#[test]
fn bump_and_recall_report_whether_the_board_actually_changed() {
    // The announce decision in `setup_lan` needs a verdict, not an
    // attempt: a replayed bump the forward-only machine absorbs, a
    // bump naming another ticket, a line-scoped recall refused whole,
    // and a stale recall the core discards all changed nothing, yet
    // the arm announced `kds:orders-changed` for each -- a refetch of
    // an unchanged board on the normal reconnect/replay shape. The
    // desktop arm already judges Applied vs NotApplied this way.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    assert!(
        apply_line_bumped(&db, &bumped("kds-a", "line-a")),
        "a bump that moved the line reports applied"
    );
    assert!(
        !apply_line_bumped(&db, &bumped("kds-a", "line-a")),
        "a replayed bump absorbed by the forward-only machine reports not applied"
    );
    assert!(
        !apply_line_bumped(&db, &bumped("kds-ghost", "line-a")),
        "a bump naming an unknown ticket reports not applied"
    );

    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    assert!(
        !apply_recalled(&db, &recalled(Some("kds-line-recall-line"))),
        "a refused line-scoped recall reports not applied"
    );
    let mut stale = recalled(None);
    stale.occurred_at = "2026-12-28T09:20:00Z".into();
    assert!(
        !apply_recalled(&db, &stale),
        "a stale recall discarded by the core reports not applied"
    );
    assert_eq!(ticket_status(&db), "served");
    assert!(
        apply_recalled(&db, &recalled(None)),
        "a whole-ticket recall that moved the header reports applied"
    );
    assert_eq!(ticket_status(&db), "preparing");
    assert!(
        !apply_recalled(&db, &recalled(None)),
        "a same-status recall that moved nothing reports not applied"
    );
}

#[test]
fn placed_ticket_with_a_line_naming_another_ticket_is_refused() {
    // Ingest upserts lines by id and rewrites kds_order_id from the
    // payload, so a placed ticket carrying a line that names another
    // ticket would move that line off its real ticket (or fail the
    // whole ingest on the foreign key when that ticket is unknown).
    // The producer mints lines under their own ticket; anything else
    // is wire drift and the ticket is refused whole.
    let mut foreign = line_at("l-foreign", 1, 1);
    foreign.kds_order_id = "kds-other".into();
    assert!(order_from_placed(&placed(vec![line("l-1", 1), foreign])).is_none());
    assert!(order_from_placed(&placed(vec![line("l-1", 1)])).is_some());
}

#[test]
fn discovered_ticket_with_a_line_naming_another_ticket_is_refused() {
    // The discovery snapshot reaches the same ingest whole: a line
    // naming another ticket would be moved off that ticket here.
    let mut foreign = line("l-foreign", 1);
    foreign.kds_order_id = "kds-other".into();
    assert!(!discovered_ticket_plausible(&discovered(1), &[foreign]));
    assert!(discovered_ticket_plausible(
        &discovered(1),
        &[line("l-1", 1)]
    ));
}

#[test]
fn placed_ticket_with_no_items_is_refused() {
    // A placed event carries no header count: the count and summary are
    // derived from its lines, so zero lines build a pending ticket with
    // item_count 0 and an empty summary — a phantom on the kitchen
    // queue, and on re-place ingest would overwrite a real ticket's
    // summary/count with those empties while its lines remain. The
    // discovery twin already requires a positive count and core
    // refuses empty line_items / non-positive item_count; a producer
    // mints a ticket only for a zone with items.
    assert!(order_from_placed(&placed(vec![])).is_none());
    assert!(order_from_placed(&placed(vec![line("l-1", 1)])).is_some());
}

#[test]
fn placed_ticket_with_duplicate_line_ids_is_refused() {
    // Ingest upserts lines by id, so two lines sharing one id collapse
    // to a single stored row (the second overwriting the first) while
    // the header count and summary derived here still count both --
    // the queue would promise dishes no stored line can be bumped for,
    // and a bump/recall naming that id is ambiguous. A producer mints
    // one id per line; a repeat is wire drift, refused whole.
    assert!(order_from_placed(&placed(vec![line("l-1", 2), line_at("l-1", 3, 1)])).is_none());
    assert!(order_from_placed(&placed(vec![line("l-1", 2), line_at("l-2", 3, 1)])).is_some());
}

#[test]
fn discovered_ticket_with_duplicate_line_ids_is_refused() {
    // The discovery twin of the placed-ticket hole: ingest upserts
    // lines by id, so two lines sharing one id collapse to a single
    // stored row (the second overwriting the first) while the wire
    // header count and summary land verbatim -- the queue promises
    // dishes no stored line can be bumped for. Refused whole, like
    // every other implausible discovery ticket.
    assert!(!discovered_ticket_plausible(
        &discovered(5),
        &[line("l-1", 2), line_at("l-1", 3, 1)]
    ));
    assert!(discovered_ticket_plausible(
        &discovered(5),
        &[line("l-1", 2), line_at("l-2", 3, 1)]
    ));
}

fn queue_ticket(
    id: &str,
    sale_id: &str,
    summary: &str,
    item_count: i64,
    line_id: &str,
    qty: i64,
    station: &str,
) -> KdsQueueTicket {
    let mut order = discovered(item_count);
    order.id = id.into();
    order.sale_id = sale_id.into();
    order.items_summary = summary.into();
    let mut ticket_line = line(line_id, qty);
    ticket_line.kds_order_id = id.into();
    KdsQueueTicket {
        order,
        line_items: vec![ticket_line],
        stations: vec![station.into()],
    }
}

#[test]
fn duplicate_ticket_ids_in_one_discovery_batch_are_refused() {
    // A snapshot is one capture of the queue, so one ticket id can
    // appear once. Two copies naming different sales, lines and
    // stations are wire drift or a forged cleartext snapshot, and
    // ingest cannot reconcile them: the header upsert is last-wins
    // (but keeps the first copy's sale_id), lines and station
    // targets union, so the board would show the second copy's
    // summary/count over both copies' lines -- dishes the header
    // never counted, routed to a station neither copy alone chose,
    // with a phantom sale row minted for the losing copy. Neither
    // copy is trusted; the ticket already on the board and the
    // unambiguous tickets in the batch are untouched.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-dup", "line-orig");
    apply_discovered_queue(
        &db,
        &[
            queue_ticket("kds-dup", "sale-1", "2x Soup", 2, "line-a", 2, "grill"),
            queue_ticket("kds-ok", "sale-ok", "1x Soup", 1, "line-ok", 1, "grill"),
            queue_ticket("kds-dup", "sale-2", "3x Steak", 3, "line-b", 3, "fryer"),
        ],
    );
    let store = kasirmu_core::db::Store::new(&db);
    let kept = store
        .get_kds_order("kds-dup")
        .unwrap()
        .expect("the pre-existing ticket stays");
    assert_eq!(kept.items_summary, "Soup");
    assert_eq!(kept.item_count, 1);
    assert_eq!(kept.sale_id, "sale-kds-dup");
    let kept_lines: Vec<String> = store
        .get_kds_order_lines("kds-dup")
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(kept_lines, vec!["line-orig".to_string()]);
    assert!(
        store.get_kds_order("kds-ok").unwrap().is_some(),
        "an unambiguous ticket in the same batch still ingests"
    );
}

#[test]
fn distinct_ticket_ids_in_one_discovery_batch_all_ingest() {
    let db = kasirmu_core::migrations::fresh_db();
    apply_discovered_queue(
        &db,
        &[
            queue_ticket("kds-a", "sale-a", "1x Soup", 1, "line-a", 1, "grill"),
            queue_ticket("kds-b", "sale-b", "1x Soup", 1, "line-b", 1, "fryer"),
        ],
    );
    let store = kasirmu_core::db::Store::new(&db);
    assert!(store.get_kds_order("kds-a").unwrap().is_some());
    assert!(store.get_kds_order("kds-b").unwrap().is_some());
}

#[test]
fn duplicate_line_ids_across_tickets_in_one_discovery_batch_are_refused() {
    // Each ticket is plausible alone -- its line names its own ticket
    // and no id repeats within it -- but one line id cannot belong to
    // two tickets in one snapshot. Ingest upserts lines by id and
    // rewrites kds_order_id, so applying both would move the shared
    // line onto the second ticket, leaving the first header counting
    // dishes it no longer holds. Like a duplicated ticket id, neither
    // carrier is trusted: both are refused, the board keeps what it
    // already holds, and unambiguous tickets still ingest.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-orig");
    apply_discovered_queue(
        &db,
        &[
            queue_ticket("kds-a", "sale-a2", "2x Soup", 2, "line-shared", 2, "grill"),
            queue_ticket("kds-ok", "sale-ok", "1x Soup", 1, "line-ok", 1, "grill"),
            queue_ticket("kds-b", "sale-b", "3x Steak", 3, "line-shared", 3, "fryer"),
        ],
    );
    let store = kasirmu_core::db::Store::new(&db);
    let kept = store
        .get_kds_order("kds-a")
        .unwrap()
        .expect("the pre-existing ticket stays");
    assert_eq!(kept.items_summary, "Soup");
    assert_eq!(kept.item_count, 1);
    assert_eq!(kept.sale_id, "sale-kds-a");
    let kept_lines: Vec<String> = store
        .get_kds_order_lines("kds-a")
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(kept_lines, vec!["line-orig".to_string()]);
    assert!(
        store.get_kds_order("kds-b").unwrap().is_none(),
        "the second carrier of the shared line id is refused too"
    );
    assert!(
        store.get_kds_order("kds-ok").unwrap().is_some(),
        "an unambiguous ticket in the same batch still ingests"
    );
}

#[test]
fn discovered_ticket_carrying_a_line_resident_on_another_ticket_is_refused() {
    // The board-resident twin of the within-batch duplicate: the batch
    // names the shared line once, so no within-batch check fires, but
    // the line already lives on the board under a ticket the batch
    // does not carry. Ingest upserts lines by id and rewrites
    // kds_order_id, so applying the carrier would move the line off
    // its resident ticket and strand that header counting dishes it
    // no longer holds. The carrier is refused whole; the resident
    // ticket and unambiguous tickets in the batch are untouched.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    let landed = apply_discovered_queue(
        &db,
        &[
            queue_ticket("kds-b", "sale-b", "3x Steak", 3, "line-a", 3, "fryer"),
            queue_ticket("kds-ok", "sale-ok", "1x Soup", 1, "line-ok", 1, "grill"),
        ],
    );
    assert_eq!(
        landed, 1,
        "only the unambiguous ticket landed; the residency-refused carrier is not counted"
    );
    let store = kasirmu_core::db::Store::new(&db);
    assert!(
        store.get_kds_order("kds-b").unwrap().is_none(),
        "the carrier of a board-resident line id is refused"
    );
    let kept = store
        .get_kds_order("kds-a")
        .unwrap()
        .expect("the resident ticket stays");
    assert_eq!(kept.items_summary, "Soup");
    assert_eq!(kept.item_count, 1);
    let kept_lines: Vec<String> = store
        .get_kds_order_lines("kds-a")
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(kept_lines, vec!["line-a".to_string()]);
    assert!(
        store.get_kds_order("kds-ok").unwrap().is_some(),
        "an unambiguous ticket in the same batch still ingests"
    );
}

#[test]
fn discovered_ticket_refreshing_its_own_resident_line_still_ingests() {
    // A snapshot refresh of a ticket already on the board carries
    // that ticket's own line ids; residency under the same ticket is
    // the normal re-ingest, not a move, and must still apply.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    let landed = apply_discovered_queue(
        &db,
        &[queue_ticket(
            "kds-a", "sale-a", "2x Soup", 2, "line-a", 2, "grill",
        )],
    );
    assert_eq!(landed, 1, "a refresh of its own resident line lands");
    let store = kasirmu_core::db::Store::new(&db);
    let refreshed = store
        .get_kds_order("kds-a")
        .unwrap()
        .expect("the refreshed ticket stays");
    assert_eq!(refreshed.items_summary, "2x Soup");
    assert_eq!(refreshed.item_count, 2);
    let lines = store.get_kds_order_lines("kds-a").unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].qty, 2);
}

fn placed_for(order_id: &str, items: Vec<KdsLineItem>) -> KdsOrderPlaced {
    let mut event = placed(items);
    event.kds_order_id = order_id.into();
    event.sale_id = format!("sale-{order_id}");
    event
}

#[test]
fn placed_ticket_carrying_a_line_resident_on_another_ticket_is_refused() {
    // The placed-event twin of the discovery board-resident hole: the
    // event is self-consistent -- its line names the event's own
    // ticket -- but that line id already lives on the board under a
    // different ticket. Ingest upserts lines by id and rewrites
    // kds_order_id, so applying the event would move the line off its
    // resident ticket and strand that header counting dishes it no
    // longer holds. The event is refused whole, fresh lines included;
    // the resident ticket is untouched.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    let mut moved = line("line-a", 3);
    moved.kds_order_id = "kds-b".into();
    let mut fresh = line_at("line-fresh", 1, 1);
    fresh.kds_order_id = "kds-b".into();
    assert!(
        !apply_placed(&db, &placed_for("kds-b", vec![moved, fresh])),
        "a residency-refused placed ticket reports that nothing landed"
    );
    let store = kasirmu_core::db::Store::new(&db);
    assert!(
        store.get_kds_order("kds-b").unwrap().is_none(),
        "the carrier of a board-resident line id is refused whole"
    );
    let kept = store
        .get_kds_order("kds-a")
        .unwrap()
        .expect("the resident ticket stays");
    assert_eq!(kept.items_summary, "Soup");
    assert_eq!(kept.item_count, 1);
    let kept_lines = store.get_kds_order_lines("kds-a").unwrap();
    assert_eq!(kept_lines.len(), 1);
    assert_eq!(kept_lines[0].id, "line-a");
    assert_eq!(kept_lines[0].qty, 1);
}

#[test]
fn placed_ticket_refreshing_its_own_resident_line_still_ingests() {
    // A re-place of a ticket already on the board carries that
    // ticket's own line ids; residency under the same ticket is the
    // normal refresh, not a move, and must still apply.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    let mut refresh = line("line-a", 2);
    refresh.kds_order_id = "kds-a".into();
    assert!(
        apply_placed(&db, &placed_for("kds-a", vec![refresh])),
        "a refresh of its own resident line reports that it landed"
    );
    let store = kasirmu_core::db::Store::new(&db);
    let refreshed = store
        .get_kds_order("kds-a")
        .unwrap()
        .expect("the refreshed ticket stays");
    assert_eq!(refreshed.items_summary, "2x Soup");
    assert_eq!(refreshed.item_count, 2);
    let lines = store.get_kds_order_lines("kds-a").unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].qty, 2);
}

#[test]
fn placed_ticket_with_an_unreadable_resident_owner_is_refused() {
    // Fail-closed: when the residency lookup itself fails, the event
    // must not ingest blind -- the line it carries may be resident
    // under another ticket. A blob owner is the lookup failure a
    // corrupt row produces; ingest alone would happily upsert over it.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         UPDATE kds_line_items SET kds_order_id = x'00ff' WHERE id = 'line-a';",
    )
    .unwrap();
    let mut moved = line("line-a", 3);
    moved.kds_order_id = "kds-b".into();
    assert!(
        !apply_placed(&db, &placed_for("kds-b", vec![moved])),
        "an unreadable resident owner reports that nothing landed"
    );
    let store = kasirmu_core::db::Store::new(&db);
    assert!(
        store.get_kds_order("kds-b").unwrap().is_none(),
        "an unreadable resident owner refuses the carrier"
    );
    let owner_type: String = db
        .query_row(
            "SELECT typeof(kds_order_id) FROM kds_line_items WHERE id = 'line-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(owner_type, "blob", "the resident line is not moved");
}

#[test]
fn placed_ticket_with_a_non_pending_line_is_refused() {
    // The producer publishes the placed event at creation, re-reading
    // the rows it just minted, so every line is pending. A line
    // claiming served/cancelled (or a blank/garbage status) under the
    // pending header this arm builds would never be cooked: ingest
    // stores the claimed status verbatim for a fresh line and the
    // forward-only bump machine cannot move a terminal line back, so
    // the queue promises a dish no bump can progress. Wire drift,
    // refused whole like every other implausible placed ticket.
    let mut served = line_at("l-served", 1, 1);
    served.item_status = "served".into();
    assert!(order_from_placed(&placed(vec![line("l-1", 1), served])).is_none());
    let mut blank = line("l-blank", 1);
    blank.item_status = String::default();
    assert!(order_from_placed(&placed(vec![blank])).is_none());
    assert!(order_from_placed(&placed(vec![line("l-1", 1)])).is_some());
}

#[test]
fn discovered_ticket_with_an_unknown_status_is_refused() {
    // A snapshot carries rows a producer stored, so header and line
    // statuses are always in the kitchen vocabulary. An unknown
    // status is wire drift: ingest stores it verbatim and the queue
    // only surfaces pending/preparing/ready, so the ticket would sit
    // invisible while its lines stay resident and block a later
    // legitimate carrier. Known mid-progress and terminal statuses
    // stay plausible -- adopting progress is the snapshot's job.
    let mut bogus_header = discovered(1);
    bogus_header.status = "bogus".into();
    assert!(!discovered_ticket_plausible(
        &bogus_header,
        &[line("l-1", 1)]
    ));
    let mut bogus_line = line("l-1", 1);
    bogus_line.item_status = "bogus".into();
    assert!(!discovered_ticket_plausible(&discovered(1), &[bogus_line]));
    let mut preparing = discovered(1);
    preparing.status = "preparing".into();
    let mut preparing_line = line("l-1", 1);
    preparing_line.item_status = "preparing".into();
    assert!(discovered_ticket_plausible(&preparing, &[preparing_line]));
    let mut served = discovered(1);
    served.status = "served".into();
    assert!(discovered_ticket_plausible(&served, &[line("l-1", 1)]));
}

#[test]
fn placed_ticket_with_a_non_positive_display_number_is_refused() {
    // The producer mints display_number from a daily counter that
    // starts at 1 (create_kds_order_fanout_in_tx), and legacy tickets
    // carry None. Zero or negative is wire drift: ingest upserts
    // display_number verbatim, so a re-place carrying one would
    // relabel a real ticket "#-5" on the board, the chit and the
    // ready announcement.
    for bad in [Some(0), Some(-5)] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.display_number = bad;
        assert!(order_from_placed(&event).is_none(), "{bad:?}");
    }
    let mut legacy = placed(vec![line("l-1", 1)]);
    legacy.display_number = None;
    assert!(order_from_placed(&legacy).is_some(), "None is legacy");
    let mut first = placed(vec![line("l-1", 1)]);
    first.display_number = Some(1);
    assert!(order_from_placed(&first).is_some(), "counter starts at 1");
}

#[test]
fn discovered_ticket_with_implausible_numeric_header_fields_is_refused() {
    // Snapshot twin of the placed gate, plus prep_time_seconds: the
    // producer only ever stores 0 (mint/recall) or a clamped
    // served-minus-started duration, so a negative prep is wire
    // drift that ingest would store verbatim on a fresh ticket.
    // Zero prep and a missing display number stay plausible.
    for bad in [Some(0), Some(-1)] {
        let mut order = discovered(1);
        order.display_number = bad;
        assert!(
            !discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "{bad:?}"
        );
    }
    let mut negative_prep = discovered(1);
    negative_prep.prep_time_seconds = -1;
    assert!(!discovered_ticket_plausible(
        &negative_prep,
        &[line("l-1", 1)]
    ));
    let mut legacy = discovered(1);
    legacy.display_number = None;
    assert!(discovered_ticket_plausible(&legacy, &[line("l-1", 1)]));
    let mut served = discovered(1);
    served.status = "served".into();
    served.prep_time_seconds = 900;
    assert!(discovered_ticket_plausible(&served, &[line("l-1", 1)]));
}

#[test]
fn placed_ticket_with_implausible_line_positions_is_refused() {
    // The producer mints line_position by enumerating the ticket's
    // lines (create_kds_line_items_in_tx), so positions are 0-based
    // and unique per ticket, and the board reads lines ORDER BY
    // course, line_position with no tiebreak. A negative position
    // jumps its dish ahead of position 0 within its course, and two
    // lines sharing one position leave their order -- and which
    // same-sku line a later item replacement carries progress onto,
    // FIFO in position order -- to chance. Ingest upserts
    // line_position verbatim, so a forged re-place could reorder a
    // resident ticket's dishes either way. Wire drift, refused
    // whole; distinct non-negative positions stay plausible.
    assert!(order_from_placed(&placed(vec![line_at("l-1", 1, -1)])).is_none());
    assert!(order_from_placed(&placed(vec![line_at("l-1", 1, 0), line_at("l-2", 1, 0)])).is_none());
    assert!(order_from_placed(&placed(vec![line_at("l-1", 1, 0), line_at("l-2", 1, 1)])).is_some());
}

#[test]
fn discovered_ticket_with_implausible_line_positions_is_refused() {
    // Snapshot twin of the placed gate: a snapshot carries rows a
    // producer stored, whose positions are 0-based and unique per
    // ticket. A negative or duplicated position is wire drift that
    // ingest would store verbatim, reordering the ticket's dishes
    // (or leaving their order ambiguous) on this board.
    assert!(!discovered_ticket_plausible(
        &discovered(1),
        &[line_at("l-1", 1, -1)]
    ));
    assert!(!discovered_ticket_plausible(
        &discovered(2),
        &[line_at("l-1", 1, 0), line_at("l-2", 1, 0)]
    ));
    assert!(discovered_ticket_plausible(
        &discovered(2),
        &[line_at("l-1", 1, 0), line_at("l-2", 1, 1)]
    ));
}

#[test]
fn placed_ticket_with_an_unbelievable_stamp_is_refused() {
    // `occurred_at` becomes the ticket's `received_at` verbatim, and
    // the board orders by that text (oldest first). A garbled stamp
    // ("zzzz..." sorts after every RFC-3339 year) buries the ticket
    // behind the whole queue, a pre-floor stamp jumps it to the
    // front, and a far-future stamp buries it just as surely while
    // also pinning it past every retention sweep. The announce gate
    // already judges the stamp parseable, but apply ran regardless,
    // so the ticket landed with the wedge in it. No producer mints
    // such a stamp; refuse whole, like the lease and claim doors.
    for stamp in [
        "not-a-timestamp",
        "zzzzzzzzzzzzzzzzzzzz",
        "1999-12-31T23:59:59Z",
        "9999-12-31T23:59:59Z",
        "",
        " 2026-12-28T10:00:00Z",
    ] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.occurred_at = stamp.into();
        assert!(
            order_from_placed(&event).is_none(),
            "stamp {stamp:?} must refuse the ticket whole"
        );
    }
    assert!(order_from_placed(&placed(vec![line("l-1", 1)])).is_some());
}

#[test]
fn placed_ticket_stamp_is_stored_in_the_canonical_spelling() {
    // Stamps are compared as text, so an offset spelling stored
    // verbatim misorders against the canonical UTC shape every
    // local row carries ("2026-12-28T17:00:00+07:00" is the same
    // instant as the fixture's 10:00Z but sorts seven hours later).
    // The received_at that lands must be the canonical rendering,
    // never the spelling the wire happened to use.
    let mut event = placed(vec![line("l-1", 1)]);
    event.occurred_at = "2026-12-28T17:00:00+07:00".into();
    let order = order_from_placed(&event).expect("a believable offset stamp builds");
    assert_eq!(order.received_at, "2026-12-28T10:00:00.000Z");
}

#[test]
fn discovered_ticket_with_unbelievable_header_stamps_is_refused() {
    // Discovery twin of the placed-event stamp gate: a snapshot
    // ticket reaches ingest whole, so its header stamps land
    // verbatim. `received_at` is the board's text ordering key --
    // garbled buries the ticket behind the queue, pre-floor jumps
    // it to the front, far-future buries it and pins it past
    // retention -- and a garbled progress stamp wedges the
    // merge/recall comparisons that read it as text. No producer
    // mints such stamps; refuse whole. A blank optional stamp is
    // the legacy spelling of absent and stays plausible.
    for stamp in [
        "not-a-timestamp",
        "zzzzzzzzzzzzzzzzzzzz",
        "1999-12-31T23:59:59Z",
        "9999-12-31T23:59:59Z",
        "",
        " 2026-12-28T10:00:00Z",
    ] {
        let mut order = discovered(1);
        order.received_at = stamp.into();
        assert!(
            !discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "received_at {stamp:?} must refuse the ticket whole"
        );
    }
    for stamp in ["not-a-timestamp", "9999-12-31T23:59:59Z"] {
        let mut started = discovered(1);
        started.started_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&started, &[line("l-1", 1)]));
        let mut ready = discovered(1);
        ready.ready_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&ready, &[line("l-1", 1)]));
        let mut served = discovered(1);
        served.served_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&served, &[line("l-1", 1)]));
    }
    let mut legacy = discovered(1);
    legacy.started_at = Some(String::default());
    assert!(discovered_ticket_plausible(&legacy, &[line("l-1", 1)]));
    assert!(discovered_ticket_plausible(
        &discovered(1),
        &[line("l-1", 1)]
    ));
}

#[test]
fn discovered_ticket_stamps_are_stored_in_the_canonical_spelling() {
    // Stamps are compared as text, so an offset spelling stored
    // verbatim misorders against the canonical UTC shape local
    // rows carry. The snapshot apply must land the canonical
    // rendering of every header stamp, never the wire spelling,
    // and a blank optional stamp lands as absent, not as text
    // that sorts before every real stamp.
    let db = kasirmu_core::migrations::fresh_db();
    let mut ticket = queue_ticket("kds-a", "sale-a", "1x Soup", 1, "line-a", 1, "grill");
    ticket.order.status = "preparing".into();
    ticket.order.received_at = "2026-12-28T17:00:00+07:00".into();
    ticket.order.started_at = Some("2026-12-28T17:05:00+07:00".into());
    ticket.order.ready_at = Some(String::default());
    ticket.line_items[0].item_status = "preparing".into();
    apply_discovered_queue(&db, &[ticket]);
    let stored = kasirmu_core::db::Store::new(&db)
        .get_kds_order("kds-a")
        .unwrap()
        .expect("a believable offset-stamped ticket ingests");
    assert_eq!(stored.received_at, "2026-12-28T10:00:00.000Z");
    assert_eq!(
        stored.started_at.as_deref(),
        Some("2026-12-28T10:05:00.000Z")
    );
    assert_eq!(stored.ready_at, None);
}

#[test]
fn placed_ticket_with_unbelievable_line_stamps_is_refused() {
    // Line-level twin of the header stamp gate: ingest stores line
    // stamps verbatim and the progress merge fills a NULL from the
    // other side but never replaces a stamped value, so a garbled,
    // pre-floor, or far-future line stamp wedges that line -- a
    // later legitimate stamp cannot displace it, and text
    // comparisons against it order by the garbage. No producer
    // mints such a stamp; refuse whole. A blank optional stamp is
    // the legacy spelling of absent; `created_at` is required, so
    // blank there is drift like a blank `received_at`.
    for stamp in [
        "not-a-timestamp",
        "zzzzzzzzzzzzzzzzzzzz",
        "1999-12-31T23:59:59Z",
        "9999-12-31T23:59:59Z",
        "",
        " 2026-12-28T10:00:00Z",
    ] {
        let mut item = line("l-1", 1);
        item.created_at = stamp.into();
        assert!(
            order_from_placed(&placed(vec![item])).is_none(),
            "line created_at {stamp:?} must refuse the ticket whole"
        );
    }
    for stamp in ["not-a-timestamp", "9999-12-31T23:59:59Z"] {
        let mut started = line("l-1", 1);
        started.started_at = Some(stamp.into());
        assert!(order_from_placed(&placed(vec![started])).is_none());
        let mut ready = line("l-1", 1);
        ready.ready_at = Some(stamp.into());
        assert!(order_from_placed(&placed(vec![ready])).is_none());
        let mut served = line("l-1", 1);
        served.served_at = Some(stamp.into());
        assert!(order_from_placed(&placed(vec![served])).is_none());
    }
    let mut legacy = line("l-1", 1);
    legacy.started_at = Some(String::default());
    assert!(order_from_placed(&placed(vec![legacy])).is_some());
}

#[test]
fn discovered_ticket_with_unbelievable_line_stamps_is_refused() {
    // Discovery twin of the placed line-stamp gate: a snapshot line
    // reaches ingest whole, so its stamps land verbatim and wedge
    // the line the same way.
    for stamp in [
        "not-a-timestamp",
        "1999-12-31T23:59:59Z",
        "9999-12-31T23:59:59Z",
        "",
    ] {
        let mut item = line("l-1", 1);
        item.created_at = stamp.into();
        assert!(
            !discovered_ticket_plausible(&discovered(1), &[item]),
            "line created_at {stamp:?} must refuse the ticket whole"
        );
    }
    for stamp in ["not-a-timestamp", "9999-12-31T23:59:59Z"] {
        let mut started = line("l-1", 1);
        started.started_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&discovered(1), &[started]));
        let mut ready = line("l-1", 1);
        ready.ready_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&discovered(1), &[ready]));
        let mut served = line("l-1", 1);
        served.served_at = Some(stamp.into());
        assert!(!discovered_ticket_plausible(&discovered(1), &[served]));
    }
    let mut legacy = line("l-1", 1);
    legacy.ready_at = Some(String::default());
    assert!(discovered_ticket_plausible(&discovered(1), &[legacy]));
}

#[test]
fn line_stamps_are_stored_in_the_canonical_spelling() {
    // Believable line stamps land in the canonical UTC rendering on
    // both doors, never the offset spelling the wire used, and a
    // blank optional stamp lands absent.
    let db = kasirmu_core::migrations::fresh_db();
    let mut item = line("l-1", 1);
    item.created_at = "2026-12-28T17:00:00+07:00".into();
    item.started_at = Some(String::default());
    apply_placed(&db, &placed(vec![item]));
    let stored = kasirmu_core::db::Store::new(&db)
        .get_kds_order_lines("kds-1")
        .unwrap();
    assert_eq!(stored.len(), 1, "a believable placed ticket ingests");
    assert_eq!(stored[0].created_at, "2026-12-28T10:00:00.000Z");
    assert_eq!(stored[0].started_at, None);

    let db = kasirmu_core::migrations::fresh_db();
    let mut ticket = queue_ticket("kds-a", "sale-a", "1x Soup", 1, "line-a", 1, "grill");
    ticket.line_items[0].item_status = "preparing".into();
    ticket.line_items[0].created_at = "2026-12-28T17:00:00+07:00".into();
    ticket.line_items[0].started_at = Some("2026-12-28T17:05:00+07:00".into());
    ticket.line_items[0].ready_at = Some(String::default());
    apply_discovered_queue(&db, &[ticket]);
    let stored = kasirmu_core::db::Store::new(&db)
        .get_kds_order_lines("kds-a")
        .unwrap();
    assert_eq!(stored.len(), 1, "a believable discovered ticket ingests");
    assert_eq!(stored[0].created_at, "2026-12-28T10:00:00.000Z");
    assert_eq!(
        stored[0].started_at.as_deref(),
        Some("2026-12-28T10:05:00.000Z")
    );
    assert_eq!(stored[0].ready_at, None);
}

#[test]
fn discovered_snapshot_of_only_a_residency_refused_carrier_lands_nothing() {
    // The announce mirror of the residency refusal: a snapshot whose
    // only ticket carries a line resident on another ticket is
    // plausible ticket-by-ticket (clean identities, believable
    // stamps), so the plausibility gate alone announced a board
    // change that never landed. The landed count is the verdict the
    // announcement now also requires: zero here.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-a", "line-a");
    let landed = apply_discovered_queue(
        &db,
        &[queue_ticket(
            "kds-b", "sale-b", "3x Steak", 3, "line-a", 3, "fryer",
        )],
    );
    assert_eq!(landed, 0, "the only ticket was residency-refused");
    let store = kasirmu_core::db::Store::new(&db);
    assert!(
        store.get_kds_order("kds-b").unwrap().is_none(),
        "the carrier of a board-resident line id is refused"
    );
}

#[test]
fn lines_without_a_believable_display_name_refuse_the_whole_ticket() {
    // The producer mints a line's display_name from the product row
    // (core complete_sale_to_kds_fanout: product_name_by_sku, falling
    // back to the sku), and every product write path stores the name
    // trimmed, non-empty, and at most 255 characters (sku at most
    // 50). A blank, padded, or longer name is a shape no producer
    // emits: ingested whole it put an unnamed dish on the board
    // (summary "2x "), and a re-place carrying one overwrote a real
    // ticket's stored line name and summary with the blank. Refuse
    // the ticket whole on both doors, like the other line gates.
    for name in ["", "   ", " Soup", "Soup ", &"x".repeat(256)] {
        let mut item = line("l-1", 1);
        item.display_name = name.into();
        assert!(
            order_from_placed(&placed(vec![item.clone()])).is_none(),
            "placed display_name {name:?} must refuse the ticket whole"
        );
        assert!(
            !discovered_ticket_plausible(&discovered(1), &[item]),
            "discovered display_name {name:?} must refuse the ticket whole"
        );
    }
    // The producer's own ceiling still applies: a 255-character
    // product name is a real dish and lands on both doors.
    let mut item = line("l-1", 1);
    item.display_name = "x".repeat(255);
    assert!(order_from_placed(&placed(vec![item.clone()])).is_some());
    assert!(discovered_ticket_plausible(&discovered(1), &[item]));
    // And a refused re-place leaves the resident ticket's name and
    // summary untouched.
    let db = kasirmu_core::migrations::fresh_db();
    assert!(apply_placed(&db, &placed(vec![line("l-1", 2)])));
    let mut blank = line("l-1", 2);
    blank.display_name = String::new();
    assert!(!apply_placed(&db, &placed(vec![blank])));
    let store = kasirmu_core::db::Store::new(&db);
    let stored = store.get_kds_order_lines("kds-1").unwrap();
    assert_eq!(stored[0].display_name, "Soup");
    assert_eq!(
        store.get_kds_order("kds-1").unwrap().unwrap().items_summary,
        "2x Soup"
    );
}

#[test]
fn lines_without_a_believable_course_refuse_the_whole_ticket() {
    // The producer normalizes a line's course at assignment
    // (foundation normalize_course, via CartLine::set_course on every
    // cart/checkout door): surrounding whitespace is trimmed, a blank
    // course clears to None, and the legacy "drinks" spelling is
    // rewritten to "beverage". A blank, padded, or "drinks" course is
    // therefore a shape no producer emits: ingested verbatim it sorts
    // into the board's ELSE bucket (after beverage) instead of its
    // course slot, and a re-place carrying one overwrote a resident
    // line's stored course, demoting an appetizer behind the whole
    // ticket. Refuse the ticket whole on both doors.
    for course in ["", "   ", " appetizer", "appetizer ", "drinks"] {
        let mut item = line("l-1", 1);
        item.course = Some(course.into());
        assert!(
            order_from_placed(&placed(vec![item.clone()])).is_none(),
            "placed course {course:?} must refuse the ticket whole"
        );
        assert!(
            !discovered_ticket_plausible(&discovered(1), &[item]),
            "discovered course {course:?} must refuse the ticket whole"
        );
    }
    // The vocabulary itself is not judged: normalization bounds the
    // shape, not the words, so a trimmed custom course a producer
    // assigned still lands, as does no course at all.
    for course in [
        None,
        Some("appetizer"),
        Some("beverage"),
        Some("chef-special"),
    ] {
        let mut item = line("l-1", 1);
        item.course = course.map(str::to_owned);
        assert!(
            order_from_placed(&placed(vec![item.clone()])).is_some(),
            "placed course {course:?} is producer-mintable and lands"
        );
        assert!(
            discovered_ticket_plausible(&discovered(1), &[item]),
            "discovered course {course:?} is producer-mintable and lands"
        );
    }
    // And a refused re-place leaves the resident line's course
    // untouched.
    let db = kasirmu_core::migrations::fresh_db();
    let mut resident = line("l-1", 2);
    resident.course = Some("appetizer".into());
    assert!(apply_placed(&db, &placed(vec![resident])));
    let mut padded = line("l-1", 2);
    padded.course = Some(" appetizer".into());
    assert!(!apply_placed(&db, &placed(vec![padded])));
    let store = kasirmu_core::db::Store::new(&db);
    let stored = store.get_kds_order_lines("kds-1").unwrap();
    assert_eq!(stored[0].course.as_deref(), Some("appetizer"));
}

#[test]
fn tickets_without_a_believable_ticket_prefix_refuse_the_whole_ticket() {
    // The producer stamps a ticket's prefix from the location config
    // through core `normalize_ticket_prefix` (reader and writer share
    // it): surrounding whitespace is trimmed, the value is
    // ASCII-uppercased, and a blank config stamps the empty
    // no-prefix sentinel. A whitespace-only, padded, or
    // ASCII-lowercase prefix is therefore a shape no producer
    // emits: ingest upserts it verbatim, so a re-place carrying one
    // relabelled a resident ticket (a blank spelling blanking its
    // branch identity, a padded/lowercase spelling forking the
    // canonical label the chit prints). Refuse the ticket whole on
    // both doors, like the other header gates.
    for prefix in ["   ", " KDS-A", "KDS-A ", "kds-a", "Kds-A"] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.ticket_prefix = prefix.into();
        assert!(
            order_from_placed(&event).is_none(),
            "placed ticket_prefix {prefix:?} must refuse the ticket whole"
        );
        let mut order = discovered(1);
        order.ticket_prefix = prefix.into();
        assert!(
            !discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "discovered ticket_prefix {prefix:?} must refuse the ticket whole"
        );
    }
    // The vocabulary, length, and non-ASCII case are not judged:
    // normalization bounds only trim and ASCII case, so the empty
    // sentinel, a canonical prefix, an internal-space prefix, and
    // a non-ASCII lowercase letter (ASCII-uppercasing leaves it)
    // are all producer-mintable and still land.
    for prefix in ["", "KDS-A", "KDS A", "KDS-\u{e9}"] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.ticket_prefix = prefix.into();
        assert!(
            order_from_placed(&event).is_some(),
            "placed ticket_prefix {prefix:?} is producer-mintable and lands"
        );
        let mut order = discovered(1);
        order.ticket_prefix = prefix.into();
        assert!(
            discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "discovered ticket_prefix {prefix:?} is producer-mintable and lands"
        );
    }
    // And a refused re-place leaves the resident ticket's prefix
    // untouched.
    let db = kasirmu_core::migrations::fresh_db();
    let mut resident = placed(vec![line("l-1", 2)]);
    resident.ticket_prefix = "KDS-A".into();
    assert!(apply_placed(&db, &resident));
    let mut blanked = placed(vec![line("l-1", 2)]);
    blanked.ticket_prefix = "   ".into();
    assert!(!apply_placed(&db, &blanked));
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store.get_kds_order("kds-1").unwrap().unwrap().ticket_prefix,
        "KDS-A"
    );
}

#[test]
fn tickets_without_a_believable_table_number_refuse_the_whole_ticket() {
    // The producer copies `table_number` from the `tables` row bound
    // to the sale (core complete_sale_to_kds_fanout), or `None` when
    // no table is bound (takeaway). Every table write door refuses a
    // blank name (create_table, update_table, and the snapshot
    // upsert all reject trim-empty), so `Some("")` / `Some("   ")`
    // is a shape no producer emits: ingest upserts it verbatim, so a
    // re-place carrying one blanked a resident ticket's table and
    // the kitchen lost where the dish goes. Refuse the ticket whole
    // on both doors, like the other header gates.
    for table in ["", "   "] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.table_number = Some(table.into());
        assert!(
            order_from_placed(&event).is_none(),
            "placed table_number {table:?} must refuse the ticket whole"
        );
        let mut order = discovered(1);
        order.table_number = Some(table.into());
        assert!(
            !discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "discovered table_number {table:?} must refuse the ticket whole"
        );
    }
    // Padding and length are not judged: the table doors refuse
    // blank names but store the name untrimmed and unbounded, so a
    // padded or long table name is producer-mintable and still
    // lands, as does takeaway `None`.
    for table in [None, Some("T5"), Some(" T5 "), Some("Meja Panjang Sekali")] {
        let mut event = placed(vec![line("l-1", 1)]);
        event.table_number = table.map(str::to_owned);
        assert!(
            order_from_placed(&event).is_some(),
            "placed table_number {table:?} is producer-mintable and lands"
        );
        let mut order = discovered(1);
        order.table_number = table.map(str::to_owned);
        assert!(
            discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "discovered table_number {table:?} is producer-mintable and lands"
        );
    }
    // And a refused re-place leaves the resident ticket's table
    // untouched.
    let db = kasirmu_core::migrations::fresh_db();
    assert!(apply_placed(&db, &placed(vec![line("l-1", 2)])));
    let mut blanked = placed(vec![line("l-1", 2)]);
    blanked.table_number = Some("   ".into());
    assert!(!apply_placed(&db, &blanked));
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store
            .get_kds_order("kds-1")
            .unwrap()
            .unwrap()
            .table_number
            .as_deref(),
        Some("T5")
    );
}

#[test]
fn discovered_ticket_with_a_blank_items_summary_is_refused() {
    // Both core doors that mint a header summary refuse a blank one:
    // ticket creation and the summary-only item update each reject a
    // trim-empty `items_summary`, and the fanout derives it from the
    // lines. A blank summary is therefore a shape no producer emits:
    // ingest upserts it verbatim, so a snapshot carrying one put a
    // counted ticket with no dishes named on the board, and a
    // refresh carrying one blanked a resident ticket's stored
    // summary. Refuse the ticket whole, like the other header gates.
    for summary in ["", "   "] {
        let mut order = discovered(1);
        order.items_summary = summary.into();
        assert!(
            !discovered_ticket_plausible(&order, &[line("l-1", 1)]),
            "discovered items_summary {summary:?} must refuse the ticket whole"
        );
    }
    // Padding is not judged: the core doors refuse only a trim-empty
    // summary and store a padded one verbatim, so it is
    // producer-mintable and still lands.
    let mut order = discovered(1);
    order.items_summary = " Soup ".into();
    assert!(discovered_ticket_plausible(&order, &[line("l-1", 1)]));
    // And a refused refresh leaves the resident ticket's summary
    // untouched, landing nothing to announce.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_ticket(&db, "kds-1", "l-1");
    let landed = apply_discovered_queue(
        &db,
        &[queue_ticket(
            "kds-1",
            "sale-1",
            "   ",
            1,
            "l-1",
            1,
            "kitchen-1",
        )],
    );
    assert_eq!(landed, 0, "the blank-summary refresh landed nothing");
    let store = kasirmu_core::db::Store::new(&db);
    assert_eq!(
        store.get_kds_order("kds-1").unwrap().unwrap().items_summary,
        "Soup"
    );
}

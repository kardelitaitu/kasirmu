//! Tests for discovery-snapshot announcement decisions (`lan_discovery.rs`).
//!
//! The decision these pin: the tablet announces a discovery snapshot only
//! when it applied (tables) or at least attempted to ingest (KDS queue) a
//! non-empty snapshot. A missing `AppState`, a failed apply, a snapshot
//! that changed zero rows, and an empty queue must announce nothing,
//! exactly as a refused table lease or a foreign CRDT batch does.

use super::*;

/// A non-empty queue snapshot handed to ingest is announced, so the
/// kitchen board refetches the tickets that just landed.
#[test]
fn attempted_queue_ingest_is_announced() {
    let mut second = snapshot_ticket();
    second.order.id = "kds-2".into();
    second.order.sale_id = "sale-2".into();
    second.line_items[0].id = "line-2".into();
    second.line_items[0].kds_order_id = "kds-2".into();
    let mut third = snapshot_ticket();
    third.order.id = "kds-3".into();
    third.order.sale_id = "sale-3".into();
    third.line_items[0].id = "line-3".into();
    third.line_items[0].kds_order_id = "kds-3".into();
    let outcome =
        DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket(), second, third]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "an attempted queue ingest must be announced to the UI"
    );
}

/// An empty queue snapshot ingests nothing and never clears the local
/// board, so it must not announce a board change.
#[test]
fn empty_queue_snapshot_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::EmptySnapshot));
    assert!(
        !outcome.should_announce(),
        "an empty queue snapshot changed nothing, so nothing may be announced"
    );
}

/// With no `AppState` a queue snapshot cannot be ingested at all, however
/// many tickets it carries, so nothing may be announced.
#[test]
fn queue_without_app_state_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(false, &[snapshot_ticket()]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::NoAppState));
    assert!(
        !outcome.should_announce(),
        "with no AppState nothing was ingested, so nothing may be announced"
    );
}

/// Missing `AppState` outranks emptiness: the verdict names why nothing
/// could land, and either way nothing is announced.
#[test]
fn empty_queue_without_app_state_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(false, &[]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::NoAppState));
    assert!(
        !outcome.should_announce(),
        "with no AppState and no tickets, nothing may be announced"
    );
}

/// A table snapshot that created or updated rows is announced.
#[test]
fn applied_table_snapshot_is_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(3));
    assert!(matches!(outcome, DiscoveredTablesOutcome::Applied));
    assert!(
        outcome.should_announce(),
        "a table snapshot that changed rows must be announced to the UI"
    );
}

/// A table snapshot that applied zero rows (empty, or every row stale or
/// unstamped) changed nothing, so it must not be announced: the old code
/// emitted a null payload the floor-plan listener ignores.
#[test]
fn zero_row_table_snapshot_is_not_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(0));
    assert!(matches!(outcome, DiscoveredTablesOutcome::NothingApplied));
    assert!(
        !outcome.should_announce(),
        "a table snapshot that changed no rows must not be announced"
    );
}

/// A failed table apply stored nothing (the batch is rejected whole), so
/// it must not be announced; the error is preserved for logging.
#[test]
fn failed_table_snapshot_is_not_announced_and_preserves_error() {
    let outcome =
        DiscoveredTablesOutcome::<String>::from_apply_result(Err("disk full".to_string()));
    match &outcome {
        DiscoveredTablesOutcome::ApplyFailed(e) => assert_eq!(e, "disk full"),
        _ => panic!("expected ApplyFailed"),
    }
    assert!(
        !outcome.should_announce(),
        "a table snapshot that failed to apply must not be announced"
    );
}

/// Boundary: a single-ticket queue is the smallest non-empty snapshot.
/// A threshold drift to "more than one" would leave a one-ticket kitchen
/// board permanently stale, so exactly one must still announce.
#[test]
fn single_ticket_queue_snapshot_is_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket()]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "a one-ticket queue snapshot was ingested, so it must be announced"
    );
}

/// Boundary: a table snapshot that changed exactly one row is applied,
/// not "nothing applied" — one changed table must refresh the floor plan.
#[test]
fn single_row_table_snapshot_is_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(1));
    assert!(matches!(outcome, DiscoveredTablesOutcome::Applied));
    assert!(
        outcome.should_announce(),
        "a table snapshot that changed one row must be announced to the UI"
    );
}

fn snapshot_order() -> kasirmu_core::KdsOrder {
    kasirmu_core::KdsOrder {
        id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: None,
        target_instance_id: None,
        status: "pending".into(),
        items_summary: "Soup".into(),
        item_count: 1,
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

fn snapshot_line() -> kasirmu_core::KdsLineItem {
    kasirmu_core::KdsLineItem {
        id: "line-1".into(),
        kds_order_id: "kds-1".into(),
        sku: "SOUP".into(),
        display_name: "Soup".into(),
        qty: 1,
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

fn snapshot_ticket() -> kasirmu_lan::KdsQueueTicket {
    kasirmu_lan::KdsQueueTicket {
        order: snapshot_order(),
        line_items: vec![snapshot_line()],
        stations: vec!["kitchen-1".into()],
    }
}

/// A clean snapshot ticket is announced.
#[test]
fn clean_snapshot_ticket_is_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket()]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "a clean snapshot ticket was ingested, so it must be announced"
    );
}

/// A header-only legacy ticket (no lines, positive header count) is
/// legitimate ingest, so the plausibility gate must not refuse it.
#[test]
fn header_only_snapshot_ticket_is_announced() {
    let mut ticket = snapshot_ticket();
    ticket.line_items.clear();
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[ticket]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "a header-only legacy ticket lands, so it must be announced"
    );
}

/// Ingest refuses a ticket whole when any identity it exact-matches is
/// blank, padded, or control-bearing. A snapshot whose only ticket is
/// refused that way changed nothing, so announcing it announced a
/// phantom board change — the snapshot twin of the placed-event arm.
#[test]
fn snapshot_of_only_garbled_identity_tickets_is_not_announced() {
    type Poison = Box<dyn Fn(&mut kasirmu_lan::KdsQueueTicket)>;
    let poisons: Vec<(&str, Poison)> = vec![
        (
            "padded order id",
            Box::new(|t| t.order.id = " kds-1".into()),
        ),
        ("blank sale id", Box::new(|t| t.order.sale_id = "  ".into())),
        (
            "control store id",
            Box::new(|t| t.order.store_id = Some("store\u{7f}main".into())),
        ),
        (
            "padded target instance",
            Box::new(|t| t.order.target_instance_id = Some(" kitchen-1".into())),
        ),
        (
            "padded station",
            Box::new(|t| t.stations = vec!["kitchen-1 ".into()]),
        ),
        (
            "blank line id",
            Box::new(|t| t.line_items[0].id = String::default()),
        ),
        (
            "padded line sku",
            Box::new(|t| t.line_items[0].sku = " SOUP ".into()),
        ),
        (
            "line naming another ticket",
            Box::new(|t| t.line_items[0].kds_order_id = "kds-2".into()),
        ),
    ];
    for (label, poison) in poisons {
        let mut ticket = snapshot_ticket();
        poison(&mut ticket);
        let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[ticket]);
        assert!(
            matches!(outcome, DiscoveredQueueOutcome::AllRefused),
            "{label}: ingest refuses the only ticket, so the snapshot is all-refused"
        );
        assert!(
            !outcome.should_announce(),
            "{label}: nothing landed, so nothing may be announced"
        );
    }
}

/// A ticket id appearing twice in one snapshot refuses both copies in
/// `apply_discovered_queue`, so a snapshot of only the duplicated pair
/// landed nothing and must announce nothing.
#[test]
fn duplicated_snapshot_ticket_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(
        true,
        &[snapshot_ticket(), snapshot_ticket()],
    );
    assert!(matches!(outcome, DiscoveredQueueOutcome::AllRefused));
    assert!(
        !outcome.should_announce(),
        "both copies of a duplicated ticket are refused, so nothing may be announced"
    );
}

/// One line id carried by two different tickets refuses both carriers,
/// so that snapshot landed nothing either.
#[test]
fn snapshot_sharing_one_line_id_across_tickets_is_not_announced() {
    let mut other = snapshot_ticket();
    other.order.id = "kds-2".into();
    other.order.sale_id = "sale-2".into();
    other.line_items[0].kds_order_id = "kds-2".into();
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket(), other]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::AllRefused));
    assert!(
        !outcome.should_announce(),
        "both carriers of a shared line id are refused, so nothing may be announced"
    );
}

/// An impossible-quantity ticket is refused by the snapshot
/// plausibility gate before ingest; alone in a snapshot it announces
/// nothing.
#[test]
fn implausible_snapshot_ticket_is_not_announced() {
    let mut ticket = snapshot_ticket();
    ticket.line_items[0].qty = 0;
    let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[ticket]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::AllRefused));
    assert!(
        !outcome.should_announce(),
        "an implausible ticket was refused, so nothing may be announced"
    );
}

/// One clean ticket beside a refused one still lands, so the snapshot
/// announces: the gate judges the snapshot, not each ticket's fate.
#[test]
fn mixed_snapshot_with_one_clean_ticket_is_announced() {
    let mut garbled = snapshot_ticket();
    garbled.order.id = " kds-2".into();
    garbled.line_items[0].id = "line-2".into();
    garbled.line_items[0].kds_order_id = " kds-2".into();
    let outcome =
        DiscoveredQueueOutcome::from_snapshot_tickets(true, &[garbled, snapshot_ticket()]);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "the clean ticket landed, so the snapshot must be announced"
    );
}

/// Empty stays empty, and missing `AppState` outranks ticket content.
#[test]
fn ticket_aware_decision_keeps_empty_and_no_app_state_arms() {
    let empty = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[]);
    assert!(matches!(empty, DiscoveredQueueOutcome::EmptySnapshot));
    assert!(!empty.should_announce());
    let no_state = DiscoveredQueueOutcome::from_snapshot_tickets(false, &[snapshot_ticket()]);
    assert!(matches!(no_state, DiscoveredQueueOutcome::NoAppState));
    assert!(!no_state.should_announce());
}

/// Duplicate verdicts refuse only their carriers, never the whole
/// snapshot: a clean ticket beside a duplicated pair (or beside two
/// tickets sharing one line id) still lands, so the snapshot must
/// announce. A snapshot-wide refusal would leave the kitchen board
/// stale despite the clean ticket ingesting.
#[test]
fn clean_ticket_beside_duplicate_verdicts_is_announced() {
    let mut clean = snapshot_ticket();
    clean.order.id = "kds-9".into();
    clean.order.sale_id = "sale-9".into();
    clean.line_items[0].id = "line-9".into();
    clean.line_items[0].kds_order_id = "kds-9".into();

    let duplicated_pair = DiscoveredQueueOutcome::from_snapshot_tickets(
        true,
        &[snapshot_ticket(), snapshot_ticket(), clean.clone()],
    );
    assert!(
        matches!(duplicated_pair, DiscoveredQueueOutcome::Attempted),
        "the clean ticket beside a duplicated pair landed, so the snapshot must announce"
    );
    assert!(duplicated_pair.should_announce());

    let mut sharer = snapshot_ticket();
    sharer.order.id = "kds-2".into();
    sharer.order.sale_id = "sale-2".into();
    sharer.line_items[0].kds_order_id = "kds-2".into();
    let shared_line =
        DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket(), sharer, clean]);
    assert!(
        matches!(shared_line, DiscoveredQueueOutcome::Attempted),
        "the clean ticket beside shared-line carriers landed, so the snapshot must announce"
    );
    assert!(shared_line.should_announce());
}

/// Ingest refuses blank, padded, or control-bearing identities, but
/// interior whitespace is part of the spelling it stores and
/// exact-matches (the same rule the store, target, station, line,
/// and sku checks here already mirror). A snapshot ticket whose
/// order or sale id carries interior whitespace therefore lands, so
/// the announcement gate must not judge it all-refused: that left a
/// landed ticket off the kitchen board until some later event
/// happened to trigger a refetch.
#[test]
fn snapshot_ticket_with_interior_whitespace_ids_is_announced() {
    let mut spaced_order = snapshot_ticket();
    spaced_order.order.id = "kds 1".into();
    spaced_order.line_items[0].kds_order_id = "kds 1".into();
    let mut spaced_sale = snapshot_ticket();
    spaced_sale.order.sale_id = "sale 1".into();
    for (label, ticket) in [
        ("interior-whitespace order id", spaced_order),
        ("interior-whitespace sale id", spaced_sale),
    ] {
        let outcome = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[ticket]);
        assert!(
            matches!(outcome, DiscoveredQueueOutcome::Attempted),
            "{label}: ingest lands the ticket, so the snapshot is attempted"
        );
        assert!(
            outcome.should_announce(),
            "{label}: a landed ticket must be announced to the UI"
        );
    }
}

/// A snapshot judged attempted ticket-by-ticket whose every ticket
/// the board refused anyway -- a line resident on another ticket,
/// or a store failure at ingest -- landed nothing, so plausibility
/// alone must not announce it. One landed ticket announces, as
/// before.
#[test]
fn attempted_snapshot_that_landed_nothing_is_not_announced() {
    let refused = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket()])
        .with_landed_count(0);
    assert!(matches!(refused, DiscoveredQueueOutcome::AllRefused));
    assert!(
        !refused.should_announce(),
        "a snapshot that landed nothing changed nothing and must not be announced"
    );
    let landed = DiscoveredQueueOutcome::from_snapshot_tickets(true, &[snapshot_ticket()])
        .with_landed_count(1);
    assert!(
        landed.should_announce(),
        "a snapshot with a landed ticket must be announced to the UI"
    );
}

fn snapshot_table() -> kasirmu_core::Table {
    kasirmu_core::Table {
        id: "table-1".into(),
        name: "Table 1".into(),
        capacity: 4,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "rectangle".into(),
        width: 10.0,
        height: 10.0,
        status: "occupied".into(),
        active_sale_id: Some("sale-1".into()),
        section: "Indoor".into(),
        active: true,
        sort_order: 1,
        created_at: "2027-01-01T00:00:00.000Z".into(),
        updated_at: "2027-01-01T00:00:00.000Z".into(),
    }
}

/// The discovery snapshot is the twin of the live table-status arm:
/// core stores a snapshot row's `active_sale_id` verbatim and mints
/// a fresh UUID for a blank `id`, so a garbled row wedged the floor
/// plan to a sale no terminal holds -- occupied, yet unopenable --
/// and a blank-id row created a new phantom table on every
/// reconnect snapshot. Such rows must be refused before the store,
/// per row, so the clean rows beside them still land; a free table
/// (absent sale link) stays legitimate.
#[test]
fn garbled_snapshot_table_rows_are_refused_per_row() {
    type TablePoison = Box<dyn Fn(&mut kasirmu_core::Table)>;
    let poisons: Vec<(&str, TablePoison)> = vec![
        ("blank table id", Box::new(|t| t.id = String::new())),
        ("whitespace table id", Box::new(|t| t.id = "   ".into())),
        ("padded table id", Box::new(|t| t.id = " table-1".into())),
        (
            "control table id",
            Box::new(|t| t.id = "table\u{7}1".into()),
        ),
        (
            "blank sale link",
            Box::new(|t| t.active_sale_id = Some(String::new())),
        ),
        (
            "padded sale link",
            Box::new(|t| t.active_sale_id = Some("sale-1 ".into())),
        ),
        (
            "control sale link",
            Box::new(|t| t.active_sale_id = Some("sale\u{7}1".into())),
        ),
    ];
    for (label, poison) in &poisons {
        let mut garbled = snapshot_table();
        poison(&mut garbled);
        assert!(
            !discovered_table_may_apply(&garbled),
            "{label} must be refused before the store"
        );
        let mut clean = snapshot_table();
        clean.id = "table-2".into();
        let landed = applyable_discovered_tables(&[garbled, clean]);
        assert_eq!(
            landed.len(),
            1,
            "{label}: the clean row beside it must still land"
        );
        assert_eq!(landed[0].id, "table-2");
    }
    assert!(discovered_table_may_apply(&snapshot_table()));
    let mut free = snapshot_table();
    free.status = "available".into();
    free.active_sale_id = None;
    assert!(
        discovered_table_may_apply(&free),
        "a free table carries no sale link and stays legitimate"
    );
}

/// Core's snapshot apply stores a present `updated_at` verbatim and
/// judges freshness by it, falling back to text order when it does
/// not parse: a garbled stamp that sorts after every RFC-3339 year
/// ("zzzz...") or a far-future one applied, parked the row's
/// freshness beyond every legitimate later edit and status
/// transition, and froze the tablet floor plan on the garbled
/// frame's status and sale link. The desktop producer already
/// withholds such rows from discovery; the receiver is the same
/// wire from any peer, so it refuses them per row here, clean rows
/// beside them still landing. A blank stamp stays the legacy
/// spelling of absent, which core treats as create-only.
#[test]
fn snapshot_table_rows_with_unbelievable_stamps_are_refused_per_row() {
    type TablePoison = Box<dyn Fn(&mut kasirmu_core::Table)>;
    let poisons: Vec<(&str, TablePoison)> = vec![
        (
            "garbled updated_at",
            Box::new(|t| t.updated_at = "zzzzzzzz".into()),
        ),
        (
            "padded updated_at",
            Box::new(|t| t.updated_at = " 2027-01-01T00:00:00.000Z".into()),
        ),
        (
            "naive updated_at",
            Box::new(|t| t.updated_at = "2027-01-01T00:00:00".into()),
        ),
        (
            "far-future updated_at",
            Box::new(|t| t.updated_at = "9999-01-01T00:00:00.000Z".into()),
        ),
        (
            "pre-floor updated_at",
            Box::new(|t| {
                t.created_at = "1999-01-01T00:00:00.000Z".into();
                t.updated_at = "1999-06-01T00:00:00.000Z".into();
            }),
        ),
        (
            "garbled created_at",
            Box::new(|t| t.created_at = "zzzzzzzz".into()),
        ),
        (
            "created after updated",
            Box::new(|t| t.created_at = "2027-06-01T00:00:00.000Z".into()),
        ),
    ];
    for (label, poison) in &poisons {
        let mut garbled = snapshot_table();
        poison(&mut garbled);
        assert!(
            !discovered_table_may_apply(&garbled),
            "{label} must be refused before the store"
        );
        let mut clean = snapshot_table();
        clean.id = "table-2".into();
        let landed = applyable_discovered_tables(&[garbled, clean]);
        assert_eq!(
            landed.len(),
            1,
            "{label}: the clean row beside it must still land"
        );
        assert_eq!(landed[0].id, "table-2");
    }
    for blank in ["", "   "] {
        let mut unstamped = snapshot_table();
        unstamped.updated_at = blank.into();
        assert!(
            discovered_table_may_apply(&unstamped),
            "a blank updated_at is the legacy absent spelling and stays create-only in core"
        );
    }
}

/// Core's snapshot apply validates name, capacity, geometry, and
/// status for the WHOLE batch before any write, so one row failing
/// those checks rejects every clean row beside it -- and the same
/// poisoned row rides every reconnect snapshot, so the tablet
/// floor plan never lands at all. The per-row filter here must
/// judge those fields too, refusing only the bad row. Boundary
/// values core accepts (capacity 0, geometry at 0/100, minimum
/// 2% size) stay legitimate.
#[test]
fn core_invalid_snapshot_table_rows_are_refused_per_row() {
    type TablePoison = Box<dyn Fn(&mut kasirmu_core::Table)>;
    let poisons: Vec<(&str, TablePoison)> = vec![
        ("blank name", Box::new(|t| t.name = "   ".into())),
        ("negative capacity", Box::new(|t| t.capacity = -1)),
        ("garbled status", Box::new(|t| t.status = "Occupied".into())),
        ("blank status", Box::new(|t| t.status = String::new())),
        ("pos_x below floor", Box::new(|t| t.pos_x = -0.5)),
        ("pos_y above ceiling", Box::new(|t| t.pos_y = 100.5)),
        ("width below minimum", Box::new(|t| t.width = 1.5)),
        ("height below minimum", Box::new(|t| t.height = 0.0)),
        ("width above ceiling", Box::new(|t| t.width = 101.0)),
        ("non-finite pos_x", Box::new(|t| t.pos_x = f64::NAN)),
        ("infinite height", Box::new(|t| t.height = f64::INFINITY)),
    ];
    for (label, poison) in &poisons {
        let mut garbled = snapshot_table();
        poison(&mut garbled);
        assert!(
            !discovered_table_may_apply(&garbled),
            "{label} must be refused before the store, not poison the batch"
        );
        let mut clean = snapshot_table();
        clean.id = "table-2".into();
        let landed = applyable_discovered_tables(&[garbled, clean]);
        assert_eq!(
            landed.len(),
            1,
            "{label}: the clean row beside it must still land"
        );
        assert_eq!(landed[0].id, "table-2");
    }
    let mut boundary = snapshot_table();
    boundary.capacity = 0;
    boundary.pos_x = 0.0;
    boundary.pos_y = 100.0;
    boundary.width = 2.0;
    boundary.height = 100.0;
    assert!(
        discovered_table_may_apply(&boundary),
        "core-accepted boundary geometry and capacity stay legitimate"
    );
}

/// Core applies snapshot rows sequentially against the evolving
/// local row, so a table id carried twice in one snapshot has no
/// sound winner: equal-stamp copies are first-wins (occupied with
/// a sale link vs free is decided by wire order alone), and an
/// unstamped first copy creates the row stamped "now", after
/// which its stamped twin loses the freshness comparison. The
/// snapshot is one capture of a primary-keyed table, so a repeat
/// is wire drift or a forged batch -- the same verdict the KDS
/// queue snapshot reaches: refuse every copy of a duplicated id,
/// keep whatever the floor plan already holds, and let the
/// unambiguous rows beside them land. A copy already refused
/// per row does not incriminate its clean twin: that twin is
/// the only applyable row for the id and lands.
#[test]
fn duplicated_snapshot_table_ids_are_refused_per_id() {
    let occupied = snapshot_table();
    let mut free = snapshot_table();
    free.status = "available".into();
    free.active_sale_id = None;
    let mut clean = snapshot_table();
    clean.id = "table-2".into();
    for batch in [
        vec![occupied.clone(), free.clone(), clean.clone()],
        vec![free.clone(), occupied.clone(), clean.clone()],
        // Even byte-identical copies: one capture cannot carry a
        // primary key twice, so neither copy is trustworthy.
        vec![occupied.clone(), occupied.clone(), clean.clone()],
        vec![
            occupied.clone(),
            free.clone(),
            occupied.clone(),
            clean.clone(),
        ],
    ] {
        let landed = applyable_discovered_tables(&batch);
        assert_eq!(
            landed.len(),
            1,
            "every copy of a duplicated id must be refused, clean rows land"
        );
        assert_eq!(landed[0].id, "table-2");
    }
    let mut garbled = snapshot_table();
    garbled.name = "   ".into();
    let landed = applyable_discovered_tables(&[garbled, occupied]);
    assert_eq!(
        landed.len(),
        1,
        "a per-row-refused copy must not incriminate its clean twin"
    );
    assert_eq!(landed[0].id, "table-1");
    assert_eq!(landed[0].status, "occupied");
}

/// The (status, sale link) pair is the state core's snapshot apply
/// stores verbatim: it judges the status vocabulary but not the
/// pair, so a snapshot row occupied with no sale wedged this
/// tablet occupied-yet-unopenable and a free status carrying a
/// link wedged it free-yet-owned, on every reconnect snapshot.
/// The live table-status arm already refuses that pair whole
/// (`table_status_may_apply`, same rule), the mobile uplink
/// producer refuses to publish it, and core's doors never mint it
/// (occupied is reached only through assign, which links the
/// sale), so no legitimate snapshot carries one. Refuse per row,
/// clean rows beside it still landing; the consistent pairs --
/// occupied with its sale, each free status without one -- still
/// apply.
#[test]
fn inconsistent_snapshot_table_pairs_are_refused_per_row() {
    for (status, sale) in [
        ("occupied", None),
        ("available", Some("sale-1")),
        ("reserved", Some("sale-1")),
        ("cleaning", Some("sale-1")),
    ] {
        let mut garbled = snapshot_table();
        garbled.status = status.into();
        garbled.active_sale_id = sale.map(str::to_string);
        assert!(
            !discovered_table_may_apply(&garbled),
            "status {status:?} with sale link {sale:?} must be refused before the store"
        );
        let mut clean = snapshot_table();
        clean.id = "table-2".into();
        let landed = applyable_discovered_tables(&[garbled, clean]);
        assert_eq!(
            landed.len(),
            1,
            "status {status:?}: the clean row beside it must still land"
        );
        assert_eq!(landed[0].id, "table-2");
    }
    assert!(discovered_table_may_apply(&snapshot_table()));
    for status in ["available", "reserved", "cleaning"] {
        let mut free = snapshot_table();
        free.status = status.into();
        free.active_sale_id = None;
        assert!(
            discovered_table_may_apply(&free),
            "free status {status:?} without a sale link still applies"
        );
    }
}

/// Judging a stamp believable is not enough: the receiver lands the
/// row in the spelling it arrived in, and core stores a present
/// `updated_at` verbatim as the row freshness. An offset spelling
/// (07:00+07:00 is midnight UTC, yet sorts after 06:00Z as text) or
/// a whole-second one (`...:00Z` sorts above `...:00.500Z`) then
/// sits on the wrong side of the canonical UTC-millisecond shape
/// every text-order freshness door compares, so a later legitimate
/// edit or status transition can lose to this older row and the
/// tablet floor plan freezes on it. The desktop producer already
/// canonicalises before publishing for exactly this reason; the
/// receiver is the same wire from any peer (an older producer, a
/// forged batch), so believable stamps land canonical here too.
/// Blank stays blank, the legacy spelling of absent that core
/// treats as create-only, and an already-canonical row is untouched.
#[test]
fn believable_snapshot_table_stamps_land_canonical() {
    let mut offset = snapshot_table();
    offset.created_at = "2027-01-01T07:00:00+07:00".into();
    offset.updated_at = "2027-01-01T07:00:00.500+07:00".into();
    let mut whole_second = snapshot_table();
    whole_second.id = "table-2".into();
    whole_second.created_at = "2027-01-01T00:00:00Z".into();
    whole_second.updated_at = "2027-01-01T00:00:00Z".into();
    let mut blank = snapshot_table();
    blank.id = "table-3".into();
    blank.created_at = String::new();
    blank.updated_at = String::new();
    let landed = applyable_discovered_tables(&[offset, whole_second, blank, {
        let mut clean = snapshot_table();
        clean.id = "table-4".into();
        clean
    }]);
    assert_eq!(landed.len(), 4, "every believable row still lands");
    assert_eq!(landed[0].created_at, "2027-01-01T00:00:00.000Z");
    assert_eq!(landed[0].updated_at, "2027-01-01T00:00:00.500Z");
    assert_eq!(landed[1].created_at, "2027-01-01T00:00:00.000Z");
    assert_eq!(landed[1].updated_at, "2027-01-01T00:00:00.000Z");
    assert_eq!(landed[2].created_at, "");
    assert_eq!(landed[2].updated_at, "");
    assert_eq!(landed[3].created_at, "2027-01-01T00:00:00.000Z");
    assert_eq!(landed[3].updated_at, "2027-01-01T00:00:00.000Z");
}

/// The desktop producer publishes only active tables (`list_tables`
/// filters `active = 1`), and the snapshot apply is monotonic: it
/// creates unknown rows and updates known ones when newer, never
/// deletes. An `active = false` row therefore has no legitimate
/// producer, yet core stores the flag verbatim -- so a forged or
/// garbled inactive row with a newer stamp soft-deleted a live
/// (even occupied) table off the tablet floor plan, an unknown
/// inactive row squatted its id against a later unstamped create,
/// and an inactive twin incriminated its clean copy under the
/// duplicate verdict. Refuse it per row, like every other shape
/// no producer can mint; the clean rows beside it still land.
#[test]
fn inactive_snapshot_table_rows_are_refused_per_row() {
    let mut inactive = snapshot_table();
    inactive.active = false;
    assert!(
        !discovered_table_may_apply(&inactive),
        "an inactive row must be refused before the store"
    );
    let mut clean = snapshot_table();
    clean.id = "table-2".into();
    let landed = applyable_discovered_tables(&[inactive, clean]);
    assert_eq!(landed.len(), 1, "the clean row beside it must still land");
    assert_eq!(landed[0].id, "table-2");

    // An inactive copy must not incriminate its clean twin: refusal
    // is judged per row before duplication, so the live copy of
    // the same table still lands.
    let mut inactive_twin = snapshot_table();
    inactive_twin.active = false;
    let landed = applyable_discovered_tables(&[inactive_twin, snapshot_table()]);
    assert_eq!(landed.len(), 1, "the clean twin must still land");
    assert_eq!(landed[0].id, "table-1");
    assert!(landed[0].active);
}

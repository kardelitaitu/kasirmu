//! Tests for KDS event announcement decisions (`lan_kds.rs`).
//!
//! The decision these pin: the tablet announces a received KDS event only
//! when the placed event is plausible or the transition actually
//! applied (bumped/recalled/order-ready). An implausible placed
//! event and a refused/absorbed/failed transition must announce nothing,
//! exactly as a refused
//! table lease, a foreign CRDT batch, and an unapplied discovery snapshot
//! do.

use super::*;

/// An order-ready transition that applied is announced.
#[test]
fn applied_order_ready_is_announced() {
    let outcome = KdsEventOutcome::from_ready_result::<&str>(&Ok(true));
    assert!(matches!(outcome, KdsEventOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "an applied order-ready must be announced to the UI"
    );
}

/// An order-ready the forward-only status machine refused (late/replayed
/// event, reported as `Ok(false)`) changed nothing, so nothing may be
/// announced.
#[test]
fn refused_order_ready_is_not_announced() {
    let outcome = KdsEventOutcome::from_ready_result::<&str>(&Ok(false));
    assert!(matches!(outcome, KdsEventOutcome::NotApplied));
    assert!(
        !outcome.should_announce(),
        "a refused order-ready must not be announced"
    );
}

/// An order-ready whose write failed changed nothing, so nothing may be
/// announced.
#[test]
fn failed_order_ready_is_not_announced() {
    let outcome = KdsEventOutcome::from_ready_result(&Err("write failed"));
    assert!(matches!(outcome, KdsEventOutcome::NotApplied));
    assert!(
        !outcome.should_announce(),
        "an order-ready that did not apply must not be announced"
    );
}

/// A bumped/recalled event whose apply verdict is "changed the board"
/// is announced; one the machine absorbed or the arm refused changed
/// nothing and must announce nothing.
#[test]
fn kds_verdict_decides_the_announcement() {
    let applied = KdsEventOutcome::from_apply_verdict(true);
    assert!(
        applied.should_announce(),
        "an applied bump/recall must be announced to the UI"
    );
    let absorbed = KdsEventOutcome::from_apply_verdict(false);
    assert!(matches!(absorbed, KdsEventOutcome::NotApplied));
    assert!(
        !absorbed.should_announce(),
        "a bump/recall that changed nothing must not be announced"
    );
}

fn placed() -> kasirmu_lan::KdsOrderPlaced {
    kasirmu_lan::KdsOrderPlaced {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: None,
        stations: vec!["kitchen-1".into()],
        display_number: Some(7),
        table_number: Some("T5".into()),
        ticket_prefix: String::default(),
        items: vec![kasirmu_core::KdsLineItem {
            id: "l-1".into(),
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
        }],
        notes: String::default(),
        priority: false,
        occurred_at: "2026-12-28T10:00:00Z".into(),
    }
}

/// A producer-shaped placed event is announced, so the kitchen
/// board refetches the ticket that just landed.
#[test]
fn plausible_placed_is_announced() {
    let outcome = KdsEventOutcome::from_placed_plausibility(&placed());
    assert!(matches!(outcome, KdsEventOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "a plausible placed event must be announced to the UI"
    );
}

/// The placed arm announced on attempt alone, so a ticket naming
/// no order or no sale (refused whole by ingest), carrying no
/// lines (refused whole by `order_from_placed`), or stamped with
/// an unparseable time still announced a board change that never
/// landed. Like the table-claim arm, plausibility is judged
/// before announcing.
#[test]
fn implausible_placed_is_not_announced() {
    let mut blank_order = placed();
    blank_order.kds_order_id = "  ".into();
    let mut padded_order = placed();
    padded_order.kds_order_id = " kds-1 ".into();
    let mut blank_sale = placed();
    blank_sale.sale_id = String::default();
    let mut garbled_time = placed();
    garbled_time.occurred_at = "not-a-timestamp".into();
    let mut no_lines = placed();
    no_lines.items = vec![];
    for implausible in [
        blank_order,
        padded_order,
        blank_sale,
        garbled_time,
        no_lines,
    ] {
        let outcome = KdsEventOutcome::from_placed_plausibility(&implausible);
        assert!(matches!(outcome, KdsEventOutcome::NotApplied));
        assert!(
            !outcome.should_announce(),
            "an implausible placed event must announce nothing: {implausible:?}"
        );
    }
}

/// Ingest exact-matches every identity a placed ticket carries --
/// the optional store, each station target, and each line's id,
/// parent ticket, and sku -- and refuses the whole ticket when one
/// is blank, padded, or control-bearing (or a line names another
/// ticket). Plausibility judged only the header identities, so
/// such a ticket announced a board change ingest had refused
/// whole. Absent store and no stations stay legitimate (legacy /
/// broadcast), as ingest treats them.
#[test]
fn placed_with_garbled_carried_identity_is_not_announced() {
    let mut blank_store = placed();
    blank_store.store_id = Some("  ".into());
    let mut padded_station = placed();
    padded_station.stations = vec![" kitchen-1 ".into()];
    let mut blank_line_id = placed();
    blank_line_id.items[0].id = String::default();
    let mut control_sku = placed();
    control_sku.items[0].sku = "SO\u{7}UP".into();
    let mut foreign_line = placed();
    foreign_line.items[0].kds_order_id = "kds-2".into();
    for implausible in [
        blank_store,
        padded_station,
        blank_line_id,
        control_sku,
        foreign_line,
    ] {
        let outcome = KdsEventOutcome::from_placed_plausibility(&implausible);
        assert!(matches!(outcome, KdsEventOutcome::NotApplied));
        assert!(
            !outcome.should_announce(),
            "a placed ticket ingest refuses whole must announce nothing: {implausible:?}"
        );
    }
    let mut broadcast = placed();
    broadcast.store_id = None;
    broadcast.stations = vec![];
    assert!(
        KdsEventOutcome::from_placed_plausibility(&broadcast).should_announce(),
        "absent store and broadcast stations are legitimate and must announce"
    );
}

/// `order_from_placed` refuses a placed ticket whole for shapes
/// plausibility never judged: impossible quantities, a duplicated
/// line id or position, a line already past pending, a
/// non-positive display number, and unbelievable header or line
/// stamps (parseable is not believable -- a far-future or
/// pre-floor stamp wedges board ordering, so construction
/// refuses it). Apply still runs and refuses each whole, so
/// announcing any of them announced a board change that never
/// landed -- the phantom refetch this gate exists to prevent.
#[test]
fn placed_construction_refuses_whole_is_not_announced() {
    let mut zero_qty = placed();
    zero_qty.items[0].qty = 0;
    let mut negative_qty = placed();
    negative_qty.items[0].qty = -2;
    let mut duplicate_line = placed();
    duplicate_line.items.push(duplicate_line.items[0].clone());
    let mut duplicate_position = placed();
    let mut second = duplicate_position.items[0].clone();
    second.id = "l-2".into();
    duplicate_position.items.push(second);
    let mut past_pending = placed();
    past_pending.items[0].item_status = "ready".into();
    let mut zero_display = placed();
    zero_display.display_number = Some(0);
    let mut future_header = placed();
    future_header.occurred_at = "2999-01-01T00:00:00Z".into();
    let mut pre_floor_header = placed();
    pre_floor_header.occurred_at = "1970-01-01T00:00:00Z".into();
    let mut garbled_line_stamp = placed();
    garbled_line_stamp.items[0].created_at = "not-a-timestamp".into();
    let mut future_line_stamp = placed();
    future_line_stamp.items[0].created_at = "2999-01-01T00:00:00Z".into();
    for implausible in [
        zero_qty,
        negative_qty,
        duplicate_line,
        duplicate_position,
        past_pending,
        zero_display,
        future_header,
        pre_floor_header,
        garbled_line_stamp,
        future_line_stamp,
    ] {
        assert!(
            crate::kds_ticket::order_from_placed(&implausible).is_none(),
            "fixture must be a shape construction refuses whole: {implausible:?}"
        );
        let outcome = KdsEventOutcome::from_placed_plausibility(&implausible);
        assert!(matches!(outcome, KdsEventOutcome::NotApplied));
        assert!(
            !outcome.should_announce(),
            "a placed ticket construction refuses whole must announce nothing: {implausible:?}"
        );
    }
}

/// A plausible placed ticket the board refused anyway -- its line is
/// resident on another ticket, or ingest failed -- landed nothing,
/// so the plausibility verdict alone must not announce it. The same
/// ticket reported landed announces, as before.
#[test]
fn plausible_placed_ticket_that_did_not_land_is_not_announced() {
    let refused = KdsEventOutcome::from_placed_plausibility(&placed()).with_landed(false);
    assert!(matches!(refused, KdsEventOutcome::NotApplied));
    assert!(
        !refused.should_announce(),
        "a residency-refused placed ticket changed nothing and must not be announced"
    );
    let landed = KdsEventOutcome::from_placed_plausibility(&placed()).with_landed(true);
    assert!(
        landed.should_announce(),
        "a plausible placed ticket that landed must be announced to the UI"
    );
}

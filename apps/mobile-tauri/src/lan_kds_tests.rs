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

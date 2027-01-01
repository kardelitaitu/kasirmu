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

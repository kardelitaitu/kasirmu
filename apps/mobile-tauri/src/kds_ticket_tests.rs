use super::{discovered_quantities_plausible, order_from_placed};
use kasirmu_core::KdsLineItem;
use kasirmu_core::KdsOrder;
use kasirmu_lan::KdsOrderPlaced;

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

fn placed(items: Vec<KdsLineItem>) -> KdsOrderPlaced {
    KdsOrderPlaced {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: None,
        stations: vec!["kitchen-1".into()],
        display_number: Some(7),
        table_number: Some("T5".into()),
        ticket_prefix: String::new(),
        items,
        notes: String::new(),
        priority: false,
        occurred_at: "2026-12-28T10:00:00Z".into(),
    }
}

#[test]
fn a_real_ticket_builds_with_its_item_count_and_summary() {
    let order = order_from_placed(&placed(vec![line("l-1", 2), line("l-2", 3)]))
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
    assert!(order_from_placed(&placed(vec![line("l-1", 2), line("l-2", -5)])).is_none());
}

#[test]
fn quantities_summing_past_i64_refuse_instead_of_wrapping() {
    assert!(
        order_from_placed(&placed(vec![line("l-1", i64::MAX), line("l-2", 1)])).is_none(),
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
        notes: String::new(),
        table_number: None,
        priority: false,
        ticket_prefix: String::new(),
    }
}

#[test]
fn discovered_tickets_with_impossible_quantities_are_refused() {
    // The discovery snapshot is the twin of the placed event: it reaches
    // ingest whole, so a zero/negative line, an overflowing line sum, or
    // a non-positive header count would land verbatim on the queue.
    assert!(discovered_quantities_plausible(
        &discovered(5),
        &[line("l-1", 2), line("l-2", 3)]
    ));
    assert!(
        discovered_quantities_plausible(&discovered(5), &[]),
        "header-only legacy"
    );
    assert!(!discovered_quantities_plausible(
        &discovered(0),
        &[line("l-1", 1)]
    ));
    assert!(!discovered_quantities_plausible(&discovered(-3), &[]));
    assert!(!discovered_quantities_plausible(
        &discovered(1),
        &[line("l-1", 0)]
    ));
    assert!(!discovered_quantities_plausible(
        &discovered(1),
        &[line("l-1", 2), line("l-2", -5)]
    ));
    assert!(!discovered_quantities_plausible(
        &discovered(i64::MAX),
        &[line("l-1", i64::MAX), line("l-2", 1)]
    ));
}

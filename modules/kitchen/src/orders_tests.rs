use super::*;
use kasirmu_core::{Cart, CartLine, CreateKdsLineItemInput, CreateKdsOrderInput, Money, Sale, Sku};

fn conn_with_order() -> (rusqlite::Connection, String) {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("BURGER"),
        1,
        Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    let order = store
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: Some("store-1".into()),
            items_summary: "Burger".into(),
            item_count: 1,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    store
        .create_kds_line_items(
            &order.id,
            &[CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: None,
                modifiers: Vec::new(),
            }],
        )
        .unwrap();
    (conn, order.id)
}

#[test]
fn list_queue_get_and_lines_read_the_ticket() {
    let (conn, id) = conn_with_order();
    assert_eq!(list_orders(&conn, None, "kds-main").unwrap().len(), 1);
    assert_eq!(
        list_orders(&conn, Some("preparing"), "kds-main")
            .unwrap()
            .len(),
        0
    );
    assert_eq!(queue(&conn, Some("grill"), "kds-main").unwrap().len(), 1);
    assert_eq!(get_order(&conn, &id, "kds-main").unwrap().unwrap().id, id);
    let lines = order_lines(&conn, &id, "kds-main").unwrap();
    assert_eq!(lines.len(), 1);
    let updated = update_line_status(&conn, &lines[0].id, "preparing", "kds-main").unwrap();
    assert_eq!(updated.item_status, "preparing");
}

#[test]
fn served_ticket_recalls_backward_but_forward_moves_stay_forward() {
    let (conn, id) = conn_with_order();
    for status in ["preparing", "ready", "served"] {
        update_status(&conn, &id, status, "kds-main").unwrap();
    }
    let recalled = update_status(&conn, &id, "preparing", "kds-main").unwrap();
    assert_eq!(recalled.status, "preparing");
}

#[test]
fn empty_runtime_targets_create_no_tickets() {
    let (conn, _id) = conn_with_order();
    let orders = create_from_sale(&conn, "sale-any", "store-1", Some(&[])).unwrap();
    assert!(orders.is_empty());
}

#[test]
fn served_ticket_recalls_to_ready_and_cycles() {
    // Mutation pin: dropping "ready" from the recall arm survived —
    // only the preparing recall was exercised.
    let (conn, id) = conn_with_order();
    for status in ["preparing", "ready", "served"] {
        update_status(&conn, &id, status, "kds-main").unwrap();
    }
    let recalled = update_status(&conn, &id, "ready", "kds-main").unwrap();
    assert_eq!(recalled.status, "ready");
    update_status(&conn, &id, "served", "kds-main").unwrap();
    let recalled = update_status(&conn, &id, "preparing", "kds-main").unwrap();
    assert_eq!(recalled.status, "preparing");
}

use super::*;

#[test]
fn resolve_unknown_order_is_named_not_found() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let err = resolve_targets(&conn, "pos-main", "order-missing").unwrap_err();
    assert_eq!(err.to_string(), "KDS order not found: order-missing");
    assert!(matches!(err, KitchenError::OrderNotFound(_)));
}

#[test]
fn empty_rule_set_lists_and_saves() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    assert!(list_rules(&conn, "pos-main").unwrap().is_empty());
    assert!(save_rules(&conn, "pos-main", &[]).unwrap().is_empty());
}

fn routed_conn() -> (rusqlite::Connection, String, String, String) {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) VALUES ('cat-food', 'Food', '#06b6d4', '', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, kitchen_zone, created_at, updated_at) VALUES ('BURGER', 'BURGER', 'Burger', 500, 'USD', 'cat-food', 'grill', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let mut cart = kasirmu_core::Cart::new(usd);
    cart.add_line(kasirmu_core::CartLine::new(
        kasirmu_core::Sku::new("BURGER"),
        1,
        kasirmu_core::Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    let order = store
        .create_kds_order(kasirmu_core::CreateKdsOrderInput {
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
            &[kasirmu_core::CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: None,
                modifiers: Vec::new(),
            }],
        )
        .unwrap();
    let register = |name: &str, station: &str| {
        store
            .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
                name: name.into(),
                restaurant_pos_id: "pos-main".into(),
                station_ids: vec![station.into()],
            })
            .unwrap()
            .id
    };
    let grill = register("Grill display", "grill");
    let bar = register("Bar display", "bar");
    let ghost = register("Retired grill display", "grill");
    store.deactivate_kds_device(&ghost).unwrap();
    (conn, order.id, grill, bar)
}

#[test]
fn resolve_targets_uses_zone_active_devices_and_category_rules() {
    // Mutation pins: dropping the active-device filter, the
    // kitchen_zone lookup, or the category lookup all survived —
    // routing had no device/order fixture at all.
    let (conn, order_id, grill, bar) = routed_conn();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "zone routes to the active grill device only, not the retired one or the bar"
    );

    let saved = save_rules(
        &conn,
        "pos-main",
        &[KdsRoutingRuleInput {
            priority: 1,
            matcher: KdsRuleMatcher::Category,
            matcher_value: "cat-food".into(),
            target_station: "bar".into(),
            is_active: true,
        }],
    )
    .unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].matcher, KdsRuleMatcher::Category);
    assert_eq!(saved[0].matcher_value, "cat-food");
    assert_eq!(saved[0].target_station, "bar");
    assert_eq!(list_rules(&conn, "pos-main").unwrap(), saved);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "category rule overrides the zone default"
    );

    assert!(save_rules(&conn, "pos-main", &[]).unwrap().is_empty());
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "clearing the rule set restores zone routing"
    );
}

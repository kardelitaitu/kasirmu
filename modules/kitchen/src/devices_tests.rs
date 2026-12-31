use super::*;

#[test]
fn device_lifecycle_round_trips() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();
    let device = register(
        &conn,
        RegisterKdsDeviceInput {
            name: "Grill display".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: vec!["grill".into()],
        },
    )
    .unwrap();
    assert!(device.is_active);
    assert_eq!(list_for_restaurant(&conn, "pos-main").unwrap().len(), 1);
    assert_eq!(get(&conn, &device.id).unwrap().unwrap().id, device.id);
    update_status(&conn, &device.id, KdsConnectionStatus::Connected).unwrap();
    deactivate(&conn, &device.id).unwrap();
    assert!(!get(&conn, &device.id).unwrap().unwrap().is_active);
}

#[test]
fn ack_unknown_order_refuses_by_name() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    assert!(ack_order(&conn, " order-1", "device-1").is_err());
}

#[test]
fn ack_wins_once_then_reports_already_taken() {
    // Mutation pin: negating the ack result survived — only the
    // unknown-order refusal was exercised.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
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
    assert!(ack_order(&conn, &order.id, "device-1").unwrap());
    assert_eq!(
        store.get_kds_order(&order.id).unwrap().unwrap().status,
        "preparing"
    );
    assert!(
        !ack_order(&conn, &order.id, "device-2").unwrap(),
        "second ack reports already taken, not an error or a win"
    );
}

#[test]
fn registration_fields_scope_and_connection_status_are_exact() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();
    let device = register(
        &conn,
        RegisterKdsDeviceInput {
            name: "Grill display".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: vec!["grill".into(), "expo".into()],
        },
    )
    .unwrap();
    assert_eq!(device.name, "Grill display");
    assert_eq!(device.restaurant_pos_id, "pos-main");
    assert_eq!(device.station_ids, vec!["grill", "expo"]);
    assert_eq!(device.connection_status, KdsConnectionStatus::Disconnected);
    assert_eq!(device.last_seen_at, None);
    assert!(list_for_restaurant(&conn, "pos-other").unwrap().is_empty());
    assert!(get(&conn, "device-missing").unwrap().is_none());

    update_status(&conn, &device.id, KdsConnectionStatus::Connected).unwrap();
    let seen = get(&conn, &device.id).unwrap().unwrap();
    assert_eq!(seen.connection_status, KdsConnectionStatus::Connected);
    assert!(seen.last_seen_at.is_some(), "connect stamps last_seen_at");
}

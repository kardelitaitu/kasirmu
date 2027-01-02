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

#[test]
fn unknown_device_doors_refuse_typed_and_deactivate_is_idempotent() {
    // Mutation pins: swallowing the store error in update_status /
    // deactivate (returning Ok for a device that does not exist)
    // survived — only the happy path was exercised. A deactivated
    // device must also stay listed for audit, so filtering inactive
    // rows out of the listing is pinned here too.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();

    let err = update_status(&conn, "device-missing", KdsConnectionStatus::Connected).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_device",
                ..
            })
        ),
        "status for unknown device refuses typed: {err:?}"
    );
    let err = deactivate(&conn, "device-missing").unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_device",
                ..
            })
        ),
        "deactivate of unknown device refuses typed: {err:?}"
    );
    // An unknown ORDER ack is the optimistic-locking answer, not an
    // error: nobody won because there is nothing to win.
    assert!(!ack_order(&conn, "order-missing", "device-1").unwrap());

    let device = register(
        &conn,
        RegisterKdsDeviceInput {
            name: "Grill display".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: vec!["grill".into()],
        },
    )
    .unwrap();
    deactivate(&conn, &device.id).unwrap();
    deactivate(&conn, &device.id).expect("replayed deactivate is idempotent");
    let listed = list_for_restaurant(&conn, "pos-main").unwrap();
    assert_eq!(listed.len(), 1, "deactivated device stays listed for audit");
    assert!(!listed[0].is_active);
    update_status(&conn, &device.id, KdsConnectionStatus::Disconnected).unwrap();
    assert_eq!(
        get(&conn, &device.id).unwrap().unwrap().connection_status,
        KdsConnectionStatus::Disconnected
    );
}

#[test]
fn invisible_edged_registration_identities_refuse_instead_of_poisoning_routing() {
    // Twin of the routing save door: name, scope and station ids are
    // matched verbatim downstream (unique-name guard, list/resolve
    // scope, station claims), but the core identity gate cannot see
    // invisible format characters. An invisible-edged station
    // registered successfully, claimed nothing, and then made every
    // resolve for that station refuse (stored-inexact device gate)
    // or broadcast; an invisible-edged name slipped a second
    // visually identical display past the unique guard.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();
    let input = |name: &str, scope: &str, stations: Vec<&str>| RegisterKdsDeviceInput {
        name: name.into(),
        restaurant_pos_id: scope.into(),
        station_ids: stations.into_iter().map(Into::into).collect(),
    };
    for (case, field) in [
        (
            input("Grill display", "pos-main", vec!["\u{200b}grill"]),
            "station_ids",
        ),
        (
            input("Grill display", "pos-main", vec!["\u{200b}"]),
            "station_ids",
        ),
        (
            input("Grill display", "pos-main", vec!["grill\u{200b}"]),
            "station_ids",
        ),
        (
            input("\u{200b}Grill display", "pos-main", vec!["grill"]),
            "name",
        ),
        (
            input("Grill display", "\u{200b}pos-main", vec!["grill"]),
            "restaurant_pos_id",
        ),
        (
            input("Grill display", "\u{200b}", vec!["grill"]),
            "restaurant_pos_id",
        ),
    ] {
        let err = register(&conn, case).unwrap_err();
        assert!(
            matches!(&err, KitchenError::Validation { field: got, .. } if *got == field),
            "expected Validation on {field}, got {err:?}"
        );
    }
    assert!(
        list_for_restaurant(&conn, "pos-main").unwrap().is_empty(),
        "no refused registration may leave a stored device"
    );
    // Interior invisible characters are part of a spelling, and the
    // exact registration still works afterwards.
    let device = register(
        &conn,
        input("Gr\u{200b}ill display", "pos-main", vec!["grill"]),
    )
    .expect("interior invisible character stays legitimate");
    assert_eq!(device.station_ids, vec!["grill"]);
    assert_eq!(list_for_restaurant(&conn, "pos-main").unwrap().len(), 1);
}

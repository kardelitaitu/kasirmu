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

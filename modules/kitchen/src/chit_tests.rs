use super::*;
use std::sync::Mutex;

fn order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.into(),
        sale_id: format!("sale-{id}"),
        store_id: Some("store-1".into()),
        target_instance_id: Some("kds-main".into()),
        status: "pending".into(),
        items_summary: "Burger".into(),
        item_count: 1,
        display_number: Some(1),
        ticket_prefix: String::default(),
        received_at: "2026-08-09T12:00:00.000Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

#[tokio::test]
async fn routed_jobs_print_to_selected_printers_and_report_callback() {
    let registry = kasirmu_hal::DriverRegistry::default();
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry
        .register_printer("printer-grill", grill.clone())
        .await;
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"kds-main","target_instance_id":"printer-grill","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    let printed: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, target: Option<&str>| {
        printed
            .lock()
            .unwrap()
            .push((order.id.clone(), target.map(str::to_owned)));
    };
    try_auto_print_kds_chit_jobs(
        &[order("order-1")],
        &["kds-main".into()],
        &plan,
        &registry,
        Some(&callback),
    )
    .await;
    assert_eq!(grill.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        printed.into_inner().unwrap(),
        vec![("order-1".into(), Some("printer-grill".into()))]
    );
}

#[tokio::test]
async fn no_printer_skips_without_callback() {
    let registry = kasirmu_hal::DriverRegistry::default();
    assert!(!print_kds_chit_for_order(&order("order-1"), &registry, None).await);
    try_auto_print_kds_chits(&[], &registry, None).await;
}

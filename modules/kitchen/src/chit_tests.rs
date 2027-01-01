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

#[tokio::test]
async fn kitchen_printer_preferred_and_default_is_fallback() {
    // Mutation pin: dropping the "default" fallback survived.
    let registry = kasirmu_hal::DriverRegistry::default();
    let fallback = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("default", fallback.clone()).await;
    let printed: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, target: Option<&str>| {
        printed
            .lock()
            .unwrap()
            .push((order.id.clone(), target.map(str::to_owned)));
    };
    assert!(print_kds_chit_for_order(&order("order-1"), &registry, Some(&callback)).await);
    assert_eq!(fallback.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        printed.into_inner().unwrap(),
        vec![("order-1".into(), None)],
        "legacy fallback reports no target instance"
    );

    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    let fallback = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    registry.register_printer("default", fallback.clone()).await;
    assert!(print_kds_chit_for_order(&order("order-2"), &registry, None).await);
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(fallback.printed_raw.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn routed_job_accepts_printer_alias_and_never_falls_back() {
    // Mutation pin: dropping the printer:<id> alias survived.
    let registry = kasirmu_hal::DriverRegistry::default();
    let aliased = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry
        .register_printer("printer:grill-1", aliased.clone())
        .await;
    let job = KdsChitJob {
        order_id: "order-1".into(),
        kds_instance_id: "kds-main".into(),
        hardware_instance_id: "grill-1".into(),
    };
    let printed: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, target: Option<&str>| {
        printed
            .lock()
            .unwrap()
            .push((order.id.clone(), target.map(str::to_owned)));
    };
    assert!(print_kds_chit_job(&job, &order("order-1"), &registry, Some(&callback)).await);
    assert_eq!(aliased.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        printed.into_inner().unwrap(),
        vec![("order-1".into(), Some("grill-1".into()))]
    );

    // Topology selected this endpoint: an unregistered hardware id
    // must skip, never reroute to kitchen/default.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    assert!(!print_kds_chit_job(&job, &order("order-1"), &registry, None).await);
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn failing_printer_returns_false_without_callback() {
    // Mutation pin: reporting success on print failure survived.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    registry.register_printer("kitchen", kitchen.clone()).await;
    let printed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, _target: Option<&str>| {
        printed.lock().unwrap().push(order.id.clone());
    };
    assert!(!print_kds_chit_for_order(&order("order-1"), &registry, Some(&callback)).await);
    assert!(printed.into_inner().unwrap().is_empty());
}

#[tokio::test]
async fn model_58_printer_gets_narrow_chit() {
    // Mutation pin: changing the "58" model check survived — the
    // separator rule is exactly paper-width characters wide.
    let registry = kasirmu_hal::DriverRegistry::default();
    let narrow = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::with_info(
        kasirmu_hal::DeviceInfo::new("mock", "Thermal58", "0000"),
    ));
    registry.register_printer("kitchen", narrow.clone()).await;
    assert!(print_kds_chit_for_order(&order("order-1"), &registry, None).await);
    let raw = narrow.printed_raw.lock().unwrap()[0].clone();
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains(&"─".repeat(32)), "narrow separator: {text}");
    assert!(!text.contains(&"─".repeat(33)), "not standard width");

    let registry = kasirmu_hal::DriverRegistry::default();
    let standard = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", standard.clone()).await;
    assert!(print_kds_chit_for_order(&order("order-1"), &registry, None).await);
    let raw = standard.printed_raw.lock().unwrap()[0].clone();
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains(&"─".repeat(48)), "standard separator");
}

#[tokio::test]
async fn batch_prints_every_order_and_continues_after_a_failure() {
    // Mutation pins: stopping the batch after the first order, or
    // aborting it on the first printer failure, survived — batches
    // were only exercised empty or with a single order.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    registry.register_printer("kitchen", kitchen.clone()).await;
    let printed: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, target: Option<&str>| {
        printed
            .lock()
            .unwrap()
            .push((order.id.clone(), target.map(str::to_owned)));
    };
    try_auto_print_kds_chits(
        &[order("order-1"), order("order-2"), order("order-3")],
        &registry,
        Some(&callback),
    )
    .await;
    assert_eq!(
        kitchen.printed_raw.lock().unwrap().len(),
        2,
        "the two orders after the failure still print"
    );
    assert_eq!(
        printed.into_inner().unwrap(),
        vec![("order-2".into(), None), ("order-3".into(), None)],
        "callbacks fire only for chits that reached the printer, in order"
    );
}

#[tokio::test]
async fn ghost_job_is_skipped_and_duplicate_jobs_print_as_given() {
    // Mutation pins: aborting the job list on a ghost job (continue
    // mutated to break/return) and deduplicating at print time
    // survived — jobs were only built, never printed, as a list.
    let registry = kasirmu_hal::DriverRegistry::default();
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry
        .register_printer("printer-grill", grill.clone())
        .await;
    let job = |order_id: &str| KdsChitJob {
        order_id: order_id.into(),
        kds_instance_id: "kds-main".into(),
        hardware_instance_id: "printer-grill".into(),
    };
    let printed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, _target: Option<&str>| {
        printed.lock().unwrap().push(order.id.clone());
    };
    print_kds_chit_jobs(
        &[job("order-ghost"), job("order-1"), job("order-1")],
        &[order("order-1")],
        &registry,
        Some(&callback),
    )
    .await;
    assert_eq!(grill.printed_raw.lock().unwrap().len(), 2);
    assert_eq!(
        printed.into_inner().unwrap(),
        vec!["order-1".to_string(), "order-1".to_string()]
    );
}

#[tokio::test]
async fn auto_print_skips_terminal_tickets_but_manual_reprint_still_works() {
    // A retried create-from-sale returns the existing ticket even
    // after it was served, and the caller auto-prints whatever the
    // create returned: without a status gate the replay reprints a
    // chit for food already served (or cancelled), inviting the
    // kitchen to cook it again. Auto-print is for newly fired
    // tickets only; the manual reprint door stays available.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    registry
        .register_printer("printer-grill", grill.clone())
        .await;
    let mut served = order("order-served");
    served.status = "served".into();
    let mut cancelled = order("order-cancelled");
    cancelled.status = "cancelled".into();
    let mut ready = order("order-ready");
    ready.status = "ready".into();
    let batch = [served.clone(), cancelled, ready];
    let printed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, _target: Option<&str>| {
        printed.lock().unwrap().push(order.id.clone());
    };

    try_auto_print_kds_chits(&batch, &registry, Some(&callback)).await;
    assert_eq!(
        kitchen.printed_raw.lock().unwrap().len(),
        1,
        "legacy auto-print fires only the active ticket"
    );

    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"kds-main","target_instance_id":"printer-grill","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    try_auto_print_kds_chit_jobs(
        &batch,
        &["kds-main".into()],
        &plan,
        &registry,
        Some(&callback),
    )
    .await;
    assert_eq!(
        grill.printed_raw.lock().unwrap().len(),
        1,
        "routed auto-print fires only the active ticket"
    );
    assert_eq!(
        printed.into_inner().unwrap(),
        vec!["order-ready".to_string(), "order-ready".to_string()],
        "no printed callback for terminal tickets"
    );

    assert!(
        print_kds_chit_for_order(&served, &registry, None).await,
        "manual reprint of a served ticket still works"
    );
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn failing_kitchen_printer_falls_back_to_default() {
    // A kitchen printer that is registered but disconnected (off,
    // unplugged) must not swallow the chit when the default receipt
    // printer is healthy: auto-print is best-effort and nobody sees
    // the false, so without the fallback the paid ticket never
    // reaches paper. The fallback is the documented safety net for
    // exactly this legacy path; routed jobs stay pinned to their
    // topology-selected endpoint.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    let fallback = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    registry.register_printer("default", fallback.clone()).await;
    let printed: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, target: Option<&str>| {
        printed
            .lock()
            .unwrap()
            .push((order.id.clone(), target.map(str::to_owned)));
    };
    assert!(
        print_kds_chit_for_order(&order("order-1"), &registry, Some(&callback)).await,
        "healthy default printer rescues the chit"
    );
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 0);
    assert_eq!(fallback.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        printed.into_inner().unwrap(),
        vec![("order-1".into(), None)],
        "callback fires once, for the chit that reached paper"
    );

    // Both printers failing is still a clean false with no callback.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    let fallback = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    fallback.set_next_error(kasirmu_hal::HalError::Disconnected);
    registry.register_printer("kitchen", kitchen).await;
    registry.register_printer("default", fallback).await;
    let printed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, _target: Option<&str>| {
        printed.lock().unwrap().push(order.id.clone());
    };
    assert!(!print_kds_chit_for_order(&order("order-2"), &registry, Some(&callback)).await);
    assert!(printed.into_inner().unwrap().is_empty());

    // The same printer registered under both ids is not a fallback:
    // retrying it could reprint a partially printed chit.
    let registry = kasirmu_hal::DriverRegistry::default();
    let shared = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    shared.set_next_error(kasirmu_hal::HalError::Disconnected);
    registry.register_printer("kitchen", shared.clone()).await;
    registry.register_printer("default", shared.clone()).await;
    assert!(!print_kds_chit_for_order(&order("order-3"), &registry, None).await);
    assert_eq!(
        shared.printed_raw.lock().unwrap().len(),
        0,
        "same device under both ids is attempted once, not retried as its own fallback"
    );
}

#[tokio::test]
async fn legacy_auto_print_dedupes_duplicated_order_in_batch() {
    // Twin parity with the routed path, where build_kds_chit_jobs
    // dedupes a duplicated order so its chits print once: the legacy
    // batch printed every copy, so a caller list that carries the
    // same ticket twice (merged fan-out/retry results) fired two
    // identical chits and the kitchen could cook the order twice.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    let printed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let callback = |order: &KdsOrder, _target: Option<&str>| {
        printed.lock().unwrap().push(order.id.clone());
    };
    try_auto_print_kds_chits(
        &[order("order-1"), order("order-1"), order("order-2")],
        &registry,
        Some(&callback),
    )
    .await;
    assert_eq!(
        kitchen.printed_raw.lock().unwrap().len(),
        2,
        "duplicated ticket prints once, distinct ticket still prints"
    );
    assert_eq!(
        printed.into_inner().unwrap(),
        vec!["order-1".to_string(), "order-2".to_string()],
        "one printed callback per ticket, in batch order"
    );

    // A stale terminal copy earlier in the batch must not suppress
    // the active copy of the same ticket that follows it.
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    let mut served = order("order-3");
    served.status = "served".into();
    try_auto_print_kds_chits(&[served, order("order-3")], &registry, None).await;
    assert_eq!(
        kitchen.printed_raw.lock().unwrap().len(),
        1,
        "active copy prints despite stale terminal copy ahead of it"
    );
}

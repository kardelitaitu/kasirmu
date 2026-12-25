use super::*;

fn handle_with_rx() -> (LanForwarderHandle, broadcast::Receiver<String>) {
    let handle = LanEventForwarder::new("127.0.0.1:0".into(), None).handle();
    let rx = handle.tx.subscribe();
    (handle, rx)
}

/// Every factory on the handle must hand out a handler wired to the SAME
/// broadcast channel the handle owns (the desktop shell registers all five
/// on its event bus in `setup_lan.rs`), and every one is a plugin bridge:
/// fan-out only, never an in-transaction contributor that could reject the
/// originating operation.
#[test]
fn every_factory_handler_broadcasts_and_is_a_plugin_bridge() {
    let (handle, mut rx) = handle_with_rx();

    let sale = handle.sale_completed_handler();
    assert_eq!(sale.handler_type(), HandlerType::PluginBridge);
    sale.handle(&SaleCompleted {
        sale_id: "sale-1".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 1500,
        currency: "IDR".into(),
        customer_id: None,
    })
    .unwrap();
    assert!(rx.try_recv().unwrap().contains("\"sale-1\""));

    let course = handle.course_fired_handler();
    assert_eq!(course.handler_type(), HandlerType::PluginBridge);
    course
        .handle(&CourseFired {
            sale_id: "sale-2".into(),
            store_id: None,
            course_id: "main".into(),
            display_number: Some(7),
            items: vec![],
        })
        .unwrap();
    let line = rx.try_recv().unwrap();
    assert!(
        line.contains("\"sale-2\"") && line.contains("\"main\""),
        "{line}"
    );

    let kds = handle.kds_sync_handler();
    assert_eq!(kds.handler_type(), HandlerType::PluginBridge);
    kds.handle(&KdsSyncEvent::OrderReady(KdsOrderReady {
        kds_order_id: "kds-1".into(),
        sale_id: "sale-3".into(),
        stations: vec!["grill".into()],
        display_number: None,
        ready_at: None,
        bumped_by: None,
        occurred_at: "2026-12-25T00:00:00Z".into(),
    }))
    .unwrap();
    assert!(rx.try_recv().unwrap().contains("kds.order_ready"));

    let table = handle.table_sync_handler();
    assert_eq!(table.handler_type(), HandlerType::PluginBridge);
    table
        .handle(&TableSyncEvent::LockReleased(TableLockReleased {
            table_id: "tbl-1".into(),
            terminal_id: "tablet-a".into(),
            released_at: "2026-12-25T00:00:00Z".into(),
        }))
        .unwrap();
    assert!(rx.try_recv().unwrap().contains("table.lock_released"));

    let crdt = handle.crdt_sync_handler();
    assert_eq!(crdt.handler_type(), HandlerType::PluginBridge);
    crdt.handle(&CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
        batch: vec![],
        origin_terminal_id: "tablet-b".into(),
        occurred_at: "2026-12-25T00:00:00Z".into(),
    }))
    .unwrap();
    assert!(rx.try_recv().unwrap().contains("crdt.delta_broadcast"));
}

/// `broadcast` is the raw uplink relay path (`setup_lan.rs` forwards peer
/// lines verbatim): bytes must arrive untouched, and a moment with no peer
/// subscribed is a silent drop, never an error or panic — the same holds
/// for a typed handler firing into an empty channel.
#[test]
fn broadcast_is_verbatim_and_tolerates_no_receivers() {
    let (handle, mut rx) = handle_with_rx();
    handle.broadcast("{\"type\":\"raw\",\"n\":1}".into());
    assert_eq!(rx.try_recv().unwrap(), "{\"type\":\"raw\",\"n\":1}");

    drop(rx);
    handle.broadcast("nobody-listening".into());
    handle
        .sale_completed_handler()
        .handle(&SaleCompleted {
            sale_id: "sale-x".into(),
            store_id: None,
            line_items: vec![],
            total_minor: 0,
            currency: "IDR".into(),
            customer_id: None,
        })
        .expect("no receivers must not fail the originating operation");
}

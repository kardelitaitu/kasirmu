use super::*;
use crate::transport::usb::DeviceCategory;

#[test]
fn try_new_stores_info() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0416,
        pid: 0x5011,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN007".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info);
    let info = printer.device_info();
    assert_eq!(info.vendor, "Epson");
    assert_eq!(info.model, "TM-T20");
    assert_eq!(info.serial, "SN007");
}

#[test]
fn device_info_reflects_manufacturer() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0519,
        pid: 0x0301,
        manufacturer: "Star".into(),
        product: "TSP100".into(),
        serial: "SN008".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info);
    assert_eq!(printer.device_info().vendor, "Star");
}

#[test]
fn with_partial_cut_enables() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0416,
        pid: 0x5011,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info).with_partial_cut(true);
    assert!(printer.partial_cut);
}

#[test]
fn default_partial_cut_is_false() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0416,
        pid: 0x5011,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info);
    assert!(!printer.partial_cut);
}

#[test]
fn discover_all_does_not_panic() {
    let printers = UsbReceiptPrinter::discover_all();
    // No USB hardware expected in CI — empty vec is fine.
    assert!(printers.is_empty() || !printers.is_empty());
}

#[test]
fn try_new_preserves_usb_info() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0416,
        pid: 0x5011,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN009".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info.clone());
    assert_eq!(printer.usb_info.vid, 0x0416);
    assert_eq!(printer.usb_info.pid, 0x5011);
    assert_eq!(printer.usb_info.serial, "SN009");
}

#[tokio::test]
async fn oversized_payload_is_rejected() {
    let usb_info = UsbDeviceInfo {
        vid: 0x0416,
        pid: 0x5011,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN009".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: Some(0x02),
        category: DeviceCategory::Printer,
        label: String::default(),
    };
    let printer = UsbReceiptPrinter::try_new(usb_info);
    let huge_data = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES + 1];
    let res = printer.print_raw(&huge_data).await;
    assert!(matches!(res, Err(HalError::Protocol(_))));
}

#[test]
fn a_disconnect_drops_the_cached_handle_so_the_next_write_reopens() {
    let mut slot = Some(7u32);
    let res = settle_write(&mut slot, Err(UsbWriteError::Disconnected));
    assert!(matches!(res, Err(HalError::Disconnected)));
    assert_eq!(slot, None, "a dead handle must not read as connected");
}

#[test]
fn a_stall_keeps_the_cached_handle_and_reports_the_counts() {
    let mut slot = Some(7u32);
    let res = settle_write(
        &mut slot,
        Err(UsbWriteError::ZeroProgress {
            written: 3,
            total: 10,
        }),
    );
    match res {
        Err(HalError::Protocol(msg)) => {
            assert!(msg.contains("3 of 10"), "counts must surface: {msg}");
        }
        other => panic!("expected Protocol stall, got {other:?}"),
    }
    assert_eq!(slot, Some(7), "the device may still be present");
}

#[test]
fn a_transport_error_keeps_the_cached_handle_and_its_message() {
    let mut slot = Some(7u32);
    let res = settle_write(&mut slot, Err(UsbWriteError::Usb("pipe error".into())));
    assert!(matches!(res, Err(HalError::Usb(ref m)) if m == "pipe error"));
    assert_eq!(slot, Some(7));
}

#[test]
fn a_completed_write_keeps_the_cached_handle() {
    let mut slot = Some(7u32);
    assert!(settle_write(&mut slot, Ok(())).is_ok());
    assert_eq!(slot, Some(7));
}

fn printer_without_out_endpoint() -> UsbReceiptPrinter {
    UsbReceiptPrinter::try_new(UsbDeviceInfo {
        // No real device carries this VID/PID, so any attempt to open the
        // hardware first fails with a *different* NotFound than the
        // endpoint refusal — which is exactly the ordering under test.
        vid: 0xFFFF,
        pid: 0xFFFF,
        manufacturer: "Epson".into(),
        product: "TM-T20".into(),
        serial: "SN010".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: None,
        category: DeviceCategory::Printer,
        label: String::default(),
    })
}

#[tokio::test]
async fn a_printer_without_an_out_endpoint_is_refused_before_connecting() {
    let printer = printer_without_out_endpoint();
    let res = printer.print_raw(b"hello").await;
    assert!(
        matches!(res, Err(HalError::NotFound(ref m)) if m.contains("no OUT endpoint")),
        "endpoint refusal must precede any hardware open, got {res:?}"
    );
    assert!(
        printer.handle.lock().await.is_none(),
        "a refused write must not claim/cache a device handle"
    );
}

#[tokio::test]
async fn cut_on_a_printer_without_an_out_endpoint_is_refused_before_connecting() {
    let printer = printer_without_out_endpoint();
    let res = printer.cut().await;
    assert!(
        matches!(res, Err(HalError::NotFound(ref m)) if m.contains("no OUT endpoint")),
        "cut must surface the endpoint refusal, not a connect failure, got {res:?}"
    );
    assert!(printer.handle.lock().await.is_none());
}

#[test]
fn a_transfer_acknowledging_more_than_sent_is_refused_not_success() {
    // A bulk transfer cannot move more bytes than it was handed. If the
    // device (or a broken transport) claims it did, the byte accounting is
    // untrustworthy: reporting Ok would claim a receipt printed on the word
    // of a count that is provably impossible.
    let err = write_bulk_all(b"AB", |_| Ok(3))
        .expect_err("over-acknowledgement must not read as a completed write");
    assert_eq!(
        err,
        UsbWriteError::OverAcknowledged {
            acknowledged: 3,
            remaining: 2
        }
    );
    // The bound is the bytes remaining, not the whole payload: a second
    // transfer may not claim the already-delivered prefix again.
    let mut first = true;
    let err = write_bulk_all(b"ABCDEF", |_| {
        if first {
            first = false;
            Ok(4)
        } else {
            Ok(3)
        }
    })
    .expect_err("claiming 3 of the 2 remaining bytes is impossible");
    assert_eq!(
        err,
        UsbWriteError::OverAcknowledged {
            acknowledged: 3,
            remaining: 2
        }
    );
}

#[test]
fn an_over_acknowledgement_keeps_the_cached_handle_and_reports_the_counts() {
    let mut slot = Some(7u32);
    let res = settle_write(
        &mut slot,
        Err(UsbWriteError::OverAcknowledged {
            acknowledged: 3,
            remaining: 2,
        }),
    );
    match res {
        Err(HalError::Protocol(msg)) => {
            assert!(
                msg.contains("3") && msg.contains("2"),
                "counts must surface: {msg}"
            );
        }
        other => panic!("expected Protocol over-acknowledgement, got {other:?}"),
    }
    assert_eq!(slot, Some(7), "the device may still be present");
}

#[test]
fn writing_through_an_empty_slot_refuses_before_any_transfer() {
    let mut slot: Option<u32> = None;
    let mut attempted = false;
    let res = write_via_slot(&mut slot, b"RECEIPT", |_, _| {
        attempted = true;
        Ok(7)
    });
    assert!(
        matches!(res, Err(HalError::NotFound(ref m)) if m.contains("not connected")),
        "no handle must refuse, not report a printed receipt, got {res:?}"
    );
    assert!(!attempted, "no transfer may be attempted without a handle");
}

#[test]
fn a_disconnect_mid_write_through_the_slot_clears_it_for_reopen() {
    let mut slot = Some(7u32);
    let mut first = true;
    let res = write_via_slot(&mut slot, b"RECEIPT-AND-CUT", |_, chunk| {
        if first {
            first = false;
            Ok(chunk.len().min(4))
        } else {
            Err(rusb::Error::NoDevice)
        }
    });
    assert!(matches!(res, Err(HalError::Disconnected)), "got {res:?}");
    assert_eq!(
        slot, None,
        "the dead handle must be dropped so the next write reopens"
    );
}

#[test]
fn short_transfers_through_the_slot_deliver_everything_and_keep_the_handle() {
    let mut slot = Some(7u32);
    let mut delivered = Vec::new();
    let res = write_via_slot(&mut slot, b"RECEIPT-AND-CUT", |_, chunk| {
        let n = chunk.len().min(4);
        delivered.extend_from_slice(&chunk[..n]);
        Ok(n)
    });
    assert!(res.is_ok(), "got {res:?}");
    assert_eq!(delivered, b"RECEIPT-AND-CUT");
    assert_eq!(slot, Some(7), "a completed write keeps the handle cached");
}

#[test]
fn usb_cut_command_matches_the_configured_cut_exactly() {
    // Exact bytes, not the escpos constants compared to themselves:
    // GS V 0 is a full cut, GS V 1 leaves a tab. A swapped arm in
    // cut_command must fail here, since no fake USB handle exists to
    // observe what cut() actually sends.
    assert_eq!(cut_command(false), &[0x1D, 0x56, 0x00]);
    assert_eq!(cut_command(true), &[0x1D, 0x56, 0x01]);
}

#[tokio::test]
async fn a_payload_at_exactly_the_maximum_is_not_size_refused() {
    // MAX_PRINT_PAYLOAD_BYTES is the maximum *allowable* size, so a
    // payload of exactly that length passes the size gate and is
    // refused only by the next check (here: no OUT endpoint). A
    // `>=` size gate survived every test because the oversized case
    // only ever probed MAX + 1.
    let printer = printer_without_out_endpoint();
    let at_max = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES];
    let res = printer.print_raw(&at_max).await;
    assert!(
        matches!(res, Err(HalError::NotFound(ref m)) if m.contains("no OUT endpoint")),
        "exactly-max payload must reach the endpoint refusal, not the size refusal, got {res:?}"
    );
    assert!(printer.handle.lock().await.is_none());
}

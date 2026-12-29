use super::*;

#[tokio::test]
async fn barcode_mock_returns_pushed_codes() {
    let m = MockBarcodeScanner::new();
    m.push(Barcode::new("ABC"));
    m.push(Barcode::new("DEF"));
    let mut dyn_scanner: Box<dyn BarcodeScanner> = m.connect().await.unwrap();
    assert_eq!(dyn_scanner.poll(0).await.unwrap().unwrap().code, "ABC");
    assert_eq!(dyn_scanner.poll(0).await.unwrap().unwrap().code, "DEF");
    assert!(dyn_scanner.poll(0).await.unwrap().is_none());
}

#[tokio::test]
async fn receipt_mock_captures_bodies() {
    let p = MockReceiptPrinter::new();
    p.print_receipt("hello\n").await.unwrap();
    p.print_receipt("world\n").await.unwrap();
    assert_eq!(p.printed.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn drawer_mock_counts_opens() {
    let d = MockCashDrawer::new();
    d.open().await.unwrap();
    d.open().await.unwrap();
    assert_eq!(d.open_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn printer_returns_programmed_error() {
    let p = MockReceiptPrinter::new();
    p.set_next_error(HalError::Disconnected);
    assert!(matches!(
        p.print_receipt("x").await,
        Err(HalError::Disconnected)
    ));
    // After the error is consumed, subsequent calls succeed.
    p.print_receipt("y").await.unwrap();
}

#[tokio::test]
async fn printer_mock_error_slot_is_shared_by_both_write_paths_and_one_shot() {
    let p = MockReceiptPrinter::new();
    p.set_next_error(HalError::Busy);

    // ONE slot, TWO consumers: the first write of either kind takes it, so
    // a programmed error does not survive the call that returns it and the
    // call after that — on the other write path — is already clear.
    assert!(matches!(p.print_receipt("a").await, Err(HalError::Busy)));
    p.print_raw(b"b").await.unwrap();
    p.print_receipt("c").await.unwrap();

    // The failed call left no capture, which is what lets a test assert
    // "the system did not retry".
    assert_eq!(p.printed.lock().unwrap().as_slice(), ["c"]);
    assert_eq!(p.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn barcode_mock_queue_len() {
    let m = MockBarcodeScanner::new();
    assert_eq!(m.queue_len(), 0);
    m.push(Barcode::new("A"));
    m.push(Barcode::new("B"));
    assert_eq!(m.queue_len(), 2);
    // Poll consumes one.
    let mut dyn_scanner: Box<dyn BarcodeScanner> = m.connect().await.unwrap();
    dyn_scanner.poll(0).await.unwrap();
    assert_eq!(m.queue_len(), 1);
}

#[tokio::test]
async fn barcode_mock_cancel() {
    let m = MockBarcodeScanner::new();
    let dyn_scanner = m.connect().await.unwrap();
    dyn_scanner.cancel().await.unwrap();
    assert_eq!(m.cancel_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn printer_mock_captures_raw_bytes() {
    let p = MockReceiptPrinter::new();
    p.print_raw(b"\x1b@\x0a").await.unwrap();
    p.print_raw(b"hello").await.unwrap();
    assert_eq!(p.printed_raw.lock().unwrap().len(), 2);
    assert_eq!(p.printed_raw.lock().unwrap()[0], b"\x1b@\x0a");
}

#[tokio::test]
async fn printer_mock_error_affects_raw_too() {
    let p = MockReceiptPrinter::new();
    p.set_next_error(HalError::Busy);
    assert!(matches!(p.print_raw(b"x").await, Err(HalError::Busy)));
    // Error consumed, next call succeeds.
    p.print_raw(b"y").await.unwrap();
}

#[tokio::test]
async fn drawer_error_is_returned() {
    let d = MockCashDrawer::new();
    d.set_next_error(HalError::Timeout(100));
    assert!(matches!(d.open().await, Err(HalError::Timeout(100))));
    // After error is consumed, subsequent open succeeds.
    d.open().await.unwrap();
    assert_eq!(d.open_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn drawer_is_open_defaults_to_disconnected() {
    // When no response is programmed, is_open returns Disconnected.
    let d = MockCashDrawer::new();
    let result = d.is_open().await;
    assert!(matches!(result, Err(HalError::Disconnected)));
}

#[tokio::test]
async fn drawer_is_open_programmable_closed() {
    let d = MockCashDrawer::new();
    d.set_is_open(Some(Ok(false)));
    assert!(!d.is_open().await.unwrap());
}

#[tokio::test]
async fn drawer_is_open_programmable_open() {
    let d = MockCashDrawer::new();
    d.set_is_open(Some(Ok(true)));
    assert!(d.is_open().await.unwrap());
}

#[tokio::test]
async fn drawer_is_open_programmable_error() {
    let d = MockCashDrawer::new();
    d.set_is_open(Some(Err(HalError::Timeout(50))));
    assert!(matches!(d.is_open().await, Err(HalError::Timeout(50))));
}

#[tokio::test]
async fn drawer_is_open_reverts_to_disconnected() {
    let d = MockCashDrawer::new();
    d.set_is_open(Some(Ok(true)));
    assert!(d.is_open().await.unwrap());
    // Revert to default.
    d.set_is_open(None);
    assert!(matches!(d.is_open().await, Err(HalError::Disconnected)));
}

#[tokio::test]
async fn mock_get_status_returns_default_ok() {
    let p = MockReceiptPrinter::new();
    let status = p.get_status().await.unwrap();
    assert_eq!(status.paper, PaperStatus::Ok);
    assert!(!status.cover_open);
    assert!(!status.drawer_open);
    assert!(status.is_ready());
    assert!(!status.has_fault());
}

#[tokio::test]
async fn mock_get_status_programmable() {
    let p = MockReceiptPrinter::new();
    p.set_status(PrinterStatus {
        paper: PaperStatus::Low,
        cover_open: false,
        drawer_open: true,
    });
    let status = p.get_status().await.unwrap();
    assert_eq!(status.paper, PaperStatus::Low);
    assert!(!status.cover_open);
    assert!(status.drawer_open);
}

#[tokio::test]
async fn mock_status_fault_detection() {
    let p = MockReceiptPrinter::new();
    // Empty paper + cover open = fault
    p.set_status(PrinterStatus {
        paper: PaperStatus::Empty,
        cover_open: true,
        drawer_open: false,
    });
    let status = p.get_status().await.unwrap();
    assert!(status.has_fault());
    assert!(!status.is_ready());
}

#[tokio::test]
async fn mock_status_is_ready_requires_ok_paper_and_closed_cover() {
    let p = MockReceiptPrinter::new();
    // Low paper + closed cover = should still be NOT ready
    p.set_status(PrinterStatus {
        paper: PaperStatus::Low,
        cover_open: false,
        drawer_open: false,
    });
    assert!(!p.get_status().await.unwrap().is_ready());
}

#[tokio::test]
async fn printer_mock_cut_counts_calls() {
    let p = MockReceiptPrinter::new();
    p.cut().await.unwrap();
    assert_eq!(p.cut_calls.load(Ordering::SeqCst), 1);
}

// ── Weight scale mock tests ──────────────────────────────────

#[test]
fn scale_mock_read_weight_returns_stable_zero() {
    let s = MockWeightScale::new();
    let reading = s.read_weight().unwrap();
    assert_eq!(reading.weight_grams, 0.0);
    assert!(reading.stable);
}

#[test]
fn scale_mock_counts_read_calls() {
    let s = MockWeightScale::new();
    s.read_weight().unwrap();
    s.read_weight().unwrap();
    s.read_weight().unwrap();
    assert_eq!(s.read_calls.load(Ordering::SeqCst), 3);
}

#[test]
fn scale_mock_device_info_is_accessible() {
    let s = MockWeightScale::new();
    let info = s.device_info();
    assert!(!info.vendor.is_empty());
    assert!(!info.model.is_empty());
}

#[test]
fn scale_mock_custom_device_info() {
    let info = DeviceInfo::new("acme", "ACME-SCALE", "usb-001");
    let s = MockWeightScale::with_info(info.clone());
    assert_eq!(s.device_info().vendor, info.vendor);
    assert_eq!(s.device_info().model, info.model);
}

#[test]
fn scale_mock_default_implements_weight_scale_trait() {
    // Verify the mock can be used as a trait object through the trait.
    fn accept_scale(_s: &dyn WeightScale) {}
    let s = MockWeightScale::new();
    accept_scale(&s);
}

// --- EDC payment terminal mock -------------------------------------------

fn usd(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "USD".parse::<kasirmu_core::Currency>().unwrap(),
    }
}

#[tokio::test]
async fn edc_mock_fails_closed_until_armed() {
    // The property that matters for a money-accepting device: an unarmed
    // mock must never look like an approved card.
    let m = MockEdcTerminal::new();
    assert!(!m.is_armed());
    assert!(matches!(m.status().await, Err(HalError::Unsupported(_))));
    assert!(matches!(
        m.authorize(usd(1000), None).await,
        Err(HalError::Unsupported(_))
    ));
    assert!(matches!(
        m.sale(usd(1000), None).await,
        Err(HalError::Unsupported(_))
    ));
    assert!(matches!(m.settle().await, Err(HalError::Unsupported(_))));
    assert!(matches!(
        m.inquiry("inv-1").await,
        Err(HalError::Unsupported(_))
    ));
    assert!(matches!(
        m.print_receipt("txn-1").await,
        Err(HalError::Unsupported(_))
    ));
}

#[tokio::test]
async fn edc_mock_approved_sale_carries_card_details() {
    let m = MockEdcTerminal::new();
    m.set_success();
    let r = m.sale(usd(1320), Some("INV-001")).await.unwrap();
    assert!(r.success);
    assert_eq!(r.transaction_id.as_deref(), Some("mock-txn-001"));
    assert_eq!(r.auth_code.as_deref(), Some("MOCKAUTH"));
    assert_eq!(r.card_scheme.as_deref(), Some("Visa"));
    assert_eq!(r.card_last4.as_deref(), Some("1111"));
}

#[tokio::test]
async fn edc_mock_settle_and_inquiry_succeed_when_armed() {
    let m = MockEdcTerminal::new();
    m.set_success();
    let settle_res = m.settle().await.unwrap();
    assert!(settle_res.success);
    assert_eq!(settle_res.batch_number.as_deref(), Some("000001"));
    assert_eq!(m.settle_calls.load(Ordering::SeqCst), 1);

    let inq_res = m.inquiry("INV-001").await.unwrap();
    assert!(inq_res.success);
    assert_eq!(inq_res.transaction_id.as_deref(), Some("mock-inq-INV-001"));
    assert_eq!(m.inquiry_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn edc_mock_sale_chains_through_authorize_and_capture() {
    let m = MockEdcTerminal::new();
    m.set_success();
    m.sale(usd(500), None).await.unwrap();
    assert_eq!(m.sale_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        m.authorize_calls.load(Ordering::SeqCst),
        1,
        "sale must go through authorize"
    );
    assert_eq!(
        m.capture_calls.load(Ordering::SeqCst),
        1,
        "sale must go through capture"
    );
}

#[tokio::test]
async fn edc_mock_disarm_returns_it_to_failing_closed() {
    let m = MockEdcTerminal::new();
    m.set_success();
    assert!(m.sale(usd(500), None).await.is_ok());
    m.set_failure();
    assert!(matches!(
        m.sale(usd(500), None).await,
        Err(HalError::Unsupported(_))
    ));
}

#[tokio::test]
async fn edc_mock_forced_status_overrides_arming() {
    // The receipt UI needs to show "terminal out of paper" independently of
    // whether a sale would succeed.
    let m = MockEdcTerminal::new();
    m.set_status(Some(TerminalStatus::PaperError));
    assert_eq!(m.status().await.unwrap(), TerminalStatus::PaperError);
    assert!(
        !m.is_armed(),
        "forcing a status must not arm the money path"
    );

    m.set_success();
    m.set_status(Some(TerminalStatus::Busy));
    assert_eq!(m.status().await.unwrap(), TerminalStatus::Busy);

    m.set_status(None);
    assert_eq!(m.status().await.unwrap(), TerminalStatus::Ready);
}

#[tokio::test]
async fn edc_mock_print_receipt_returns_raw_device_bytes() {
    let m = MockEdcTerminal::new();
    m.set_success();
    let bytes = m.print_receipt("txn-77").await.unwrap();
    assert_eq!(&bytes[..2], &[0x1B, 0x40], "should open with ESC @");
    assert!(
        String::from_utf8_lossy(&bytes).contains("txn-77"),
        "receipt should carry the transaction id"
    );
}

#[tokio::test]
async fn edc_mock_refund_and_void_report_distinct_ids() {
    let m = MockEdcTerminal::new();
    m.set_success();
    let refund = m.refund("txn-1", None).await.unwrap();
    assert_eq!(refund.transaction_id.as_deref(), Some("mock-refund-001"));
    assert_eq!(refund.card_scheme, None, "a refund has no card scheme");
    let void = m.void("txn-1").await.unwrap();
    assert_eq!(void.transaction_id.as_deref(), Some("mock-void-001"));
    assert_eq!(void.auth_code, None, "a void has no auth code");
    assert_eq!(m.refund_calls.load(Ordering::SeqCst), 1);
    assert_eq!(m.void_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn edc_mock_default_implements_edc_terminal_trait() {
    fn accept_terminal(_t: &dyn EdcTerminal) {}
    let m = MockEdcTerminal::default();
    accept_terminal(&m);
    assert_eq!(m.device_info().model, "MockEDC");
}

// --- Mock poll timing: exact boundaries on a paused clock ------------
// The empty-queue wait (min(timeout, 50 ms)) previously had no timing
// assertion at all: a halved or doubled cap passed every test. These
// walk the paused clock to 1 ms short of the boundary, prove the poll
// is still pending, then cross it.

#[tokio::test(start_paused = true)]
async fn barcode_mock_empty_poll_waits_exactly_the_capped_timeout() {
    let m = MockBarcodeScanner::new();
    let mut scanner = m.connect().await.unwrap();
    let handle = tokio::spawn(async move { scanner.poll(1_000).await });
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_millis(49)).await;
    tokio::task::yield_now().await;
    assert!(
        !handle.is_finished(),
        "1 ms short of the 50 ms cap the empty poll must still be waiting"
    );
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    assert!(
        handle.await.unwrap().unwrap().is_none(),
        "at exactly the 50 ms cap the empty poll must return None"
    );
}

#[tokio::test(start_paused = true)]
async fn barcode_mock_empty_poll_waits_exactly_a_sub_cap_timeout() {
    let m = MockBarcodeScanner::new();
    let mut scanner = m.connect().await.unwrap();
    let handle = tokio::spawn(async move { scanner.poll(30).await });
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_millis(29)).await;
    tokio::task::yield_now().await;
    assert!(
        !handle.is_finished(),
        "1 ms short of a 30 ms timeout the empty poll must still be waiting"
    );
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    assert!(handle.await.unwrap().unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn barcode_mock_poll_with_a_queued_code_does_not_wait() {
    // A queued code (and a zero timeout on an empty queue) must return
    // without consuming any of the wait: the sleep is only for an
    // empty queue with time on the clock.
    let m = MockBarcodeScanner::new();
    m.push(Barcode::new("NOW"));
    let mut scanner = m.connect().await.unwrap();
    let handle = tokio::spawn(async move {
        let first = scanner.poll(1_000).await;
        let second = scanner.poll(0).await;
        (first, second)
    });
    tokio::task::yield_now().await;
    assert!(
        handle.is_finished(),
        "queued code and zero-timeout polls must not wait"
    );
    let (first, second) = handle.await.unwrap();
    assert_eq!(first.unwrap().unwrap().code, "NOW");
    assert!(second.unwrap().is_none());
}

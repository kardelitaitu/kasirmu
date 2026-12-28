use super::*;

struct TestPrinter {
    info: DeviceInfo,
    last_body: std::sync::Mutex<Option<String>>,
}

impl TestPrinter {
    fn new() -> Self {
        Self {
            info: DeviceInfo::new("Test", "Printer", "SN001"),
            last_body: std::sync::Mutex::new(None),
        }
    }
}

#[async_trait]
impl ReceiptPrinter for TestPrinter {
    async fn print_receipt(&self, body: &str) -> Result<(), HalError> {
        *self.last_body.lock().unwrap() = Some(body.to_owned());
        Ok(())
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[tokio::test]
async fn default_print_raw_refuses_instead_of_lossy_delegating() {
    // A driver that does not override print_raw cannot send ESC/POS
    // bytes: lossy-decoding them into print_receipt strips the ESC/GS
    // command bytes (init, cut, drawer kick) and still reports success,
    // so the caller believes a cut receipt / opened drawer happened.
    // The default must fail closed, like every other stubbed HAL path.
    let p = TestPrinter::new();
    for data in [
        &b"Hello, World!"[..],
        b"\x1b@receipt\x1dV\x00",
        b"\x1bp\x00\x19\x32",
    ] {
        let err = p.print_raw(data).await.unwrap_err();
        assert!(
            matches!(err, HalError::Unsupported(_)),
            "default print_raw must refuse as Unsupported, got {err:?}"
        );
    }
    assert!(
        p.last_body.lock().unwrap().is_none(),
        "refused raw bytes must never reach print_receipt as mangled text"
    );
}

#[tokio::test]
async fn default_cut_refuses_instead_of_claiming_a_cut() {
    // A driver that does not override cut has not cut anything:
    // reporting success would let the caller believe the receipt was
    // separated when it is still attached. The default must fail
    // closed, like print_raw. Every real driver overrides cut.
    let p = TestPrinter::new();
    let err = p.cut().await.unwrap_err();
    assert!(
        matches!(err, HalError::Unsupported(_)),
        "default cut must refuse as Unsupported, got {err:?}"
    );
}

#[tokio::test]
async fn default_get_status_does_not_fabricate_ready() {
    // TestPrinter doesn't override get_status: it has no status
    // channel, so it must not claim paper Ok / ready. No real driver
    // overrides get_status today, so a fabricated Ok silently
    // disables the bridge fault check before every print.
    let p = TestPrinter::new();
    let status = p.get_status().await.unwrap();
    assert_eq!(status.paper, PaperStatus::Unknown);
    assert!(!status.is_ready());
    // Unknown is unmeasured, not a proven fault: callers warn and
    // may still attempt the print rather than refusing every job
    // from a driver with no status channel.
    assert!(!status.has_fault());
}

#[tokio::test]
async fn print_receipt_captures_body() {
    let p = TestPrinter::new();
    p.print_receipt("Test Receipt").await.unwrap();
    let body = p.last_body.lock().unwrap().take().unwrap();
    assert_eq!(body, "Test Receipt");
}

#[test]
fn device_info_returns_identity() {
    let p = TestPrinter::new();
    let info = p.device_info();
    assert_eq!(info.vendor, "Test");
    assert_eq!(info.model, "Printer");
    assert_eq!(info.serial, "SN001");
}

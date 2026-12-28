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
async fn default_cut_is_no_op() {
    let p = TestPrinter::new();
    let result = p.cut().await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn default_get_status_returns_ok() {
    // TestPrinter doesn't override get_status, so it uses the trait
    // default: paper Ok, cover closed, drawer closed.
    let p = TestPrinter::new();
    let status = p.get_status().await.unwrap();
    assert_eq!(status.paper, PaperStatus::Ok);
    assert!(!status.cover_open);
    assert!(!status.drawer_open);
    assert!(status.is_ready());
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

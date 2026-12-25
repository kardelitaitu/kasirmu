use super::*;
use crate::drivers::mock::MockCashDrawer;

#[tokio::test]
async fn default_is_open_returns_disconnected() {
    let d = MockCashDrawer::new();
    let result = d.is_open().await;
    let err = result.expect_err("default is_open must refuse, not guess");
    assert_eq!(err.kind(), crate::error::HalErrorKind::Disconnected);
}

/// A drawer that implements only the required methods, so the trait's
/// own `is_open` default is what runs — the mock re-implements the
/// same refusal itself and cannot prove the default exists.
struct MinimalDrawer;

#[async_trait::async_trait]
impl CashDrawer for MinimalDrawer {
    async fn open(&self) -> Result<(), HalError> {
        Ok(())
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("minimal", "MinimalDrawer", "0001")
    }
}

#[tokio::test]
async fn trait_default_is_open_refuses_instead_of_guessing() {
    // Most drawers cannot report state. The default must refuse with
    // Disconnected: answering Ok(false) would let a sale complete
    // against a drawer that is standing open.
    let drawer = MinimalDrawer;
    drawer.open().await.unwrap();
    assert_eq!(drawer.device_info().model, "MinimalDrawer");
    let err = drawer.is_open().await.unwrap_err();
    assert_eq!(err.kind(), crate::error::HalErrorKind::Disconnected);
}

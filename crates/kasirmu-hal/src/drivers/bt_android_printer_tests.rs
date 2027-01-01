//! Tests for the Android Bluetooth printer driver (run only on the Android
//! target — the module is `cfg(target_os = "android")`).
//!
//! Pure-logic coverage only: construction, identity, configuration. A live
//! connect/print needs real hardware and belongs to on-device verification
//! (see .agents/skills/android-apk-build/SKILL.md for the device lane).

use super::*;
use crate::drivers::escpos;
use crate::error::HalError;
use crate::traits::printer::ReceiptPrinter;

#[test]
fn new_stores_address_and_lazy_state() {
    let info = DeviceInfo::new("AndroidBt", "Test Printer", "AA:BB:CC:DD:EE:FF");
    let printer = AndroidBtReceiptPrinter::new("AA:BB:CC:DD:EE:FF", info);
    assert_eq!(printer.address(), "AA:BB:CC:DD:EE:FF");
    // Nothing was opened: the stream slot is empty until the first print.
    assert!(printer.stream.try_lock().is_ok());
}

#[test]
fn partial_cut_flag_round_trips() {
    let info = DeviceInfo::new("AndroidBt", "Test Printer", "AA:BB:CC:DD:EE:FF");
    let printer = AndroidBtReceiptPrinter::new("AA:BB:CC:DD:EE:FF", info).with_partial_cut(true);
    assert!(printer.partial_cut);
}

#[tokio::test]
async fn print_before_any_device_fails_without_panic() {
    // No JVM is captured under cargo test, so ensure_connected must resolve
    // to a plain HalError — the graceful-degradation contract.
    let info = DeviceInfo::new("AndroidBt", "Test Printer", "AA:BB:CC:DD:EE:FF");
    let printer = AndroidBtReceiptPrinter::new("AA:BB:CC:DD:EE:FF", info);
    let result = printer.print_receipt("hello").await;
    assert!(result.is_err(), "printing without a VM must fail, not hang");
}

#[test]
fn discover_all_never_panics_without_a_vm() {
    // Whatever the environment, discovery returns a list (possibly empty)
    // rather than propagating a panic.
    let _ = AndroidBtReceiptPrinter::discover_all();
}

#[tokio::test]
async fn oversized_payload_is_refused_before_any_connect() {
    // The size refusal precedes ensure_connected, so it fires even
    // with no JVM captured and leaves the stream slot empty — an
    // oversized job must not claim the Bluetooth link first.
    let info = DeviceInfo::new("AndroidBt", "Test Printer", "AA:BB:CC:DD:EE:FF");
    let printer = AndroidBtReceiptPrinter::new("AA:BB:CC:DD:EE:FF", info);
    let oversized = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES + 1];
    let result = printer.print_raw(&oversized).await;
    assert!(
        matches!(result, Err(HalError::Protocol(_))),
        "oversized payload must be a Protocol refusal, got {result:?}"
    );
    assert!(printer.stream.lock().await.is_none());
}

#[tokio::test]
async fn payload_at_exactly_the_maximum_is_not_size_refused() {
    // Exactly the maximum is allowable, so the job passes the size
    // gate and fails only at connect (no JVM under cargo test). A
    // `>=` size gate would surface as Protocol here instead.
    let info = DeviceInfo::new("AndroidBt", "Test Printer", "AA:BB:CC:DD:EE:FF");
    let printer = AndroidBtReceiptPrinter::new("AA:BB:CC:DD:EE:FF", info);
    let at_max = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES];
    let result = printer.print_raw(&at_max).await;
    assert!(
        !matches!(result, Err(HalError::Protocol(_))),
        "exactly-max payload must not be size-refused, got {result:?}"
    );
}

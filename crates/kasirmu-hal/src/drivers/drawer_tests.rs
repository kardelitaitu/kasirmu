use super::*;
use crate::drivers::mock::MockReceiptPrinter;

#[tokio::test]
async fn printer_kick_sends_kick_command() {
    let printer = Arc::new(MockReceiptPrinter::new());
    let drawer = PrinterKickCashDrawer::new_pin2(printer.clone());

    drawer.open().await.unwrap();

    let raw = printer.printed_raw.lock().unwrap();
    assert_eq!(raw.len(), 1, "should have sent one raw command");
    assert_eq!(
        raw[0],
        escpos::KICK_DRAWER_PIN2,
        "should send standard kick command"
    );
}

#[tokio::test]
async fn printer_kick_pin5_sends_pin5_command() {
    let printer = Arc::new(MockReceiptPrinter::new());
    let drawer = PrinterKickCashDrawer::new_pin5(printer.clone());

    drawer.open().await.unwrap();

    let raw = printer.printed_raw.lock().unwrap();
    assert_eq!(raw[0], escpos::KICK_DRAWER_PIN5);
}

#[tokio::test]
async fn printer_kick_device_info() {
    let printer = Arc::new(MockReceiptPrinter::with_info(DeviceInfo::new(
        "Epson", "TM-T88", "SN001",
    )));
    let drawer = PrinterKickCashDrawer::new_pin2(printer);
    let info = drawer.device_info();
    assert_eq!(info.vendor, "PrinterKick");
    assert_eq!(info.model, "TM-T88", "model is inherited from the printer");
    assert_eq!(info.serial, "SN001", "serial is inherited from the printer");
}

#[tokio::test]
async fn printer_kick_propagates_error() {
    let printer = Arc::new(MockReceiptPrinter::new());
    printer.set_next_error(HalError::Disconnected);
    let drawer = PrinterKickCashDrawer::new_pin2(printer);

    let err = drawer.open().await.unwrap_err();
    assert_eq!(err.kind(), crate::error::HalErrorKind::Disconnected);
}

#[test]
fn serial_discover_does_not_panic() {
    // No hardware expected in CI — empty vec is fine. Anything found
    // must still be a lazily-opened driver at the default baud.
    for drawer in SerialCashDrawer::discover_all() {
        assert_eq!(drawer.baud_rate, DRAWER_DEFAULT_BAUD);
        assert_eq!(drawer.device_info().vendor, "SerialDrawer");
        assert!(!drawer.port_name.is_empty());
    }
}

#[tokio::test]
async fn serial_drawer_device_info() {
    let info = DeviceInfo::new("Test", "SerialDrawer", "COM99");
    let drawer = SerialCashDrawer::new("COM99", 9600, info.clone());
    assert_eq!(drawer.device_info(), info);
}

// ── Pin selection and refusal paths ───────────────────────────────

#[tokio::test]
async fn printer_kick_invalid_pin_refuses_and_kicks_nothing() {
    // The constructor is infallible and documents 0 = pin 2, 1 = pin 5.
    // Any other value must refuse: silently falling through to pin 5
    // opens the wrong cash drawer (pin=2 is the natural physical pin
    // number a config would supply for the pin-2 drawer). No kick
    // bytes may reach the printer on refusal.
    for pin in [2u8, 5, 255] {
        let printer = Arc::new(MockReceiptPrinter::new());
        let drawer = PrinterKickCashDrawer::new(printer.clone(), pin);
        let err = drawer.open().await.unwrap_err();
        assert_eq!(
            err.kind(),
            crate::error::HalErrorKind::Unsupported,
            "pin={pin}"
        );
        assert!(
            printer.printed_raw.lock().unwrap().is_empty(),
            "pin={pin}: refusal must send no kick command"
        );
    }
}

#[tokio::test]
async fn printer_kick_pin_zero_sends_the_pin2_command() {
    let printer = Arc::new(MockReceiptPrinter::new());
    let drawer = PrinterKickCashDrawer::new(printer.clone(), 0);
    drawer.open().await.unwrap();
    let raw = printer.printed_raw.lock().unwrap();
    assert_eq!(raw[0], escpos::KICK_DRAWER_PIN2);
}

#[tokio::test]
async fn printer_kick_open_sends_exactly_one_command_per_open() {
    let printer = Arc::new(MockReceiptPrinter::new());
    let drawer = PrinterKickCashDrawer::new_pin2(printer.clone());
    drawer.open().await.unwrap();
    drawer.open().await.unwrap();
    let raw = printer.printed_raw.lock().unwrap();
    assert_eq!(raw.len(), 2, "one kick pulse per open, no more");
    assert!(raw.iter().all(|cmd| cmd == escpos::KICK_DRAWER_PIN2));
}

#[tokio::test]
async fn is_open_default_is_disconnected_for_both_drawer_drivers() {
    // Neither driver can sense drawer state; both must refuse with
    // Disconnected (the trait default) rather than guessing closed.
    let printer = Arc::new(MockReceiptPrinter::new());
    let kick = PrinterKickCashDrawer::new_pin2(printer);
    let err = kick.is_open().await.unwrap_err();
    assert_eq!(err.kind(), crate::error::HalErrorKind::Disconnected);

    let serial = SerialCashDrawer::new(
        "kasir.mu-FAKE-PORT",
        DRAWER_DEFAULT_BAUD,
        DeviceInfo::new("Test", "SerialDrawer", "FAKE"),
    );
    let err = serial.is_open().await.unwrap_err();
    assert_eq!(err.kind(), crate::error::HalErrorKind::Disconnected);
}

#[tokio::test]
async fn serial_drawer_open_to_an_absent_port_is_not_found() {
    let drawer = SerialCashDrawer::new(
        "kasir.mu-NOT-A-REAL-PORT",
        DRAWER_DEFAULT_BAUD,
        DeviceInfo::new("Test", "SerialDrawer", "ghost"),
    );
    let err = drawer.open().await.unwrap_err();
    assert_eq!(
        err.kind(),
        crate::error::HalErrorKind::NotFound,
        "a serial drawer that cannot open its port is NotFound, \
         never a transport kind belonging to another bus"
    );
}

#[test]
fn serial_drawer_stores_port_and_baud_without_opening() {
    let drawer = SerialCashDrawer::new(
        "/dev/ttyUSB1",
        19200,
        DeviceInfo::new("Test", "SerialDrawer", "COM9"),
    );
    assert_eq!(drawer.port_name, "/dev/ttyUSB1");
    assert_eq!(drawer.baud_rate, 19200);
}

#[test]
fn drawer_default_baud_is_9600() {
    assert_eq!(DRAWER_DEFAULT_BAUD, 9600);
    assert_eq!(
        DRAWER_DEFAULT_BAUD,
        crate::drivers::serial_printer::DEFAULT_BAUD
    );
}

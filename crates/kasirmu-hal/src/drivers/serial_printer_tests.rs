//! Serial receipt printer — construction, accessors, and lazy-open contract.

use super::*;
use crate::traits::printer::ReceiptPrinter;

fn info(model: &str) -> DeviceInfo {
    DeviceInfo::new("Epson", model, "SN001")
}

#[test]
fn new_stores_fields() {
    let printer = SerialReceiptPrinter::new("COM7", 9600, info("TM-m30"));
    assert_eq!(printer.port_name, "COM7");
    assert_eq!(printer.baud_rate, 9600);
    assert!(!printer.partial_cut);
}

#[test]
fn the_accessors_echo_what_the_constructor_was_given() {
    // A setup wizard must be able to show the operator which port and speed
    // a saved profile resolved to; without these the configuration is
    // write-only and unverifiable after the fact.
    let printer = SerialReceiptPrinter::new("/dev/ttyUSB0", 115200, info("TS-T88"));
    assert_eq!(printer.port_name(), "/dev/ttyUSB0");
    assert_eq!(printer.baud_rate(), 115200);
}

#[test]
fn device_info_returns_identity() {
    let info = DeviceInfo::new("Star", "SP700", "SN002");
    let printer = SerialReceiptPrinter::new("/dev/rfcomm0", 115200, info.clone());
    let returned = printer.device_info();
    assert_eq!(returned.vendor, "Star");
    assert_eq!(returned.model, "SP700");
    assert_eq!(returned.serial, "SN002");
}

#[test]
fn with_partial_cut_is_a_builder_not_a_mutation_in_place() {
    let on = SerialReceiptPrinter::new("COM1", 9600, info("x")).with_partial_cut(true);
    assert!(on.partial_cut);
    let off = SerialReceiptPrinter::new("COM1", 9600, info("x"));
    assert!(!off.partial_cut, "the default stays full-cut");
    assert!(
        !SerialReceiptPrinter::new("COM1", 9600, info("x"))
            .with_partial_cut(false)
            .partial_cut
    );
}

#[tokio::test]
async fn constructing_a_printer_never_opens_the_port() {
    // The whole fail-open premise of the bootstrap: a saved profile naming a
    // port that is gone must register fine and fail on the print, not at
    // startup. If new() ever opens, this test is where it gets caught.
    let printer = SerialReceiptPrinter::new("kasir.mu-NOT-A-REAL-PORT", 9600, info("ghost"));
    assert!(
        printer.port.lock().await.is_none(),
        "new() must not connect"
    );
}

#[tokio::test]
async fn printing_to_an_absent_port_errors_instead_of_panicking() {
    let printer = SerialReceiptPrinter::new("kasir.mu-NOT-A-REAL-PORT", 9600, info("ghost"));
    let result = printer.print_receipt("hello").await;
    let err = result.expect_err("an unreachable port must not report success");
    assert_eq!(err.kind(), crate::error::HalErrorKind::NotFound);
    assert!(
        printer.port.lock().await.is_none(),
        "a failed open must leave the driver disconnected so a retry can reopen"
    );
}

#[test]
fn default_baud_matches_the_other_serial_drivers() {
    assert_eq!(DEFAULT_BAUD, 9600);
    assert_eq!(
        DEFAULT_BAUD,
        crate::drivers::serial_display::DISPLAY_DEFAULT_BAUD
    );
}

#[tokio::test]
async fn oversized_payload_is_rejected() {
    let printer = SerialReceiptPrinter::new("COM1", 9600, info("ghost"));
    let huge_data = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES + 1];
    let res = printer.print_raw(&huge_data).await;
    let err = res.expect_err("oversized payload must be refused");
    assert_eq!(err.kind(), crate::error::HalErrorKind::Protocol);
    assert!(
        printer.port.lock().await.is_none(),
        "refusal happens before connecting: no port may be opened for it"
    );
}

// ── Write path, through an injected fake port ─────────────────────
//
// The driver opens its own real port in `ensure_connected`, so — as in
// serial_scanner_tests — these tests build the driver and swap a fake
// into the private `port` field from this child module. No hardware:
// the port name is deliberately bogus, so any test that accidentally
// reaches `open_port` fails instead of touching a real device.

use std::io;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::error::HalErrorKind;

#[derive(Default)]
struct FakeState {
    written: StdMutex<Vec<u8>>,
    write_sizes: StdMutex<Vec<usize>>,
    flushes: AtomicUsize,
    /// Zero-based `write()` call index that fails, if any.
    fail_write_on_call: Option<usize>,
    /// Panic inside write(), killing the blocking write task.
    panic_on_write: bool,
    fail_flush: bool,
    /// Cap on bytes accepted per `write()` call (partial writes).
    max_write: Option<usize>,
}

struct FakePort {
    inner: Arc<FakeState>,
}

impl FakePort {
    fn with_state(state: FakeState) -> (Self, Arc<FakeState>) {
        let inner = Arc::new(state);
        (
            Self {
                inner: inner.clone(),
            },
            inner,
        )
    }

    fn healthy() -> (Self, Arc<FakeState>) {
        Self::with_state(FakeState::default())
    }
}

/// A printer whose cached port is `fake` — already "connected".
async fn connected(fake: FakePort) -> SerialReceiptPrinter {
    let printer = SerialReceiptPrinter::new("kasir.mu-FAKE-PORT", 9600, info("fake"));
    *printer.port.lock().await = Some(Box::new(fake));
    printer
}

impl SerialPort for FakePort {
    fn name(&self) -> Option<String> {
        Some("FAKE".to_owned())
    }
    fn baud_rate(&self) -> serialport::Result<u32> {
        Ok(9600)
    }
    fn data_bits(&self) -> serialport::Result<DataBits> {
        Ok(DataBits::Eight)
    }
    fn flow_control(&self) -> serialport::Result<FlowControl> {
        Ok(FlowControl::None)
    }
    fn parity(&self) -> serialport::Result<Parity> {
        Ok(Parity::None)
    }
    fn stop_bits(&self) -> serialport::Result<StopBits> {
        Ok(StopBits::One)
    }
    fn timeout(&self) -> Duration {
        Duration::from_secs(5)
    }
    fn set_timeout(&mut self, _t: Duration) -> serialport::Result<()> {
        Ok(())
    }
    fn set_baud_rate(&mut self, _b: u32) -> serialport::Result<()> {
        Ok(())
    }
    fn set_data_bits(&mut self, _d: DataBits) -> serialport::Result<()> {
        Ok(())
    }
    fn set_flow_control(&mut self, _f: FlowControl) -> serialport::Result<()> {
        Ok(())
    }
    fn set_parity(&mut self, _p: Parity) -> serialport::Result<()> {
        Ok(())
    }
    fn set_stop_bits(&mut self, _s: StopBits) -> serialport::Result<()> {
        Ok(())
    }
    fn write_request_to_send(&mut self, _l: bool) -> serialport::Result<()> {
        Ok(())
    }
    fn write_data_terminal_ready(&mut self, _l: bool) -> serialport::Result<()> {
        Ok(())
    }
    fn read_clear_to_send(&mut self) -> serialport::Result<bool> {
        Ok(true)
    }
    fn read_data_set_ready(&mut self) -> serialport::Result<bool> {
        Ok(true)
    }
    fn read_ring_indicator(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn read_carrier_detect(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn bytes_to_read(&self) -> serialport::Result<u32> {
        Ok(0)
    }
    fn bytes_to_write(&self) -> serialport::Result<u32> {
        Ok(0)
    }
    fn clear(&self, _b: ClearBuffer) -> serialport::Result<()> {
        Ok(())
    }
    fn try_clone(&self) -> serialport::Result<Box<dyn SerialPort>> {
        Err(serialport::Error::new(
            serialport::ErrorKind::NoDevice,
            "not cloneable",
        ))
    }
    fn set_break(&self) -> serialport::Result<()> {
        Ok(())
    }
    fn clear_break(&self) -> serialport::Result<()> {
        Ok(())
    }
}

impl io::Read for FakePort {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl io::Write for FakePort {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.inner.panic_on_write {
            panic!("fake write panic");
        }
        let call = {
            let mut sizes = self.inner.write_sizes.lock().unwrap();
            let call = sizes.len();
            sizes.push(buf.len());
            call
        };
        if self.inner.fail_write_on_call == Some(call) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "fake write failure",
            ));
        }
        let n = self
            .inner
            .max_write
            .map_or(buf.len(), |cap| cap.min(buf.len()));
        self.inner
            .written
            .lock()
            .unwrap()
            .extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flushes.fetch_add(1, Ordering::SeqCst);
        if self.inner.fail_flush {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "fake flush failure",
            ));
        }
        Ok(())
    }
}

#[tokio::test]
async fn fake_port_print_raw_writes_exact_bytes_and_flushes_once() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;

    printer.print_raw(b"\x1b@hello\n").await.unwrap();

    assert_eq!(*state.written.lock().unwrap(), b"\x1b@hello\n");
    assert_eq!(state.flushes.load(Ordering::SeqCst), 1);
    assert!(
        printer.port.lock().await.is_some(),
        "a healthy port stays cached for the next receipt"
    );
}

#[tokio::test]
async fn fake_port_print_raw_chunks_at_the_default_chunk_size() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;
    let data = vec![b'x'; escpos::DEFAULT_PRINT_CHUNK_SIZE + 10];

    printer.print_raw(&data).await.unwrap();

    assert_eq!(
        *state.write_sizes.lock().unwrap(),
        vec![escpos::DEFAULT_PRINT_CHUNK_SIZE, 10],
        "payloads stream in bounded chunks, not one giant write"
    );
    assert_eq!(state.written.lock().unwrap().len(), data.len());
}

#[tokio::test]
async fn fake_port_partial_writes_still_deliver_every_byte() {
    let (fake, state) = FakePort::with_state(FakeState {
        max_write: Some(3),
        ..FakeState::default()
    });
    let printer = connected(fake).await;

    printer.print_raw(b"0123456789").await.unwrap();

    assert_eq!(*state.written.lock().unwrap(), b"0123456789");
    assert!(
        state.write_sizes.lock().unwrap().len() > 1,
        "a short write must be retried, not treated as delivered"
    );
}

#[tokio::test]
async fn fake_port_print_receipt_writes_the_formatted_receipt() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;

    printer.print_receipt("line one\nline two").await.unwrap();

    let written = state.written.lock().unwrap().clone();
    assert!(
        written.starts_with(escpos::ESC_INIT),
        "receipts start with the ESC/POS init sequence"
    );
    assert_eq!(written, escpos::format_receipt("line one\nline two"));
}

#[tokio::test]
async fn fake_port_cut_writes_full_then_partial_command() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;
    printer.cut().await.unwrap();
    assert_eq!(*state.written.lock().unwrap(), escpos::CUT_FULL);

    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await.with_partial_cut(true);
    printer.cut().await.unwrap();
    assert_eq!(*state.written.lock().unwrap(), escpos::CUT_PARTIAL);
}

#[tokio::test]
async fn fake_port_write_error_is_io_and_drops_the_cached_port() {
    let (fake, _state) = FakePort::with_state(FakeState {
        fail_write_on_call: Some(0),
        ..FakeState::default()
    });
    let printer = connected(fake).await;

    let err = printer.print_raw(b"hello").await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Io);
    assert!(
        printer.port.lock().await.is_none(),
        "a failed write must drop the port so the next print reopens \
         instead of writing into a dead handle forever"
    );
}

#[tokio::test]
async fn fake_port_second_chunk_error_keeps_first_chunk_and_drops_port() {
    let (fake, state) = FakePort::with_state(FakeState {
        fail_write_on_call: Some(1),
        ..FakeState::default()
    });
    let printer = connected(fake).await;
    let data = vec![b'y'; escpos::DEFAULT_PRINT_CHUNK_SIZE + 5];

    let err = printer.print_raw(&data).await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Io);
    assert_eq!(
        state.written.lock().unwrap().len(),
        escpos::DEFAULT_PRINT_CHUNK_SIZE,
        "the first chunk really reached the printer; the error must not \
         pretend the whole job was refused"
    );
    assert_eq!(
        state.flushes.load(Ordering::SeqCst),
        0,
        "no flush after a failed chunk"
    );
    assert!(printer.port.lock().await.is_none());
}

#[tokio::test]
async fn fake_port_flush_error_is_io_and_drops_the_cached_port() {
    let (fake, state) = FakePort::with_state(FakeState {
        fail_flush: true,
        ..FakeState::default()
    });
    let printer = connected(fake).await;

    let err = printer.print_raw(b"hello").await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Io);
    assert_eq!(*state.written.lock().unwrap(), b"hello");
    assert!(
        printer.port.lock().await.is_none(),
        "bytes that cannot be flushed are not delivered; drop the port"
    );
}

#[tokio::test]
async fn write_to_port_without_a_connection_is_not_found() {
    let printer = SerialReceiptPrinter::new("kasir.mu-FAKE-PORT", 9600, info("fake"));
    let err = printer.write_to_port(b"hello").await.unwrap_err();
    assert_eq!(err.kind(), HalErrorKind::NotFound);
}

#[tokio::test]
async fn write_to_port_oversized_is_protocol_and_writes_nothing() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;
    let huge = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES + 1];

    let err = printer.write_to_port(&huge).await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Protocol);
    assert!(state.written.lock().unwrap().is_empty());
    assert!(
        printer.port.lock().await.is_some(),
        "a refused payload is not a transport failure: keep the port"
    );
}

#[tokio::test]
async fn ensure_connected_reuses_the_cached_port_without_reopening() {
    // The port name is bogus, so Ok here can only mean the cached fake
    // was reused — reopening would fail with NotFound.
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;

    printer.ensure_connected().await.unwrap();
    printer.print_raw(b"again").await.unwrap();

    assert_eq!(*state.written.lock().unwrap(), b"again");
}

#[tokio::test]
async fn fake_port_empty_payload_flushes_and_succeeds() {
    let (fake, state) = FakePort::healthy();
    let printer = connected(fake).await;

    printer.print_raw(&[]).await.unwrap();

    assert!(state.written.lock().unwrap().is_empty());
    assert_eq!(state.flushes.load(Ordering::SeqCst), 1);
    assert!(printer.port.lock().await.is_some());
}

#[tokio::test]
async fn fake_port_write_panic_is_io_and_drops_the_cached_port() {
    // A panicking write kills the spawn_blocking task: the join error
    // is a serial transport failure (Io, as the serial drawer already
    // reports its join errors), not a Protocol malformation, and the
    // port is in an unknown state so it must be dropped for reopen.
    let (fake, _state) = FakePort::with_state(FakeState {
        panic_on_write: true,
        ..FakeState::default()
    });
    let printer = connected(fake).await;

    let err = printer.print_raw(b"hello").await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Io);
    assert!(
        printer.port.lock().await.is_none(),
        "a panicked write leaves the port state unknown: drop it"
    );
}

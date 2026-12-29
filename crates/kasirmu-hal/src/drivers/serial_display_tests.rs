use super::*;

#[test]
fn write_line_pads_to_20_cols() {
    let cmd = write_line("HELLO");
    // 2-byte CMD_WRITE + 20 chars + CR
    assert_eq!(cmd.len(), 2 + 20 + 1);
    assert!(cmd.starts_with(&[0x1B, b'D']));
    assert_eq!(&cmd[2..7], b"HELLO");
    assert_eq!(cmd[2 + 20], b'\r');
    // The padding should be spaces.
    for &b in &cmd[7..2 + 20] {
        assert_eq!(b, b' ', "remaining chars should be spaces");
    }
}

#[test]
fn write_line_truncates_long_text() {
    let long = "A".repeat(30);
    let cmd = write_line(&long);
    assert_eq!(cmd.len(), 2 + 20 + 1);
    assert_eq!(&cmd[2..2 + 20], b"A".repeat(20).as_slice());
}

#[test]
fn discover_does_not_panic() {
    // Whatever the host happens to expose, every discovered display must
    // be a lazily-opened driver at the CD5220 default baud — discovery
    // itself must never open a port.
    for display in SerialCustomerDisplay::discover_all() {
        assert_eq!(display.baud_rate, DISPLAY_DEFAULT_BAUD);
        assert_eq!(display.device_info().vendor, "SerialDisplay");
        assert!(!display.port_name.is_empty());
        assert!(display.port.blocking_lock().is_none());
    }
}

#[test]
fn new_stores_the_configured_port_and_baud() {
    // The configured baud must reach the driver: a display configured
    // at 19200 driven at the 9600 default shows garbage or nothing,
    // and the registry once hardcoded exactly that. Pin the stored
    // fields, not just the device info.
    let d = SerialCustomerDisplay::new(
        "COM9",
        19200,
        DeviceInfo::new("Test", "PoleDisplay", "COM9"),
    );
    assert_eq!(d.port_name, "COM9");
    assert_eq!(d.baud_rate, 19200);
    assert!(d.port.blocking_lock().is_none(), "new() opens nothing");
}

#[test]
fn discovered_ports_map_to_lazy_displays_at_the_default_baud() {
    // Discovery mapping, pinned without hardware: order preserved,
    // model is the port description, serial is the port name (the
    // two are easy to swap and the wizard would show the wrong
    // identity), baud is the CD5220 default, and no port is opened.
    let probed = Ok(vec![
        crate::transport::serial::SerialPortInfo {
            port_name: "/dev/ttyUSB0".into(),
            description: "FTDI adapter".into(),
            vid: Some(0x0403),
            pid: Some(0x6001),
        },
        crate::transport::serial::SerialPortInfo {
            port_name: "COM4".into(),
            description: "CH340 adapter".into(),
            vid: Some(0x1A86),
            pid: Some(0x7523),
        },
    ]);
    let displays = SerialCustomerDisplay::from_probe(probed);
    assert_eq!(displays.len(), 2);
    assert_eq!(displays[0].port_name, "/dev/ttyUSB0");
    assert_eq!(displays[0].baud_rate, 9600);
    assert_eq!(displays[0].device_info().vendor, "SerialDisplay");
    assert_eq!(displays[0].device_info().model, "FTDI adapter");
    assert_eq!(displays[0].device_info().serial, "/dev/ttyUSB0");
    assert!(displays[0].port.blocking_lock().is_none());
    assert_eq!(displays[1].port_name, "COM4");
    assert_eq!(displays[1].device_info().model, "CH340 adapter");
    assert_eq!(displays[1].device_info().serial, "COM4");
}

#[test]
fn a_failed_discovery_probe_is_empty_not_a_panic() {
    // Discovery runs in the setup wizard alongside every other
    // driver: a failed enumeration means "no displays found", not a
    // crash that takes the wizard down with it.
    let displays = SerialCustomerDisplay::from_probe(Err(HalError::Io(std::io::Error::other(
        "enumeration failed",
    ))));
    assert!(displays.is_empty());
    assert!(SerialCustomerDisplay::from_probe(Ok(Vec::new())).is_empty());
}

#[test]
fn device_info_roundtrip() {
    let info = DeviceInfo::new("Test", "PoleDisplay", "COM5");
    let d = SerialCustomerDisplay::new("COM5", 9600, info.clone());
    assert_eq!(d.device_info(), info);
}

#[tokio::test]
async fn set_brightness_returns_not_supported() {
    // CD5220 displays have no software brightness: that is Unsupported,
    // not a Protocol failure. HalErrorKind is what the UI branches on,
    // so reporting a malformed-packet kind for an unimplemented knob
    // misroutes the one machine-readable signal.
    let info = DeviceInfo::new("Test", "PoleDisplay", "COM6");
    let d = SerialCustomerDisplay::new("COM6", 9600, info);
    for level in [0.0, 0.5, 1.0, f32::NAN] {
        let err = d.set_brightness(level).await.unwrap_err();
        assert_eq!(
            err.kind(),
            crate::error::HalErrorKind::Unsupported,
            "level {level}"
        );
    }
}

// ── Write path, through an injected fake port ─────────────────────
//
// Same seam as serial_scanner_tests / serial_printer_tests: build the
// driver, swap a fake into the private `port` field. The port name is
// bogus, so reaching the real `open_port` fails loudly instead of
// touching hardware.

use std::io;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::error::HalErrorKind;

#[derive(Default)]
struct FakeState {
    written: StdMutex<Vec<u8>>,
    writes: AtomicUsize,
    /// Zero-based `write()` call index that fails, if any.
    fail_write_on_call: Option<usize>,
    /// Panic inside write(), killing the blocking write task.
    panic_on_write: bool,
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

async fn connected(fake: FakePort) -> SerialCustomerDisplay {
    let display = SerialCustomerDisplay::new(
        "kasir.mu-FAKE-PORT",
        DISPLAY_DEFAULT_BAUD,
        DeviceInfo::new("Test", "PoleDisplay", "FAKE"),
    );
    *display.port.lock().await = Some(Box::new(fake));
    display
}

impl SerialPort for FakePort {
    fn name(&self) -> Option<String> {
        Some("FAKE".to_owned())
    }
    fn baud_rate(&self) -> serialport::Result<u32> {
        Ok(DISPLAY_DEFAULT_BAUD)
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
        Duration::from_millis(500)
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
        let call = self.inner.writes.fetch_add(1, Ordering::SeqCst);
        if self.inner.fail_write_on_call == Some(call) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "fake write failure",
            ));
        }
        self.inner.written.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn content(line1: &str, line2: &str) -> DisplayContent {
    DisplayContent {
        line1: line1.to_owned(),
        line2: line2.to_owned(),
    }
}

#[tokio::test]
async fn fake_port_show_writes_clear_then_both_padded_lines() {
    let (fake, state) = FakePort::healthy();
    let display = connected(fake).await;

    display.show(&content("TOTAL", "Rp 50.000")).await.unwrap();

    let expected = format!("\x1bQ\x1bD{:<20}\r\x1bD{:<20}\r", "TOTAL", "Rp 50.000");
    assert_eq!(*state.written.lock().unwrap(), expected.as_bytes());
    assert!(
        display.port.lock().await.is_some(),
        "a healthy port stays cached"
    );
}

#[tokio::test]
async fn fake_port_clear_writes_only_the_clear_command() {
    let (fake, state) = FakePort::healthy();
    let display = connected(fake).await;

    display.clear().await.unwrap();

    assert_eq!(*state.written.lock().unwrap(), CMD_CLEAR);
    assert!(display.port.lock().await.is_some());
}

#[tokio::test]
async fn show_and_clear_without_a_connection_are_not_found() {
    let display = SerialCustomerDisplay::new(
        "kasir.mu-FAKE-PORT",
        DISPLAY_DEFAULT_BAUD,
        DeviceInfo::new("Test", "PoleDisplay", "FAKE"),
    );
    let err = display.show(&content("a", "b")).await.unwrap_err();
    assert_eq!(err.kind(), HalErrorKind::NotFound);
    let err = display.clear().await.unwrap_err();
    assert_eq!(err.kind(), HalErrorKind::NotFound);
}

#[tokio::test]
async fn fake_port_show_write_error_is_io_and_drops_the_cached_port() {
    // Whichever of the three writes fails (clear, line 1, line 2), the
    // cached handle is dead: keeping it means every later show writes
    // into the same broken port and connect() keeps handing the corpse
    // back as if it were live. The serial printer already drops its
    // port on write error; the display must do the same.
    for fail_on in 0..3 {
        let (fake, _state) = FakePort::with_state(FakeState {
            fail_write_on_call: Some(fail_on),
            ..FakeState::default()
        });
        let display = connected(fake).await;

        let err = display.show(&content("a", "b")).await.unwrap_err();

        assert_eq!(err.kind(), HalErrorKind::Io, "fail_on={fail_on}");
        assert!(
            display.port.lock().await.is_none(),
            "fail_on={fail_on}: a failed show must drop the cached port"
        );
    }
}

#[tokio::test]
async fn fake_port_clear_write_error_is_io_and_drops_the_cached_port() {
    let (fake, _state) = FakePort::with_state(FakeState {
        fail_write_on_call: Some(0),
        ..FakeState::default()
    });
    let display = connected(fake).await;

    let err = display.clear().await.unwrap_err();

    assert_eq!(err.kind(), HalErrorKind::Io);
    assert!(
        display.port.lock().await.is_none(),
        "a failed clear must drop the cached port"
    );
}

#[tokio::test]
async fn after_a_show_write_error_connect_retries_the_open() {
    // The user-visible consequence of keeping a dead cached port:
    // connect() short-circuits on `guard.is_some()` and returns the
    // dead handle as a successful connection. After the drop, connect
    // must really try to reopen — and fail here, because the port name
    // is bogus.
    let (fake, _state) = FakePort::with_state(FakeState {
        fail_write_on_call: Some(0),
        ..FakeState::default()
    });
    let display = connected(fake).await;
    display.show(&content("a", "b")).await.unwrap_err();

    let err = display
        .connect()
        .await
        .err()
        .expect("reopening a bogus port must fail, not return the dead handle");
    assert_eq!(err.kind(), HalErrorKind::NotFound);
    assert!(display.port.lock().await.is_none());
}

#[tokio::test]
async fn connect_with_a_cached_port_returns_a_clone_sharing_it() {
    // Bogus port name: Ok can only mean the cached fake was reused.
    let (fake, state) = FakePort::healthy();
    let display = connected(fake).await;

    let boxed = display.connect().await.unwrap();
    assert_eq!(boxed.device_info(), display.device_info());
    boxed.show(&content("hi", "there")).await.unwrap();

    assert!(
        state.written.lock().unwrap().starts_with(CMD_CLEAR),
        "the clone writes through the same cached port"
    );
}

#[tokio::test]
async fn connect_to_an_absent_port_is_not_found_and_stays_disconnected() {
    let display = SerialCustomerDisplay::new(
        "kasir.mu-NOT-A-REAL-PORT",
        DISPLAY_DEFAULT_BAUD,
        DeviceInfo::new("Test", "PoleDisplay", "ghost"),
    );
    let err = display
        .connect()
        .await
        .err()
        .expect("an absent port must not connect");
    assert_eq!(err.kind(), HalErrorKind::NotFound);
    assert!(
        display.port.lock().await.is_none(),
        "a failed connect leaves the driver disconnected for a retry"
    );
}

// ── write_line framing ────────────────────────────────────────────

#[test]
fn write_line_replaces_control_characters_with_spaces() {
    // Display text comes from cart/product strings. A raw ESC in it is
    // a command injection into the pole display (ESC Q clears, ESC D
    // repositions), and a raw CR terminates the line early, shifting
    // line 2 into line 1's place. Control characters must never reach
    // the device; replacing (not stripping) keeps column alignment.
    let cmd = write_line("A\x1bQ\r\nB\tC\u{0}D\u{7f}");
    // A, ESC, Q, CR, LF, B, TAB, C, NUL, D, DEL -> every control
    // character becomes one space, then space-padding to 20 columns.
    assert_eq!(
        &cmd[2..2 + DISPLAY_COLS],
        format!("{:<20}", "A Q  B C D").as_bytes()
    );
    assert!(
        !cmd[2..].contains(&0x1B),
        "no ESC may survive into the text payload"
    );
    assert!(
        !cmd[..cmd.len() - 1].contains(&b'\r'),
        "the only CR is the line terminator"
    );
}

#[test]
fn write_line_replaces_c1_control_characters_too() {
    // U+0085 (NEL) and U+009B (CSI) are control characters outside
    // ASCII: an ASCII-only check would send their UTF-8 bytes raw,
    // and 0x9B is a command introducer to a display that decodes
    // single-byte text. They take the same space replacement.
    let cmd = write_line("A\u{85}B\u{9b}C");
    assert_eq!(
        &cmd[2..2 + DISPLAY_COLS],
        format!("{:<20}", "A B C").as_bytes()
    );
    assert!(
        !cmd[2..].contains(&0x9B),
        "no CSI byte may survive into the text payload"
    );
}

#[test]
fn write_line_control_char_in_the_last_column_stays_a_space() {
    let line = format!("{}\x1bQQ", "A".repeat(DISPLAY_COLS - 1));
    let cmd = write_line(&line);
    assert_eq!(cmd.len(), 2 + DISPLAY_COLS + 1);
    assert_eq!(cmd[2 + DISPLAY_COLS - 1], b' ');
    assert!(!cmd[2..].contains(&0x1B));
}

#[test]
fn write_line_pads_by_characters_not_bytes() {
    // Two 2-byte characters still occupy two columns: 18 spaces pad.
    let cmd = write_line("éé");
    assert_eq!(cmd.len(), 2 + 4 + 18 + 1);
    assert!(cmd[2 + 4..2 + 4 + 18].iter().all(|&b| b == b' '));
    assert_eq!(cmd[cmd.len() - 1], b'\r');
}

#[test]
fn write_line_empty_is_all_spaces() {
    let cmd = write_line("");
    assert_eq!(
        &cmd[2..2 + DISPLAY_COLS],
        b" ".repeat(DISPLAY_COLS).as_slice()
    );
}

#[tokio::test]
async fn fake_port_write_panic_is_io_and_drops_the_cached_port() {
    // A panicking write kills the spawn_blocking task. The join error
    // must report Io — a serial display is not Bluetooth (the serial
    // drawer already fixed exactly this misrouting) — and the port,
    // whose state is now unknown, must be dropped for reopen.
    let (fake, _state) = FakePort::with_state(FakeState {
        panic_on_write: true,
        ..FakeState::default()
    });
    let display = connected(fake).await;
    let err = display.show(&content("a", "b")).await.unwrap_err();
    assert_eq!(err.kind(), HalErrorKind::Io);
    assert!(display.port.lock().await.is_none());

    let (fake, _state) = FakePort::with_state(FakeState {
        panic_on_write: true,
        ..FakeState::default()
    });
    let display = connected(fake).await;
    let err = display.clear().await.unwrap_err();
    assert_eq!(err.kind(), HalErrorKind::Io);
    assert!(display.port.lock().await.is_none());
}

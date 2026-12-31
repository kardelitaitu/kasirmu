use super::*;

use std::collections::VecDeque;
use std::io::{Error, ErrorKind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::io;

/// What the next `read()` of a [`ScriptedPort`] should do.
enum Step {
    /// Hand back these bytes.
    Bytes(Vec<u8>),
    /// Return `Ok(0)` — would-block / EOF.
    WouldBlock,
    /// Return an `Err` — a dead port.
    Fail,
}

/// A `serialport::SerialPort` mock that replays scripted `read()` results.
///
/// When the script is exhausted the port returns `Ok(0)`, which is what a
/// real port does once its read timeout expires; a `WouldBlock` step does the
/// same but SLEEPS 5 ms first, like a port blocking until its timeout —
/// unless the port was given a fake clock ([`ScriptedPort::advancing_clock`]),
/// in which case a would-block advances that clock by the step instead of
/// sleeping, so a deadline test measures the loop, not the scheduler.
/// `reads` counts `read()` calls and `requested` records the buffer size
/// each call offered, so a test can prove the loop now offers 64 bytes
/// rather than 1.
struct ScriptedPort {
    inner: Arc<PortState>,
}

#[derive(Default)]
struct PortState {
    script: StdMutex<VecDeque<Step>>,
    reads: AtomicUsize,
    requested: StdMutex<Vec<usize>>,
    /// Fake clock a would-block read advances instead of sleeping.
    clock: StdMutex<Option<(Arc<StdMutex<std::time::Instant>>, Duration)>>,
}

impl ScriptedPort {
    fn new(steps: Vec<Step>) -> Self {
        let state = PortState::default();
        *state.script.lock().unwrap() = steps.into();
        Self {
            inner: Arc::new(state),
        }
    }

    /// A second handle onto the same script, so a test can inspect the port
    /// after the driver has taken ownership of the original.
    fn probe(&self) -> ScriptedPort {
        ScriptedPort {
            inner: self.inner.clone(),
        }
    }

    /// Make each would-block read advance `clock` by `step` rather than
    /// sleep: pair with `BarcodeReader::next_barcode_with_clock` reading
    /// the same clock, and the poll deadline becomes exact arithmetic.
    fn advancing_clock(self, clock: Arc<StdMutex<std::time::Instant>>, step: Duration) -> Self {
        *self.inner.clock.lock().unwrap() = Some((clock, step));
        self
    }

    fn read_count(&self) -> usize {
        self.inner.reads.load(Ordering::SeqCst)
    }

    fn requested_sizes(&self) -> Vec<usize> {
        self.inner.requested.lock().unwrap().clone()
    }
}

impl SerialPort for ScriptedPort {
    fn name(&self) -> Option<String> {
        Some("mock".to_owned())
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
        Duration::from_millis(500)
    }

    fn set_timeout(&mut self, _timeout: Duration) -> serialport::Result<()> {
        Ok(())
    }

    fn set_baud_rate(&mut self, _baud_rate: u32) -> serialport::Result<()> {
        Ok(())
    }

    fn set_data_bits(&mut self, _data_bits: DataBits) -> serialport::Result<()> {
        Ok(())
    }

    fn set_flow_control(&mut self, _flow_control: FlowControl) -> serialport::Result<()> {
        Ok(())
    }

    fn set_parity(&mut self, _parity: Parity) -> serialport::Result<()> {
        Ok(())
    }

    fn set_stop_bits(&mut self, _stop_bits: StopBits) -> serialport::Result<()> {
        Ok(())
    }

    fn write_request_to_send(&mut self, _level: bool) -> serialport::Result<()> {
        Ok(())
    }

    fn write_data_terminal_ready(&mut self, _level: bool) -> serialport::Result<()> {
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

    fn clear(&self, _buffer_to_clear: ClearBuffer) -> serialport::Result<()> {
        Ok(())
    }

    fn try_clone(&self) -> serialport::Result<Box<dyn SerialPort>> {
        Ok(Box::new(self.probe()))
    }

    fn set_break(&self) -> serialport::Result<()> {
        Ok(())
    }

    fn clear_break(&self) -> serialport::Result<()> {
        Ok(())
    }
}

// serialport 4.x requires `SerialPort: io::Read + io::Write`; the read side
// lives here so the script stays one queue.
impl io::Read for ScriptedPort {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.requested.lock().unwrap().push(buf.len());
        match self.inner.script.lock().unwrap().pop_front() {
            Some(Step::Bytes(bytes)) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(n)
            }
            Some(Step::WouldBlock) => {
                // Clone the clock handle out first: the script lock is
                // held for the whole match, and the clock lock must not
                // nest inside it any longer than the clone takes.
                let clock = self.inner.clock.lock().unwrap().clone();
                match clock {
                    Some((clock, step)) => *clock.lock().unwrap() += step,
                    None => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
                Ok(0)
            }
            None => Ok(0),
            Some(Step::Fail) => Err(Error::new(ErrorKind::BrokenPipe, "port died")),
        }
    }
}

impl io::Write for ScriptedPort {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bytes(s: &str) -> Step {
    Step::Bytes(s.as_bytes().to_vec())
}

// ── The win: one read for a whole barcode ────────────────────────

#[test]
fn chunked_read_uses_one_syscall_for_a_short_barcode() {
    let mut port = ScriptedPort::new(vec![bytes("4006381333931\r")]);
    let mut reader = BarcodeReader::new();

    let code = reader
        .next_barcode(&mut port, 100)
        .expect("poll ok")
        .expect("a barcode");

    assert_eq!(code.code, "4006381333931");
    // 13 characters + CR used to be 14 blocking read() calls of one byte.
    assert_eq!(
        port.read_count(),
        1,
        "one read() should fetch the whole code"
    );
    assert!(
        port.requested_sizes()[0] >= READ_CHUNK,
        "the loop must offer a chunk, not one byte"
    );
}

#[test]
fn read_chunk_is_64_bytes() {
    assert_eq!(READ_CHUNK, 64);
}

// ── Terminator handling ─────────────────────────────────────────

#[test]
fn cr_terminates_a_barcode() {
    let mut port = ScriptedPort::new(vec![bytes("ABC\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
}

#[test]
fn lf_terminates_a_barcode() {
    let mut port = ScriptedPort::new(vec![bytes("ABC\n")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
}

#[test]
fn crlf_suffix_yields_the_code_once() {
    let mut port = ScriptedPort::new(vec![bytes("XYZ\r\n"), Step::WouldBlock]);
    let mut reader = BarcodeReader::new();

    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "XYZ"
    );
    // The LF of the CRLF pair must not become an empty second barcode.
    assert!(reader.next_barcode(&mut port, 1).unwrap().is_none());
}

#[test]
fn leading_terminator_is_skipped() {
    let mut port = ScriptedPort::new(vec![bytes("\n\rABC\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
}

#[test]
fn surrounding_whitespace_is_trimmed_like_before() {
    let mut port = ScriptedPort::new(vec![bytes("  ABC  \r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
}

// ── The case that matters: the terminator arrives in a second read ──

#[test]
fn barcode_split_across_two_reads_keeps_every_character() {
    // The device sent "ABCDE" then, a poll-timeout later, "FGHIJ\r".
    let mut port = ScriptedPort::new(vec![bytes("ABCDE"), Step::WouldBlock, bytes("FGHIJ\r")]);
    let mut reader = BarcodeReader::new();

    let code = reader
        .next_barcode(&mut port, 100)
        .expect("poll ok")
        .expect("a barcode");

    assert_eq!(
        code.code, "ABCDEFGHIJ",
        "a barcode split across two reads must not lose or duplicate characters"
    );
    assert_eq!(port.read_count(), 3, "one read per scripted chunk");
}

#[test]
fn barcode_split_at_every_offset_is_reassembled() {
    let full = "4006381333931\r";
    for split in 1..full.len() {
        let (head, tail) = full.split_at(split);
        let mut port = ScriptedPort::new(vec![bytes(head), bytes(tail)]);
        let mut reader = BarcodeReader::new();
        let code = reader
            .next_barcode(&mut port, 100)
            .unwrap()
            .unwrap_or_else(|| panic!("split at {split} lost the barcode"));
        assert_eq!(code.code, "4006381333931", "split at {split}");
    }
}

// ── The remainder is RETAINED, not discarded ────────────────────

#[test]
fn bytes_after_the_terminator_are_retained_for_the_next_poll() {
    // Two barcodes arrived in ONE read: the second must not be swallowed.
    let mut port = ScriptedPort::new(vec![bytes("FIRST\rSECOND\r")]);
    let mut reader = BarcodeReader::new();

    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "FIRST"
    );
    let reads_before = port.read_count();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "SECOND"
    );
    assert_eq!(
        port.read_count(),
        reads_before,
        "the remainder is served without touching the port"
    );
}

#[test]
fn retained_partial_remainder_is_completed_by_the_next_read() {
    let mut port = ScriptedPort::new(vec![bytes("ONE\rPART"), Step::WouldBlock, bytes("IAL\r")]);
    let mut reader = BarcodeReader::new();

    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ONE"
    );
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "PARTIAL"
    );
}

#[test]
fn three_codes_arriving_together_come_out_in_order() {
    let mut port = ScriptedPort::new(vec![bytes("A1\rB2\rC3\r")]);
    let mut reader = BarcodeReader::new();
    for expected in ["A1", "B2", "C3"] {
        assert_eq!(
            reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
            expected
        );
    }
}

// ── n == 0 and read errors ──────────────────────────────────────

#[test]
fn would_block_with_nothing_buffered_yields_none() {
    let mut port = ScriptedPort::new(vec![Step::WouldBlock]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 100).unwrap().is_none());
}

#[test]
fn read_error_with_partial_data_returns_the_prefix() {
    // Pre-existing fail-soft shape: a dead port hands over what it read.
    let mut port = ScriptedPort::new(vec![bytes("PART"), Step::Fail]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "PART"
    );
}

#[test]
fn read_error_with_nothing_buffered_yields_none() {
    let mut port = ScriptedPort::new(vec![Step::Fail]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 100).unwrap().is_none());
}

#[test]
fn timeout_with_partial_data_returns_the_prefix_and_clears_it() {
    // One read offers the part, then the port blocks until the poll's own
    // deadline expires with no terminator in sight.
    let mut port = ScriptedPort::new(vec![bytes("HALF"), Step::WouldBlock]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "HALF"
    );
    // The prefix is handed over exactly once.
    assert!(reader.next_barcode(&mut port, 1).unwrap().is_none());
}

#[test]
fn a_zero_length_read_does_not_end_the_poll_while_a_code_is_pending() {
    // The property behind the split-barcode test, stated directly: a would-block
    // between two bites of ONE code must not hand back the first bite.
    let mut port = ScriptedPort::new(vec![bytes("4006"), Step::WouldBlock, bytes("381333931\r")]);
    let mut reader = BarcodeReader::new();
    let code = reader.next_barcode(&mut port, 200).unwrap().unwrap();
    assert_eq!(code.code, "4006381333931");
    assert_eq!(port.read_count(), 3);
}

#[test]
fn eof_never_blocks_a_poll_that_has_nothing_buffered() {
    // The counterpart: with nothing accumulated, an n == 0 must end the poll
    // immediately instead of spinning until the deadline.
    let mut port = ScriptedPort::new(Vec::new());
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 5_000).unwrap().is_none());
    // Exactly one read: the old elapsed<1s slack let a spin-to-deadline
    // loop (thousands of reads over 5 s, or any deadline mutant under
    // the slack) pass unnoticed.
    assert_eq!(
        port.read_count(),
        1,
        "an empty, answered read must end the poll, not spin to the deadline"
    );
}

// ── Buffer cap ──────────────────────────────────────────────────

#[test]
fn buffer_cap_refuses_the_oversize_frame_and_leaves_no_residue() {
    // Was: the cap handed over "12345" and stranded "67890" as a second
    // code. Reject-not-split: the whole 10-byte frame is refused and
    // only the genuine code behind it is served.
    let mut port = ScriptedPort::new(vec![
        Step::Bytes(b"12345".to_vec()),
        Step::WouldBlock,
        Step::Bytes(b"67890\rNEXT\r".to_vec()),
    ]);
    let mut reader = BarcodeReader::new();

    let code = reader
        .next_barcode_capped(&mut port, 100, 5)
        .unwrap()
        .unwrap();
    assert_eq!(code.code, "NEXT");
    assert_eq!(
        reader.buffered_bytes(),
        0,
        "cap must not leave a hidden remainder"
    );
}

#[test]
fn cap_is_never_exceeded_by_a_single_huge_read() {
    // One huge frame in a single read: refused whole, not truncated
    // to its first cap-many bytes.
    let mut port = ScriptedPort::new(vec![Step::Bytes(b"AAAAABBBBBCCCCC\r".to_vec())]);
    let mut reader = BarcodeReader::new();

    assert!(
        reader
            .next_barcode_capped(&mut port, 100, 5)
            .unwrap()
            .is_none()
    );
    assert_eq!(reader.buffered_bytes(), 0);
}

#[test]
fn default_cap_matches_the_public_constant() {
    assert_eq!(MAX_BARCODE_LEN, 1024);
}

// ── Timeout semantics ───────────────────────────────────────────

#[test]
fn poll_does_not_block_past_its_timeout() {
    // A silent port: the first would-block ends an empty poll at once.
    // The old elapsed<2s assertion against a 50 ms timeout could not
    // see a halved, doubled, or spin-to-deadline loop; the read count
    // pins the behaviour exactly.
    let mut port = ScriptedPort::new(vec![Step::WouldBlock]);
    let mut reader = BarcodeReader::new();
    let out = reader.next_barcode(&mut port, 50).unwrap();
    assert!(out.is_none());
    assert_eq!(
        port.read_count(),
        1,
        "a silent port must end the empty poll on the first would-block"
    );
}

#[test]
fn partial_code_poll_honours_the_deadline_not_half_or_double() {
    // Exact, not a range. The old form slept 5 ms per would-block and
    // accepted 23..=44 reads for a 200 ms deadline: a deadline shrunk
    // to 150 ms (three quarters) still landed inside that range and
    // passed, and under heavy load sleep overshoot could push the
    // true deadline below 23 and flake. Now the port advances a fake
    // clock 5 ms per would-block and the reader reads that same
    // clock, so the count is arithmetic: 1 read for the partial code,
    // then would-blocks starting at t=0,5,...,195 ms — 40 of them —
    // and the loop stops at t=200 ms exactly. Any deadline other
    // than 200 ms changes the count.
    let start = std::time::Instant::now();
    let clock = Arc::new(StdMutex::new(start));
    let mut steps = vec![bytes("HALF")];
    steps.extend((0..200).map(|_| Step::WouldBlock));
    let mut port =
        ScriptedPort::new(steps).advancing_clock(clock.clone(), Duration::from_millis(5));
    let mut reader = BarcodeReader::new();
    let read_clock = clock.clone();
    let code = reader
        .next_barcode_with_clock(&mut port, 200, MAX_BARCODE_LEN, &move || {
            *read_clock.lock().unwrap()
        })
        .unwrap()
        .unwrap();
    assert_eq!(code.code, "HALF");
    assert_eq!(
        port.read_count(),
        41,
        "200 ms deadline at 5 ms per would-block is 1 + 40 reads exactly"
    );
    assert_eq!(
        *clock.lock().unwrap() - start,
        Duration::from_millis(200),
        "the poll must stop at the deadline, not before or after it"
    );
}

// ── HAL-4: empty/garbage frames must not become barcodes ────────

#[test]
fn whitespace_only_frame_is_skipped_and_next_code_served_same_poll() {
    let mut port = ScriptedPort::new(vec![bytes("   \rABC\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC",
        "a whitespace-only frame is not a barcode and must not block the real code behind it"
    );
    assert_eq!(port.read_count(), 1);
}

#[test]
fn whitespace_only_frame_then_silence_yields_none() {
    let mut port = ScriptedPort::new(vec![bytes(" \t \r"), Step::WouldBlock]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 100).unwrap().is_none());
}

#[test]
fn whitespace_only_partial_on_timeout_yields_none() {
    let mut port = ScriptedPort::new(vec![bytes("   "), Step::WouldBlock]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 30).unwrap().is_none());
}

#[test]
fn invalid_utf8_frame_is_skipped_and_next_code_served_same_poll() {
    let mut port = ScriptedPort::new(vec![Step::Bytes(vec![
        0xFF, 0xFE, b'\r', b'A', b'B', b'C', b'\r',
    ])]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC",
        "line noise must not be lossy-decoded into a garbage barcode"
    );
}

#[test]
fn invalid_utf8_partial_on_read_error_yields_none() {
    let mut port = ScriptedPort::new(vec![Step::Bytes(vec![0xFF, 0x41]), Step::Fail]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 100).unwrap().is_none());
}

#[test]
fn interior_control_frame_is_skipped_and_next_code_served_same_poll() {
    // Wrong-baud line noise / a misconfigured scanner can emit a frame
    // that is valid UTF-8 yet carries interior control bytes (ESC, GS,
    // NUL, BEL, DEL). Minting it as a Barcode hands an ESC/POS/terminal
    // command prefix to every downstream consumer of the code; like an
    // invalid-UTF-8 frame it is garbage, discarded whole, and scanning
    // continues with the real code behind it.
    for frame in [
        &b"123\x1b[31m456\rABC\r"[..],
        b"123\x1dV\x00456\rABC\r",
        b"123\x00456\rABC\r",
        b"123\x07456\rABC\r",
        b"123\x7f456\rABC\r",
    ] {
        let mut port = ScriptedPort::new(vec![Step::Bytes(frame.to_vec())]);
        let mut reader = BarcodeReader::new();
        assert_eq!(
            reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
            "ABC",
            "control-laden frame {frame:?} must not surface as a barcode"
        );
    }
}

#[test]
fn interior_control_partial_on_read_error_yields_none() {
    let mut port = ScriptedPort::new(vec![bytes("12\x1b34"), Step::Fail]);
    let mut reader = BarcodeReader::new();
    assert!(reader.next_barcode(&mut port, 100).unwrap().is_none());
}

#[test]
fn interior_tab_separator_is_preserved() {
    // Tab is the one control a real scan carries: the USB HID driver
    // decodes it as a data separator, so the serial path keeps parity.
    let mut port = ScriptedPort::new(vec![bytes("AB\tCD\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "AB\tCD"
    );
}

#[test]
fn valid_utf8_multibyte_code_is_preserved() {
    let mut port = ScriptedPort::new(vec![bytes("é-123\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "é-123"
    );
}

#[test]
fn interior_whitespace_is_preserved() {
    let mut port = ScriptedPort::new(vec![bytes("AB CD\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "AB CD"
    );
}

#[test]
fn cap_exactly_at_terminator_returns_code_and_retains_remainder() {
    let mut reader = BarcodeReader::new();
    reader.pending = b"12345\rNEXT\r".iter().copied().collect();
    assert_eq!(reader.scan_pending(5).unwrap().code, "12345");
    assert_eq!(
        reader.buffered_bytes(),
        5,
        "the cap-boundary terminator is consumed: only NEXT plus its terminator remains"
    );
    assert_eq!(
        reader.scan_pending(5).unwrap().code,
        "NEXT",
        "bytes after a cap-boundary terminator belong to the next code"
    );
}

#[test]
fn cap_full_of_whitespace_is_discarded_and_scanning_continues() {
    let mut reader = BarcodeReader::new();
    reader.pending = b"     \rABC\r".iter().copied().collect();
    assert_eq!(reader.scan_pending(5).unwrap().code, "ABC");
}

#[test]
fn zero_cap_yields_no_empty_barcode() {
    let mut port = ScriptedPort::new(vec![bytes("ABC\r")]);
    let mut reader = BarcodeReader::new();
    assert!(
        reader
            .next_barcode_capped(&mut port, 10, 0)
            .unwrap()
            .is_none()
    );
    assert_eq!(port.read_count(), 0);
}

// ── Oversize frames refuse whole, never split ───────────────────

#[test]
fn oversize_frame_is_refused_whole_and_next_code_served() {
    // Six bytes before the terminator at a cap of five: the frame is
    // oversize, so neither its 5-byte prefix nor its 1-byte tail may
    // surface as a valid-looking code; the code behind it still lands.
    let mut port = ScriptedPort::new(vec![bytes("123456\rNEXT\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader
            .next_barcode_capped(&mut port, 100, 5)
            .unwrap()
            .unwrap()
            .code,
        "NEXT"
    );
    assert!(
        reader
            .next_barcode_capped(&mut port, 1, 5)
            .unwrap()
            .is_none()
    );
}

#[test]
fn oversize_frame_split_across_polls_stays_refused() {
    // The cap is reached in one poll and the proof byte (a sixth
    // non-terminator) arrives in the next: the prefix must not have
    // been handed over at the first poll's deadline, and the tail
    // must not surface either.
    let mut port = ScriptedPort::new(vec![bytes("12345"), Step::WouldBlock, bytes("6\rNEXT\r")]);
    let mut reader = BarcodeReader::new();
    assert!(
        reader
            .next_barcode_capped(&mut port, 1, 5)
            .unwrap()
            .is_none(),
        "a buffer exactly at the cap is unproven: it may be an exact code or an oversize prefix"
    );
    assert_eq!(
        reader
            .next_barcode_capped(&mut port, 100, 5)
            .unwrap()
            .unwrap()
            .code,
        "NEXT"
    );
}

#[test]
fn exact_cap_code_with_terminator_in_next_poll_is_served() {
    let mut port = ScriptedPort::new(vec![bytes("12345"), Step::WouldBlock, bytes("\r")]);
    let mut reader = BarcodeReader::new();
    assert!(
        reader
            .next_barcode_capped(&mut port, 1, 5)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        reader
            .next_barcode_capped(&mut port, 100, 5)
            .unwrap()
            .unwrap()
            .code,
        "12345"
    );
}

// ── Mutation survivors (2026-12-31): assertions that could not see
// the behaviour they named ────────────────────────────────────────

#[test]
fn lf_terminator_retains_the_next_code_in_the_same_burst() {
    // `lf_terminates_a_barcode` alone cannot see a missing LF
    // terminator: the partial-code flush at the deadline hands back
    // the same "ABC". Two LF-terminated codes in one burst can: with
    // LF not a terminator the whole burst is one control-laden frame
    // and neither code surfaces.
    let mut port = ScriptedPort::new(vec![bytes("ABC\nDEF\n")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
    assert_eq!(port.read_count(), 1, "one burst, one read");
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "DEF",
        "the code behind an LF terminator is retained, not merged"
    );
    assert_eq!(port.read_count(), 1, "retained code needs no new read");
}

#[test]
fn buffered_bytes_counts_current_and_pending() {
    // The cap tests only ever assert buffered_bytes() == 0, which a
    // sum missing either term also satisfies.
    let mut reader = BarcodeReader::new();
    reader.current = b"AB".to_vec();
    reader.pending = b"CDE".iter().copied().collect();
    assert_eq!(reader.buffered_bytes(), 5);
}

#[test]
fn zero_cap_poll_does_not_consume_a_retained_code() {
    // A zero cap must refuse without touching retained bytes: the
    // code behind the previous terminator still belongs to the next
    // real poll.
    let mut port = ScriptedPort::new(vec![bytes("ABC\rNEXT\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "ABC"
    );
    assert!(
        reader
            .next_barcode_capped(&mut port, 10, 0)
            .unwrap()
            .is_none()
    );
    assert_eq!(port.read_count(), 1, "zero cap reads nothing");
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "NEXT",
        "retained code survives a zero-cap poll"
    );
}

#[test]
fn single_character_barcode_is_served() {
    // The empty-frame filter must refuse only empty frames; a
    // one-character code is a code.
    let mut port = ScriptedPort::new(vec![bytes("7\r")]);
    let mut reader = BarcodeReader::new();
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "7"
    );
}

#[test]
fn default_cap_serves_exactly_max_len_and_refuses_one_more() {
    // `default_cap_matches_the_public_constant` pins the constant,
    // not the wiring: `next_barcode` could pass MAX - 1 and every
    // test still passed. Feed exactly MAX_BARCODE_LEN bytes through
    // the public entry point (64-byte reads, as the port offers),
    // then the terminator and a retained code behind it.
    let mut steps: Vec<Step> = (0..MAX_BARCODE_LEN / READ_CHUNK)
        .map(|_| Step::Bytes(vec![b'A'; READ_CHUNK]))
        .collect();
    steps.push(bytes("\rNEXT\r"));
    let mut port = ScriptedPort::new(steps);
    let mut reader = BarcodeReader::new();
    let code = reader.next_barcode(&mut port, 1000).unwrap().unwrap();
    assert_eq!(code.code.len(), MAX_BARCODE_LEN);
    assert!(code.code.bytes().all(|b| b == b'A'));
    assert_eq!(
        reader.next_barcode(&mut port, 100).unwrap().unwrap().code,
        "NEXT",
        "bytes behind the cap-boundary terminator are retained"
    );
}

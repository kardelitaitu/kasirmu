/*
last audited 2026-11-XX by debt-agent (O-M42)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: single buffered read loop replacing the one-byte-per-read loops in
serial_scanner.rs and bt_scanner.rs. No unsafe, no panic paths outside the
documented expect-free code; the cap makes the retained remainder bounded.
next: none | perf: 64-byte reads; a 13-char barcode is one read() not thirteen
*/
//! Buffered barcode read loop shared by the serial and Bluetooth SPP barcode
//! scanner drivers.
//!
//! Both drivers poll a `serialport::SerialPort` from a blocking thread. This
//! module is the whole of that work: read CHUNKS (not one byte per `read()`),
//! accumulate until a terminator, and return.
//!
//! ## Invariants
//!
//! - **One read is all you get.** A single `read()` returning `n > 0` bytes
//!   is everything available; nothing waits for the 64-byte buffer to fill.
//! - **The terminator is CR or LF.** Both end a barcode, so a trailing `CR LF`
//!   yields the code once (a terminator at the start of an empty code is
//!   skipped, as the byte-at-a-time loop did).
//! - **The remainder is RETAINED.** Bytes that arrive in the same `read()` as
//!   a terminator belong to a LATER barcode, so they stay in
//!   [`BarcodeReader`] and are returned by the next `poll`. The old
//!   one-byte-per-read loop never had a remainder; a chunked read does, and
//!   dropping it would silently swallow a barcode bound tightly behind another.
//! - **Read errors and `n == 0` end the poll.** Whatever was accumulated is
//!   returned (trimmed); with nothing accumulated the poll yields `None`.
//!   Unchanged from the byte-at-a-time loop.
//! - **Empty and garbage frames are not barcodes.** A frame that trims to
//!   nothing (whitespace only), is not valid UTF-8 (line noise at the
//!   wrong baud), or carries an interior control character other than
//!   tab (the USB HID driver's data separator) is discarded and scanning
//!   continues with the bytes behind it, exactly like a leading
//!   terminator. It must never surface as an empty `Barcode`, a
//!   lossy-decoded replacement-character string, or a code carrying an
//!   ESC/GS command prefix into every downstream consumer.
//! - **Bounded.** At most [`MAX_BARCODE_LEN`] bytes are held for a code, plus
//!   at most one read chunk of retained remainder, so a silent port cannot
//!   grow the buffer.
//! - **Oversize refuses whole.** A frame longer than the cap is discarded
//!   entire — prefix and tail alike — and scanning resumes after its
//!   terminator. Splitting it at the cap would mint two valid-looking
//!   codes out of one frame that was never a barcode. A buffer sitting
//!   exactly AT the cap is unproven (exact code or oversize prefix), so
//!   it is held for the next byte rather than flushed at a deadline.

use std::collections::VecDeque;

use crate::error::HalError;
use crate::types::Barcode;
use foundation::time_verdict::{Boundary, deadline_verdict};

/// Maximum length of a single scanned barcode buffer (1024 bytes) to bound memory.
pub const MAX_BARCODE_LEN: usize = 1024;

/// Size of the chunk handed to each blocking `read()`.
///
/// A 13-character barcode arrives in one `read()` at this size, not thirteen.
pub const READ_CHUNK: usize = 64;

/// The two characters a barcode scanner appends to mark end-of-code.
const TERMINATORS: &[u8] = b"\r\n";

fn is_terminator(byte: u8) -> bool {
    TERMINATORS.contains(&byte)
}

/// Buffered state for one barcode-scanner port.
///
/// Owned by the driver and guarded by the same lock as the port: a retained
/// remainder belongs to the NEXT poll of that same port, so the two must not
/// be separated.
#[derive(Default)]
pub struct BarcodeReader {
    /// Bytes already read off the port that belong to the next barcode.
    pending: VecDeque<u8>,
    /// The code currently being assembled.
    current: Vec<u8>,
    /// Inside an oversize frame: bytes are dropped until its terminator.
    /// Persists across polls, so a frame split by a poll deadline is
    /// still refused whole.
    discarding: bool,
}

impl BarcodeReader {
    /// Create an empty reader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes held for the next poll (current code plus retained remainder).
    ///
    /// NOT `#[cfg(test)]`. This was gated as test-only and called from the read
    /// loop at two sites, which made `cargo check -p kasirmu-hal` fail while
    /// `cargo test -p kasirmu-hal` passed: the test build sets `cfg(test)`, so
    /// the definition existed there and the error only appeared in the
    /// non-test build. That is the worst shape of build breakage — green in the
    /// command people run while iterating, red in the one CI runs.
    pub(crate) fn buffered_bytes(&self) -> usize {
        self.current.len() + self.pending.len()
    }

    /// Return the next barcode read from `port` within `timeout_ms`.
    ///
    /// Blocks on the port until a terminator, a read error, `n == 0`, or the
    /// deadline is reached, and blocks no longer than that deadline.
    pub fn next_barcode(
        &mut self,
        port: &mut dyn serialport::SerialPort,
        timeout_ms: u32,
    ) -> Result<Option<Barcode>, HalError> {
        self.next_barcode_capped(port, timeout_ms, MAX_BARCODE_LEN)
    }

    /// [`BarcodeReader::next_barcode`] with an explicit buffer cap.
    ///
    /// The cap is a parameter so the terminator / remainder rules can be
    /// pinned by tests without moving a kilobyte through a mock port.
    pub(crate) fn next_barcode_capped(
        &mut self,
        port: &mut dyn serialport::SerialPort,
        timeout_ms: u32,
        max_len: usize,
    ) -> Result<Option<Barcode>, HalError> {
        self.next_barcode_with_clock(port, timeout_ms, max_len, &std::time::Instant::now)
    }

    /// [`Self::next_barcode_capped`] with the clock injected.
    ///
    /// Production passes `Instant::now`; the deadline test passes a fake
    /// clock that its scripted port advances by a fixed step per
    /// would-block read, so the deadline is pinned exactly instead of
    /// being inferred from how long real sleeps happened to take.
    fn next_barcode_with_clock(
        &mut self,
        port: &mut dyn serialport::SerialPort,
        timeout_ms: u32,
        max_len: usize,
        now: &dyn Fn() -> std::time::Instant,
    ) -> Result<Option<Barcode>, HalError> {
        let deadline = now() + std::time::Duration::from_millis(timeout_ms as u64);

        // A retained remainder may already hold a complete barcode: serve it
        // before touching the port, so the second half of a split burst comes
        // out of the very next poll even under a zero timeout.
        if let Some(code) = self.scan_pending(max_len) {
            return Ok(Some(code));
        }

        loop {
            if deadline_verdict(now(), deadline, Boundary::Exclusive).is_expired() {
                return Ok(self.flush_if_any(max_len));
            }

            if max_len == 0 {
                // Degenerate zero cap: nothing may be read or returned.
                return Ok(None);
            }

            // Always offer a full chunk, even with a full buffer: the
            // next byte is the proof that distinguishes an exact-cap
            // code (terminator next) from an oversize frame (anything
            // else), and scan_pending drops oversize bytes as they land.
            let mut chunk = [0u8; READ_CHUNK];
            let to_read = READ_CHUNK;
            match port.read(&mut chunk[..to_read]) {
                // n == 0 means nothing was available in this slice of time —
                // a would-block (the port's read timeout expired) or EOF; the
                // two are not distinguishable here.
                //
                // A HALF-READ CODE MUST SURVIVE IT. A barcode whose terminator
                // has not arrived yet is the normal case when the bytes trail
                // in, so a would-block keeps the partial code buffered and the
                // loop returns to the deadline check instead of handing the
                // prefix back as if it were whole. With nothing buffered there
                // is nothing to wait for, so the poll ends at once — which is
                // also what a long n == 0 / EOF loop would otherwise busy-spin
                // on, since no bytes are coming.
                Ok(0) => {
                    if self.buffered_bytes() == 0 {
                        // Nothing held, or an oversize frame still being
                        // discarded: either way this poll has no code.
                        // The discarding state persists for the next.
                        return Ok(None);
                    }
                }
                // A hard error is not a gap: hand over what was read.
                Err(_) => {
                    return Ok(self.flush_if_any(max_len));
                }
                Ok(n) => {
                    let n = n.min(to_read);
                    self.pending.extend(chunk[..n].iter().copied());
                    if let Some(code) = self.scan_pending(max_len) {
                        return Ok(Some(code));
                    }
                }
            }
        }
    }

    /// Move bytes from `pending` into `current`, stopping at a terminator or
    /// when the buffer holds a full code.
    ///
    /// Returns the completed barcode; anything after its terminator stays in
    /// `pending` for the next call.
    fn scan_pending(&mut self, max_len: usize) -> Option<Barcode> {
        if max_len == 0 {
            return None;
        }
        while let Some(&byte) = self.pending.front() {
            if self.discarding {
                // Oversize frame: drop everything up to and including
                // its terminator, then resume normal scanning.
                self.pending.pop_front();
                if is_terminator(byte) {
                    self.discarding = false;
                }
                continue;
            }
            if self.current.len() >= max_len {
                if is_terminator(byte) {
                    // A terminator at exactly the cap belongs to THIS
                    // code: it is an exact-cap code, served whole.
                    self.pending.pop_front();
                    if let Some(code) = self.take_current() {
                        return Some(code);
                    }
                    // A full buffer of whitespace/noise is discarded;
                    // keep scanning the bytes behind it.
                    continue;
                }
                // One byte past the cap proves the frame oversize.
                // Refuse it whole: drop the prefix, and drop the tail
                // (starting with this byte) until the terminator.
                self.current.clear();
                self.discarding = true;
                continue;
            }
            self.pending.pop_front();
            if is_terminator(byte) {
                if let Some(code) = self.take_current() {
                    return Some(code);
                }
                continue;
            }
            self.current.push(byte);
        }
        // Pending exhausted. A buffer exactly at the cap is NOT
        // complete by cap: without the next byte it is indistinguishable
        // from an oversize prefix, so it is held, not handed over.
        None
    }

    /// Take the accumulated bytes as a barcode, if they are one.
    ///
    /// `None` — with the bytes discarded — when they trim to nothing,
    /// are not valid UTF-8, or carry an interior control character
    /// other than tab. Valid multibyte UTF-8 is preserved.
    fn take_current(&mut self) -> Option<Barcode> {
        let code = std::str::from_utf8(&self.current)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .filter(|s| !s.chars().any(|c| c.is_control() && c != '\t'));
        self.current.clear();
        code.map(Barcode::new)
    }

    fn flush_if_any(&mut self, max_len: usize) -> Option<Barcode> {
        if self.discarding || self.current.len() >= max_len {
            // An oversize frame has nothing to flush, and an at-cap
            // buffer is unproven (see scan_pending): hold it for the
            // next poll's proof byte instead of minting a prefix code.
            return None;
        }
        self.take_current()
    }
}

#[cfg(test)]
#[path = "barcode_reader_tests.rs"]
mod tests;

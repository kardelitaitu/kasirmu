/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice C: usb_scanner deep read)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: exemplary — const-evaluated HID keyboard table with Shift-modifier mapping; deadline-bounded poll loop (50ms slices, no unbounded block); spurious-enter and key-up reports handled; inter-key timeout returns the partial barcode (documented scanners-without-terminator heuristic); connect idempotent via shared handle; not-connected fails with NotFound
next: none | perf: blocking reads in spawn_blocking
*/
//! USB HID barcode scanner driver.
//!
//! Implements `BarcodeScanner` using raw USB interrupt transfers via
//! `rusb`. Supports barcode scanners that present as generic HID keyboard
//! devices (HID usage ID 0x06, Keyboard), which covers most retail
//! scanners in their factory-default configuration.
//!
//! The driver:
//! - Opens the USB device and claims the HID interface
//! - Reads HID keyboard reports (8-byte interrupt transfers)
//! - Converts HID usage IDs → ASCII (including Shift-modifier)
//! - Builds a complete barcode string from the key sequence
//! - Detects line-feed / enter terminator characters to finalise the scan

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Mutex;
use tokio::task::spawn_blocking;

use crate::error::HalError;
use crate::traits::barcode::BarcodeScanner;
use crate::transport::usb::{UsbDeviceInfo, open_device};
use crate::types::{Barcode, DeviceInfo};

/// Maximum length of a single scanned barcode buffer (1024 bytes) to bound memory.
///
/// BYTES, not characters: the check is `String::len()`, which is a byte length in Rust.
/// (This doc said "1024 chars" while the two sibling copies of this same constant in
/// `bt_scanner` and `serial_scanner` both correctly said bytes — the three are
/// independent definitions with no shared source, so their prose could drift apart while
/// the VALUE agreed. The wording now matches all three.) The two counts are equal here in
/// practice because every entry in `HID_KEY_TABLE` is ASCII, but a future non-ASCII key
/// would make them diverge, and the doc is what a reader would have trusted.
pub const MAX_BARCODE_LEN: usize = 1024;

// ---------------------------------------------------------------------------
// HID Keyboard usage-ID → ASCII lookup
// ---------------------------------------------------------------------------

/// Lookup table for USB HID keyboard usage IDs (non-modifier).
/// Index by usage ID. `None` means unprintable / modifier.
const HID_KEY_TABLE: [Option<(char, char)>; 256] = {
    let mut t: [Option<(char, char)>; 256] = [None; 256];
    t[0x00] = None; // Reserved / error
    t[0x01] = None; // Post fail / error
    t[0x04] = Some(('a', 'A'));
    t[0x05] = Some(('b', 'B'));
    t[0x06] = Some(('c', 'C'));
    t[0x07] = Some(('d', 'D'));
    t[0x08] = Some(('e', 'E'));
    t[0x09] = Some(('f', 'F'));
    t[0x0A] = Some(('g', 'G'));
    t[0x0B] = Some(('h', 'H'));
    t[0x0C] = Some(('i', 'I'));
    t[0x0D] = Some(('j', 'J'));
    t[0x0E] = Some(('k', 'K'));
    t[0x0F] = Some(('l', 'L'));
    t[0x10] = Some(('m', 'M'));
    t[0x11] = Some(('n', 'N'));
    t[0x12] = Some(('o', 'O'));
    t[0x13] = Some(('p', 'P'));
    t[0x14] = Some(('q', 'Q'));
    t[0x15] = Some(('r', 'R'));
    t[0x16] = Some(('s', 'S'));
    t[0x17] = Some(('t', 'T'));
    t[0x18] = Some(('u', 'U'));
    t[0x19] = Some(('v', 'V'));
    t[0x1A] = Some(('w', 'W'));
    t[0x1B] = Some(('x', 'X'));
    t[0x1C] = Some(('y', 'Y'));
    t[0x1D] = Some(('z', 'Z'));
    t[0x1E] = Some(('1', '!'));
    t[0x1F] = Some(('2', '@'));
    t[0x20] = Some(('3', '#'));
    t[0x21] = Some(('4', '$'));
    t[0x22] = Some(('5', '%'));
    t[0x23] = Some(('6', '^'));
    t[0x24] = Some(('7', '&'));
    t[0x25] = Some(('8', '*'));
    t[0x26] = Some(('9', '('));
    t[0x27] = Some(('0', ')'));
    t[0x28] = Some(('\n', '\n')); // Enter — barcode terminator
    t[0x2B] = Some(('\t', '\t')); // Tab — suffix/data separator on many scanners
    t[0x2C] = Some((' ', ' ')); // Space
    t[0x2D] = Some(('-', '_'));
    t[0x2E] = Some(('=', '+'));
    t[0x2F] = Some(('[', '{'));
    t[0x30] = Some((']', '}'));
    t[0x31] = Some(('\\', '|'));
    t[0x33] = Some((';', ':'));
    t[0x34] = Some(('\'', '"'));
    t[0x35] = Some(('`', '~'));
    t[0x36] = Some((',', '<'));
    t[0x37] = Some(('.', '>'));
    t[0x38] = Some(('/', '?'));
    // Keypad usages: scanners configured for numpad output send these
    // instead of the number row, and keypad Enter instead of 0x28.
    t[0x54] = Some(('/', '/')); // Keypad /
    t[0x55] = Some(('*', '*')); // Keypad *
    t[0x56] = Some(('-', '-')); // Keypad -
    t[0x57] = Some(('+', '+')); // Keypad +
    t[0x58] = Some(('\n', '\n')); // Keypad Enter — barcode terminator
    t[0x59] = Some(('1', '1'));
    t[0x5A] = Some(('2', '2'));
    t[0x5B] = Some(('3', '3'));
    t[0x5C] = Some(('4', '4'));
    t[0x5D] = Some(('5', '5'));
    t[0x5E] = Some(('6', '6'));
    t[0x5F] = Some(('7', '7'));
    t[0x60] = Some(('8', '8'));
    t[0x61] = Some(('9', '9'));
    t[0x62] = Some(('0', '0'));
    t[0x63] = Some(('.', '.')); // Keypad .
    t
};

/// Modifier bits for Left Shift (0x02) and Right Shift (0x20) — the only
/// modifiers that change what a key means in a barcode.
const SHIFT_MODIFIERS: u8 = 0x22;

/// Caps Lock usage. Not a character: it toggles letter case for the keys
/// that follow, like it does on a host keyboard.
const CAPS_LOCK_USAGE: u8 = 0x39;

/// Decode one usage ID. Caps Lock inverts Shift for LETTERS only; digits
/// and punctuation follow Shift alone, as on a real keyboard.
fn decode_key(key_code: u8, shift: bool, caps_lock: bool) -> Option<char> {
    match HID_KEY_TABLE.get(key_code as usize) {
        Some(Some((unshifted, shifted))) => {
            let use_shifted = if unshifted.is_ascii_alphabetic() {
                shift ^ caps_lock
            } else {
                shift
            };
            Some(if use_shifted { *shifted } else { *unshifted })
        }
        _ => None,
    }
}

/// Pure HID-report → barcode state machine, extracted from the
/// `spawn_blocking` poll closure so the decoding rules are testable
/// without USB hardware. The driver owns one across polls: a held key,
/// Caps Lock state, a partial code, and any code completed behind
/// another in the same report all belong to the NEXT poll.
///
/// A boot-protocol report is a snapshot of up to six simultaneously held
/// keys, not a key event. So this emits only NEWLY pressed keys (present
/// now, absent in the previous report): a multi-key report yields every
/// key in slot order — including an Enter in slot 2..6, which the old
/// `report[2]`-only decoding dropped, losing the terminator — and a
/// repeated report of a held key does not duplicate its character.
pub(crate) struct HidScanAccumulator {
    code: String,
    caps_lock: bool,
    prev_keys: [u8; 6],
    completed: VecDeque<Barcode>,
    max_len: usize,
    /// Inside an oversize frame: keys are dropped until its terminator.
    /// Persists across polls, so a frame split by a poll deadline is
    /// still refused whole — the same rule the serial/Bluetooth reader
    /// (`transport::barcode_reader`) already enforces.
    discarding: bool,
}

impl Default for HidScanAccumulator {
    fn default() -> Self {
        Self {
            code: String::with_capacity(32),
            caps_lock: false,
            prev_keys: [0; 6],
            completed: VecDeque::new(),
            max_len: MAX_BARCODE_LEN,
            discarding: false,
        }
    }
}

impl HidScanAccumulator {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Accumulator with an explicit cap, so cap-boundary rules can be
    /// pinned without feeding a kilobyte of reports.
    #[cfg(test)]
    fn with_cap(max_len: usize) -> Self {
        Self {
            max_len,
            ..Self::default()
        }
    }

    /// A code completed behind another in the same report, if any.
    pub(crate) fn take_queued(&mut self) -> Option<Barcode> {
        self.completed.pop_front()
    }

    /// Hand over the partial code (deadline / inter-key timeout: a
    /// scanner without a terminator). Surrounding whitespace is trimmed
    /// like the serial path; a whitespace-only partial is not a barcode.
    ///
    /// An at-cap buffer is NOT handed over: without the next key it is
    /// indistinguishable from an oversize prefix, so it is held for the
    /// proof key (terminator serves it whole, anything else refuses the
    /// frame whole). An oversize frame being discarded likewise has
    /// nothing to flush, and the discarding state survives the deadline.
    pub(crate) fn finish_partial(&mut self) -> Option<Barcode> {
        if self.discarding || self.code.len() >= self.max_len {
            return None;
        }
        self.take_code()
    }

    /// Take the accumulated keys as a barcode, if they are one. The
    /// terminator is the proof an at-cap buffer was an exact code, so
    /// this path does not re-apply the cap hold `finish_partial` does.
    fn take_code(&mut self) -> Option<Barcode> {
        let code = self.code.trim().to_owned();
        self.code.clear();
        if code.is_empty() {
            None
        } else {
            Some(Barcode::new(code))
        }
    }

    fn complete_current(&mut self) {
        if let Some(code) = self.take_code() {
            self.completed.push_back(code);
        }
    }

    /// Feed one 8-byte HID report; returns the first barcode it
    /// completes, if any. Keys after a terminator in the same report
    /// start (or complete) the next code instead of being dropped.
    pub(crate) fn feed_report(&mut self, report: &[u8; 8]) -> Option<Barcode> {
        let mut keys = [0u8; 6];
        keys.copy_from_slice(&report[2..8]);
        let prev_keys = self.prev_keys;
        // Always track the snapshot, even for a suppressed chord: if
        // Ctrl is released while A is still held, A must not then fire.
        self.prev_keys = keys;

        if report[0] & !SHIFT_MODIFIERS != 0 {
            return self.take_queued();
        }
        let shift = (report[0] & SHIFT_MODIFIERS) != 0;

        for (index, &key_code) in keys.iter().enumerate() {
            if key_code == 0x00
                || prev_keys.contains(&key_code)
                || keys[..index].contains(&key_code)
            {
                continue;
            }
            if key_code == CAPS_LOCK_USAGE {
                self.caps_lock = !self.caps_lock;
                continue;
            }
            let Some(ch) = decode_key(key_code, shift, self.caps_lock) else {
                continue;
            };
            if self.discarding {
                // Oversize frame: drop every key up to and including
                // its terminator, then resume normal scanning.
                if ch == '\n' {
                    self.discarding = false;
                }
                continue;
            }
            if ch == '\n' {
                // Enter terminator. A spurious Enter (or a whitespace-only
                // code) completes nothing and scanning continues.
                self.complete_current();
                continue;
            }
            if self.code.len() >= self.max_len {
                // One key past the cap proves the frame oversize.
                // Refuse it whole — prefix and tail alike — instead of
                // completing the prefix as a valid-looking code and
                // starting a second code from the tail, which is what
                // this accumulator used to do while the serial reader
                // refused the same frame whole.
                self.code.clear();
                self.discarding = true;
                continue;
            }
            self.code.push(ch);
        }
        self.take_queued()
    }
}

/// What the poll loop should do after a failed interrupt read.
enum PollStep {
    /// Keep reading (inter-key timeout with nothing accumulated).
    Continue,
    /// Stop and return this.
    Done(Result<Option<Barcode>, HalError>),
}

/// Classify a `read_interrupt` error. Pure, so the timeout / disconnect /
/// transport-error rules are testable without a device. The `bool` says
/// the caller must drop the device handle (it is gone).
fn on_read_error(error: rusb::Error, scan: &mut HidScanAccumulator) -> (PollStep, bool) {
    match error {
        rusb::Error::Timeout => {
            // Timeout between keys — if we have data, the barcode might
            // be complete (scanner without terminator).
            match scan.finish_partial() {
                Some(code) => (PollStep::Done(Ok(Some(code))), false),
                None => (PollStep::Continue, false),
            }
        }
        rusb::Error::NoDevice => (PollStep::Done(Err(HalError::Disconnected)), true),
        e => (PollStep::Done(Err(HalError::Usb(e.to_string()))), false),
    }
}

/// The poll read loop, extracted from the `spawn_blocking` closure so the
/// deadline / slicing / error rules are testable with a scripted reader
/// instead of USB hardware. `read` performs one interrupt transfer into
/// the report buffer with the given timeout. The `bool` says the caller
/// must drop the device handle (it vanished mid-poll).
fn poll_loop<F>(
    scan: &mut HidScanAccumulator,
    total_timeout: Duration,
    mut read: F,
) -> (Result<Option<Barcode>, HalError>, bool)
where
    F: FnMut(&mut [u8; 8], Duration) -> Result<usize, rusb::Error>,
{
    let deadline = std::time::Instant::now() + total_timeout;
    let read_timeout = Duration::from_millis(50);

    loop {
        if std::time::Instant::now() >= deadline {
            return (Ok(scan.finish_partial()), false);
        }

        let mut buf = [0u8; 8];
        let timeout = std::cmp::min(
            read_timeout,
            deadline.saturating_duration_since(std::time::Instant::now()),
        );

        match read(&mut buf, timeout) {
            Ok(_) => {
                if let Some(code) = scan.feed_report(&buf) {
                    return (Ok(Some(code)), false);
                }
            }
            Err(e) => {
                let (step, drop_handle) = on_read_error(e, scan);
                match step {
                    PollStep::Continue => {}
                    PollStep::Done(outcome) => return (outcome, drop_handle),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------------

/// A barcode scanner driven through a USB HID interrupt endpoint.
pub struct UsbHidBarcodeScanner {
    handle: Arc<Mutex<Option<rusb::DeviceHandle<rusb::Context>>>>,
    /// Report-decoding state, shared with the connected clone and kept
    /// across polls (held keys, Caps Lock, queued codes).
    scan: Arc<Mutex<HidScanAccumulator>>,
    info: DeviceInfo,
    usb_info: UsbDeviceInfo,
}

impl UsbHidBarcodeScanner {
    /// Attempt to construct a driver for the given USB device.
    ///
    /// Returns `Ok(None)` if the device is not a recognised scanner (this
    /// is not an error — the caller should try other candidates).
    pub fn try_new(info: UsbDeviceInfo) -> Self {
        let device_info = DeviceInfo::new(&info.manufacturer, &info.product, &info.serial);

        Self {
            handle: Arc::new(Mutex::new(None)),
            scan: Arc::new(Mutex::new(HidScanAccumulator::new())),
            info: device_info,
            usb_info: info,
        }
    }

    /// Connect all known USB scanners found on the system and return
    /// their driver instances.
    pub fn discover_all() -> Vec<Self> {
        let devices = match crate::transport::usb::probe_scanners() {
            Ok(d) => d,
            Err(_) => return Vec::new(),
        };
        devices.into_iter().map(Self::try_new).collect()
    }
}

#[async_trait]
impl BarcodeScanner for UsbHidBarcodeScanner {
    async fn connect(&self) -> Result<Box<dyn BarcodeScanner>, HalError> {
        let mut guard = self.handle.lock().await;
        if guard.is_some() {
            return Ok(Box::new(Self {
                handle: self.handle.clone(),
                scan: self.scan.clone(),
                info: self.info.clone(),
                usb_info: self.usb_info.clone(),
            }));
        }

        let handle = open_device(
            self.usb_info.vid,
            self.usb_info.pid,
            self.usb_info.interface_number,
        )?;

        *guard = Some(handle);

        Ok(Box::new(Self {
            handle: self.handle.clone(),
            scan: self.scan.clone(),
            info: self.info.clone(),
            usb_info: self.usb_info.clone(),
        }))
    }

    async fn poll(&mut self, timeout_ms: u32) -> Result<Option<Barcode>, HalError> {
        let handle_arc = self.handle.clone();
        let scan_arc = self.scan.clone();
        let ep_in = self.usb_info.endpoint_in;
        let total_timeout = Duration::from_millis(timeout_ms as u64);

        spawn_blocking(move || {
            let mut guard = handle_arc.blocking_lock();
            let mut scan = scan_arc.blocking_lock();
            // A code completed behind another in one report is served
            // before touching the device again — and before the
            // not-connected refusal: it is already-decoded data, so a
            // disconnect that dropped the handle must not strand it.
            if let Some(code) = scan.take_queued() {
                return Ok(Some(code));
            }
            if guard.is_none() {
                return Err(HalError::NotFound("not connected".into()));
            }

            let (outcome, drop_handle) = {
                let Some(handle) = guard.as_mut() else {
                    return Err(HalError::NotFound("not connected".into()));
                };
                poll_loop(&mut scan, total_timeout, |buf, timeout| {
                    handle.read_interrupt(ep_in, buf, timeout)
                })
            };
            if drop_handle {
                *guard = None;
            }
            outcome
        })
        .await
        .map_err(|e| HalError::Usb(format!("spawn_blocking join error: {e}")))?
    }

    async fn cancel(&self) -> Result<(), HalError> {
        // USB interrupt reads are synchronous with timeout; they will
        // naturally expire. No explicit cancel mechanism from rusb.
        Ok(())
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[cfg(test)]
#[path = "usb_scanner_tests.rs"]
mod tests;

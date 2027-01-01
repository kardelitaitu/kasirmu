/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice B: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean driver — no unwrap/panic/unsafe, sibling tests per convention
next: none | perf: N/A
*/
//! ESC/POS command constants and receipt formatting helpers.
//!
//! Shared across all printer drivers (`UsbReceiptPrinter`,
//! `SerialReceiptPrinter` — which `BtReceiptPrinter` is an alias for — and
//! `TcpReceiptPrinter`) and the receipt formatter (`super::receipt`).

use crate::error::HalError;

/// Maximum allowable raw print payload in bytes (4 MB) to guard against unbounded memory buffers.
pub const MAX_PRINT_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Default chunk size (4 KB) for streaming and spooling print payloads to prevent hardware buffer overruns.
pub const DEFAULT_PRINT_CHUNK_SIZE: usize = 4096;

/// Default timeout for completing a single receipt print job (15 seconds).
pub const DEFAULT_PRINT_JOB_TIMEOUT_SECS: u64 = 15;

/// Initialize printer.
pub const ESC_INIT: &[u8] = &[0x1B, 0x40];
/// Print and carriage return.
pub const LF: &[u8] = &[0x0A];
/// Cut paper (full cut).
pub const CUT_FULL: &[u8] = &[0x1D, 0x56, 0x00];
/// Cut paper (partial cut).
pub const CUT_PARTIAL: &[u8] = &[0x1D, 0x56, 0x01];

/// The cut command for the configured cut kind.
///
/// A shared pure seam because the Android Bluetooth driver is
/// `cfg(target_os = "android")`: its cut selection never compiles in a
/// host test run, so swapping the two arms there passed every host
/// test — a printer configured for a partial cut could sever the
/// receipt fully, or leave a full-cut receipt hanging by a tab, with
/// nothing reporting the difference. The serial and TCP twins pin
/// their cut bytes end to end and the USB twin extracted the same
/// decision locally; this is the host-testable form for the Android
/// twin.
#[must_use]
pub fn cut_command(partial_cut: bool) -> &'static [u8] {
    if partial_cut { CUT_PARTIAL } else { CUT_FULL }
}

/// Refuse a raw print payload over [`MAX_PRINT_PAYLOAD_BYTES`].
///
/// Exactly the maximum is allowable: the bound is a maximum, not an
/// exclusive limit. Shared for the same reason as [`cut_command`] —
/// the Android Bluetooth driver's two size gates are invisible to
/// host tests, so a `>=` gate there would refuse a payload the other
/// printer twins accept, unreported.
pub fn check_print_payload_len(data_len: usize) -> Result<(), HalError> {
    if data_len > MAX_PRINT_PAYLOAD_BYTES {
        return Err(HalError::Protocol(format!(
            "print payload ({data_len} bytes) exceeds maximum allowable size ({MAX_PRINT_PAYLOAD_BYTES} bytes)"
        )));
    }
    Ok(())
}

/// Select character font A (12×24).
pub const FONT_A: &[u8] = &[0x1B, 0x4D, 0x00];
/// Select character font B (9×17).
#[allow(dead_code)]
pub const FONT_B: &[u8] = &[0x1B, 0x4D, 0x01];

/// Set line spacing to default (30 dots).
pub const LINE_SPACING_DEFAULT: &[u8] = &[0x1B, 0x32];

// ── Alignment ────────────────────────────────────────────
/// Left-align subsequent text.
pub const ALIGN_LEFT: &[u8] = &[0x1B, 0x61, 0x00];
/// Centre-align subsequent text.
pub const ALIGN_CENTER: &[u8] = &[0x1B, 0x61, 0x01];
/// Right-align subsequent text.
pub const ALIGN_RIGHT: &[u8] = &[0x1B, 0x61, 0x02];

// ── Font decoration ──────────────────────────────────────
/// Enable bold/emphasised mode.
pub const BOLD_ON: &[u8] = &[0x1B, 0x45, 0x01];
/// Disable bold/emphasised mode.
pub const BOLD_OFF: &[u8] = &[0x1B, 0x45, 0x00];

/// Underline on (1-dot thickness).
#[allow(dead_code)]
pub const UNDERLINE_ON: &[u8] = &[0x1B, 0x2D, 0x01];
/// Underline off.
#[allow(dead_code)]
pub const UNDERLINE_OFF: &[u8] = &[0x1B, 0x2D, 0x00];

// ── Character size (GS ! n) ──────────────────────────────
/// Normal 1×1 size.
#[allow(dead_code)]
pub const SIZE_NORMAL: &[u8] = &[0x1D, 0x21, 0x00];
/// Double height (2×1).
#[allow(dead_code)]
pub const DBL_HEIGHT: &[u8] = &[0x1D, 0x21, 0x01];
/// Double width (1×2).
#[allow(dead_code)]
pub const DBL_WIDTH: &[u8] = &[0x1D, 0x21, 0x10];
/// Double height + width (2×2).
#[allow(dead_code)]
pub const DBL_BOTH: &[u8] = &[0x1D, 0x21, 0x11];

// ── Barcode (GS k) ────────────────────────────────────────────

/// Barcode symbology identifiers (GS k m), Function B selectors.
///
/// GS k has two framings: Function A (m 0-6) is data + NUL with
/// no length byte, Function B (m 65-73) is length + data. The
/// barcode builder always emits the length byte, so these must be
/// the Function B selectors: a Function A selector made the
/// printer read the length byte as the first data character and keep consuming following
/// receipt bytes as barcode data until a NUL happened by, printing
/// a wrong barcode and swallowing the commands after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BarcodeType {
    /// UPC-A (11+1 numeric digits).
    UpcA = 65,
    /// UPC-E (6+1 numeric digits).
    UpcE = 66,
    /// EAN-13 (12+1 numeric digits).
    Ean13 = 67,
    /// EAN-8 (7+1 numeric digits).
    Ean8 = 68,
    /// Code 39 (alphanumeric, variable length).
    Code39 = 69,
    /// ITF (Interleaved 2 of 5, numeric even digits).
    Itf = 70,
    /// Code 128 (full ASCII, variable length).
    Code128 = 73,
}

/// Build an ESC/POS barcode-printing command: GS k m n d1..dn.
///
/// `data` must be valid for the chosen symbology (numeric-only for
/// UPC/EAN/ITF, alphanumeric for Code39, full ASCII for Code128).
///
/// If the encoded payload exceeds 255 bytes it is refused whole — no
/// command at all. The GS k length byte cannot carry more (O-L16),
/// and clamping printed a valid-looking barcode for a truncated code
/// the caller never asked for; a missing barcode is honest, a wrong
/// one is not.
///
/// Empty `data` likewise emits no command at all (HAL-2): there is
/// nothing to encode, and a GS k with n=0 only asks the printer to
/// render nothing.
///
/// CODE128 data must open with a code-set selector (`{A`/`{B`/`{C`):
/// without one the printer stops command processing and treats the
/// payload as normal text, so no barcode prints at all. This builder
/// prepends `{B` (full printable ASCII, what receipt numbers need)
/// and doubles every literal `{` in `data` (`{{`), so a receipt
/// number containing `{A` encodes those characters instead of
/// silently switching code set mid-symbol. The selector and escapes
/// count toward the 255-byte ceiling above.
pub fn barcode(barcode_type: BarcodeType, data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let encoded: Vec<u8> = if barcode_type == BarcodeType::Code128 {
        let mut out = Vec::with_capacity(data.len() + 2);
        out.extend_from_slice(b"{B");
        for &byte in data {
            if byte == b'{' {
                out.push(b'{');
            }
            out.push(byte);
        }
        out
    } else {
        data.to_vec()
    };
    if encoded.len() > 255 {
        return Vec::new();
    }
    let n = encoded.len() as u8;
    let mut buf = Vec::with_capacity(10 + encoded.len());
    // Set barcode height to ~162 dots (~80px at 203dpi)
    buf.extend_from_slice(&[0x1D, 0x68, 0xA0]);
    // Set human-readable (HRI) position below the barcode
    buf.extend_from_slice(&[0x1D, 0x48, 0x02]);
    // Print barcode: GS k m n d1..dn
    buf.extend_from_slice(&[0x1D, 0x6B, barcode_type as u8, n]);
    buf.extend_from_slice(&encoded);
    buf
}

// ── QR code (GS ( k) ────────────────────────────────────────────

/// Build an ESC/POS QR-code printing command sequence.
///
/// Standard two-dimensional GS ( k command set. The sequence:
/// 1. Select QR code model 2
/// 2. Set module size (3–8 dots, default 4)
/// 3. Store data bytes
/// 4. Print QR code
///
/// Empty `data` emits no command at all (HAL-2), like [`barcode`]. Data
/// longer than 65_532 bytes is clamped to that cap: the store length is a
/// u16 (`data + 3`), so past the cap pL/pH wrapped and the printer read the
/// remaining payload bytes as fresh ESC/POS commands — a long payment link
/// could inject a cut or a drawer kick. Clamping keeps the stream in
/// sync (O-L16) even when the payload is more than a QR symbol can
/// hold; the barcode 255-byte rule refuses instead, because a
/// truncated barcode is a different code, while a clamped QR payload
/// simply fails to scan.
pub fn qr_code(data: &[u8], module_size: u8) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let data = &data[..data.len().min(65_532)];
    let module_size = module_size.clamp(3, 8);
    let len = data.len();
    let pl = len + 3; // pL = (len + 3) & 0xFF
    let ph = ((len + 3) >> 8) & 0xFF;

    let mut buf = Vec::with_capacity(16 + len);
    // Step 1: Select model 2 (function 049, model 050 = QR model 2)
    buf.extend_from_slice(&[0x1D, 0x28, 0x6B, 0x04, 0x00, 0x31, 0x41, 0x32, 0x00]);
    // Step 2: Set module size (function 043)
    buf.extend_from_slice(&[0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x43, module_size]);
    // Step 3: Store data (function 050, pL pH 31 50 30 d1..dn)
    buf.extend_from_slice(&[0x1D, 0x28, 0x6B, pl as u8, ph as u8, 0x31, 0x50, 0x30]);
    buf.extend_from_slice(data);
    // Step 4: Print QR (function 049, 31 51 48)
    buf.extend_from_slice(&[0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x51, 0x30]);
    buf
}

// ── Cash drawer kick ────────────────────────────────────
/// Pulse pin 2 on the RJ12 cash drawer port for the default duration
/// (typically 50–100 ms). Sends the standard ESC/POS kick command
/// `ESC p m t1 t2` where m=0 (pin 2), t1=on time, t2=off time.
///
/// Most thermal receipt printers support this command on the
/// serial/USB/BT interface and will pulse the designated pin on the
/// cash drawer port when they receive it.
pub const KICK_DRAWER_PIN2: &[u8] = &[0x1B, 0x70, 0x00, 0x19, 0x32];
/// Pulse pin 5 on the RJ12 cash drawer port (`ESC p m t1 t2` with m=1).
pub const KICK_DRAWER_PIN5: &[u8] = &[0x1B, 0x70, 0x01, 0x19, 0x32];

// ── Feed / spacing ───────────────────────────────────────
/// Feed n lines (ESC d n). Call with the desired count.
pub fn feed(n: u8) -> Vec<u8> {
    vec![0x1B, 0x64, n]
}

// ── Layout helpers ───────────────────────────────────────

/// Width of a string in ESC/POS character cells.
///
/// Receipts and KDS chits are laid out in fixed-width columns, and Rust's
/// own `{:<width$}` formatter counts *characters* — but `str::len()` counts
/// UTF-8 *bytes*. Mixing the two silently steals padding from whichever
/// column a multi-byte string sits in (HAL-1): the currency symbols `€`
/// `£` `¥` `₱` `฿` `₩` are 2–3 bytes each, so every price column shifted on
/// EUR, GBP, JPY, PHP, THB and KRW receipts, and any Indonesian store or
/// product name with a multi-byte codepoint did the same. Every pad in the
/// layout code goes through here so it agrees with the formatter.
///
/// East-Asian glyphs occupy two cells; modelling that needs a
/// `unicode-width` dependency and is deliberately out of scope — receipts
/// here are Latin script.
pub(crate) fn cell_width(s: &str) -> usize {
    s.chars().count()
}

// ── Legacy formatter ─────────────────────────────────────

/// Drop control characters from caller-supplied text.
///
/// Every ESC/POS command starts with `0x1B` or `0x1D`, and those bytes are
/// legal inside a UTF-8 string a caller hands in — a product named
/// `Tea\x1d\x56\x00` is a paper-cut command if it reaches the buffer
/// verbatim. Plain-text paths (the legacy formatter, the KDS chit) route
/// user text through here; deliberate commands travel through `print_raw`
/// and the command builders, never through a text body.
pub(crate) fn sanitize_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// Build an ESC/POS byte buffer from a plain-text receipt body.
///
/// The body is TEXT (the `print_receipt` path, as opposed to `print_raw`):
/// control characters are dropped per line via [`sanitize_text`], so a body
/// carrying `GS V 0` or `ESC p` cannot cut the paper or kick the drawer
/// (HAL-2 — the structured receipt builder already filtered this, and the
/// legacy path was the unfiltered back door to the same printer).
pub fn format_receipt(body: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(body.len() + 64);

    buf.extend_from_slice(ESC_INIT);
    buf.extend_from_slice(LINE_SPACING_DEFAULT);
    buf.extend_from_slice(FONT_A);

    for line in body.lines() {
        buf.extend_from_slice(sanitize_text(line).as_bytes());
        buf.extend_from_slice(LF);
    }

    buf
}

#[cfg(test)]
#[path = "escpos_tests.rs"]
mod tests;

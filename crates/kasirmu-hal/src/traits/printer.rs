/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice A: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean
next: none | perf: N/A
*/
//! `ReceiptPrinter` — the trait every receipt printer driver implements.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::HalError;
use crate::types::DeviceInfo;

/// Paper supply status returned by [`ReceiptPrinter::get_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaperStatus {
    /// Paper is present and sufficient.
    Ok,
    /// Paper is running low (printer reports "near end").
    Low,
    /// Paper is empty / out.
    Empty,
    /// The driver has no status channel, so the paper supply was
    /// not measured. Never read this as ready: `is_ready()` is
    /// false, but it is also not a proven fault, so a caller may
    /// warn and still attempt the print (every real driver reports
    /// this today; refusing would disable receipt printing).
    Unknown,
}

/// Printer status snapshot returned by [`ReceiptPrinter::get_status`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterStatus {
    /// Paper supply level.
    pub paper: PaperStatus,
    /// True only when the driver measured/reported the cover open
    /// (e.g. jam access). False means no open was reported, which
    /// for a driver with no status channel is not proven closed;
    /// `paper == PaperStatus::Unknown` marks that unmeasured case.
    pub cover_open: bool,
    /// True only when the cash drawer kick port reported the drawer
    /// open. False likewise means no open was reported, not proven
    /// closed, and never conflates with `cover_open`: an open drawer
    /// is not a print fault and an open cover is not a drawer state.
    pub drawer_open: bool,
}

impl PrinterStatus {
    /// Convenience check — returns `true` if the printer is ready to print.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.paper == PaperStatus::Ok && !self.cover_open
    }

    /// Convenience check — returns `true` if a critical issue prevents
    /// printing (no paper or cover open).
    #[must_use]
    pub fn has_fault(&self) -> bool {
        self.paper == PaperStatus::Empty || self.cover_open
    }
}

/// A device that prints customer receipts (and kitchen tickets, in the
/// future — that's a separate trait once it has more shape).
#[async_trait]
pub trait ReceiptPrinter: Send + Sync {
    /// Print a receipt. `body` is plain text; the driver is responsible
    /// for converting to the device's native format (ESC/POS, StarPRNT,
    /// etc.) and slicing the paper at the end.
    async fn print_receipt(&self, body: &str) -> Result<(), HalError>;

    /// Print raw bytes directly to the device (e.g. pre-formatted
    /// ESC/POS commands from the receipt builder). Real drivers
    /// override this to send the exact byte sequence. The default
    /// refuses with [`HalError::Unsupported`]: lossy-decoding the
    /// bytes into `print_receipt` would strip the ESC/GS command
    /// bytes (init, cut, drawer kick) yet still report success, so
    /// the caller would believe a cut receipt or an opened drawer
    /// happened when neither did.
    async fn print_raw(&self, _data: &[u8]) -> Result<(), HalError> {
        Err(HalError::Unsupported(
            "print_raw: driver does not implement raw printing".into(),
        ))
    }

    /// Feed `n` blank lines after the receipt, then cut. Most drivers
    /// implement this as the standard ESC/POS sequence. The default
    /// refuses with [`HalError::Unsupported`]: a driver that does not
    /// override this has not cut anything, and reporting success
    /// would let the caller believe the receipt was separated when
    /// it is still attached. Every real driver overrides this.
    async fn cut(&self) -> Result<(), HalError> {
        Err(HalError::Unsupported(
            "cut: driver does not implement cutting".into(),
        ))
    }

    /// Query the printer's current status (paper supply, cover, drawer).
    ///
    /// The default reports [`PaperStatus::Unknown`]: a driver without
    /// a status channel has measured nothing and must not fabricate
    /// paper-ok / ready, which would silently disable the caller's
    /// pre-print fault check (no real driver overrides this today).
    /// Unknown is not a proven fault either, so callers may warn and
    /// still attempt the print instead of refusing every job. The
    /// `cover_open` / `drawer_open` booleans likewise mean "no fault
    /// reported", not "proven closed", until a driver overrides this.
    async fn get_status(&self) -> Result<PrinterStatus, HalError> {
        Ok(PrinterStatus {
            paper: PaperStatus::Unknown,
            cover_open: false,
            drawer_open: false,
        })
    }

    /// Device identity, used in logs and the setup wizard.
    fn device_info(&self) -> DeviceInfo;
}

#[cfg(test)]
#[path = "printer_tests.rs"]
mod tests;

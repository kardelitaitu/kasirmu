/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice B: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean driver — no unwrap/panic/unsafe, sibling tests per convention
next: none | perf: N/A
*/
//! Cash drawer drivers.
//!
//! Two implementations of `CashDrawer`:
//!
//! * `PrinterKickCashDrawer` — sends an ESC/POS kick pulse through a
//!   connected receipt printer's cash drawer port. This is the most
//!   common setup: the printer has an RJ12 port specifically for the
//!   cash drawer, and it fires when it receives `ESC p m t1 t2`.
//!
//! * `SerialCashDrawer` — standalone drawer connected via serial/
//!   USB-to-serial adapter. Sends the same pulse sequence over a
//!   serial line.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::task::spawn_blocking;

use crate::error::HalError;
use crate::traits::cash_drawer::CashDrawer;
use crate::traits::printer::ReceiptPrinter;
use crate::transport::serial;
use crate::types::DeviceInfo;

use super::escpos;

/// Default baud rate for standalone serial cash drawers.
pub const DRAWER_DEFAULT_BAUD: u32 = 9600;

// ── Printer-kick drawer ─────────────────────────────────────────────────

/// A cash drawer triggered through a receipt printer's cash-drawer port.
///
/// Wraps an `Arc<dyn ReceiptPrinter>` and sends the ESC/POS kick command
/// (`ESC p m t1 t2`) via the printer connection. This works with most
/// thermal receipt printers (Epson, Star, Bixolon, etc.) that have an
/// RJ12/RJ11 cash-drawer connector.
pub struct PrinterKickCashDrawer {
    printer: Arc<dyn ReceiptPrinter>,
    info: DeviceInfo,
    /// Which pin to pulse: 0 = pin 2 (default), 1 = pin 5.
    /// Any other value is refused by `open` without kicking.
    pin: u8,
}

impl PrinterKickCashDrawer {
    /// Create a new drawer driver that kicks through the given printer.
    ///
    /// Uses pin 2 (the standard kick pin on most printers).
    pub fn new(printer: Arc<dyn ReceiptPrinter>, pin: u8) -> Self {
        let info = DeviceInfo::new(
            "PrinterKick",
            &printer.device_info().model,
            &printer.device_info().serial,
        );
        Self { printer, info, pin }
    }

    /// Create a drawer driver using pin 2 (default).
    pub fn new_pin2(printer: Arc<dyn ReceiptPrinter>) -> Self {
        Self::new(printer, 0)
    }

    /// Create a drawer driver using pin 5.
    pub fn new_pin5(printer: Arc<dyn ReceiptPrinter>) -> Self {
        Self::new(printer, 1)
    }
}

#[async_trait]
impl CashDrawer for PrinterKickCashDrawer {
    async fn open(&self) -> Result<(), HalError> {
        // Only 0 (pin 2) and 1 (pin 5) name a kick pin. Any other
        // value must refuse and send nothing: falling through to
        // pin 5 would open the wrong cash drawer (a config supplying
        // the physical pin number 2 means the pin-2 drawer).
        let cmd = match self.pin {
            0 => escpos::KICK_DRAWER_PIN2,
            1 => escpos::KICK_DRAWER_PIN5,
            pin => {
                return Err(HalError::Unsupported(format!(
                    "cash drawer kick pin selector {pin}: expected 0 (pin 2) or 1 (pin 5)"
                )));
            }
        };
        self.printer.print_raw(cmd).await
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

// ── Serial / standalone drawer ──────────────────────────────────────────

/// A cash drawer driven through a serial (RS-232) port.
///
/// Many standalone cash drawers (e.g. APG, Star, Epson) expose a serial
/// interface. Opening the drawer is done by sending a brief pulse on
/// the DTR or RTS line, or by sending a specific byte sequence.
///
/// This driver sends the standard ESC/POS kick command bytes over the
/// serial line, which is compatible with most serial cash drawers.
pub struct SerialCashDrawer {
    port_name: String,
    baud_rate: u32,
    info: DeviceInfo,
}

impl SerialCashDrawer {
    /// Create a serial cash drawer on the given port.
    pub fn new(port_name: impl Into<String>, baud_rate: u32, info: DeviceInfo) -> Self {
        Self {
            port_name: port_name.into(),
            baud_rate,
            info,
        }
    }

    /// Discover serial ports that could carry a cash drawer.
    ///
    /// HAL-A: this is deliberately NOT called by
    /// [`crate::registry::DriverRegistry::discover`], and it does **not**
    /// filter to known adapters — it calls `probe_ports(false)`, whose own doc
    /// says `false` keeps "every port the OS reports". An earlier version of
    /// this comment claimed it used the scanner driver's KNOWN_SERIAL_ADAPTERS
    /// list, which was wrong: nothing here can tell a drawer from a modem, and
    /// a drawer is only ever reachable by its configured id (see
    /// `register_serial_drawer`).
    ///
    /// Kept as a discovery helper for the setup wizard's port picker. Callers
    /// must not treat the result as "these are drawers".
    pub fn discover_all() -> Vec<Self> {
        let ports = match serial::probe_ports(false) {
            Ok(p) => p,
            Err(_) => return Vec::new(),
        };
        ports
            .into_iter()
            .map(|p| {
                let info = DeviceInfo::new("SerialDrawer", &p.description, &p.port_name);
                Self::new(p.port_name, DRAWER_DEFAULT_BAUD, info)
            })
            .collect()
    }
}

#[async_trait]
impl CashDrawer for SerialCashDrawer {
    async fn open(&self) -> Result<(), HalError> {
        let port_name = self.port_name.clone();
        let baud_rate = self.baud_rate;

        spawn_blocking(move || {
            let mut port = serial::open_port(&port_name, baud_rate)
                .map_err(|e| HalError::NotFound(format!("serial drawer {port_name}: {e}")))?;

            // Standard kick-on-serial: send the ESC/POS pulse command.
            port.write_all(escpos::KICK_DRAWER_PIN2)
                .map_err(HalError::Io)?;

            // Some drawers need a brief settle time.
            std::thread::sleep(std::time::Duration::from_millis(100));

            Ok::<_, HalError>(())
        })
        .await
        // HAL-B: a serial (or USB-serial) drawer must not report its transport
        // failure as Bluetooth — `HalErrorKind` is the machine-readable field UI
        // code branches on, so the wrong variant misroutes the one signal meant
        // to be unambiguous.
        .map_err(|e| HalError::Io(std::io::Error::other(format!("serial drawer join: {e}"))))?
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[cfg(test)]
#[path = "drawer_tests.rs"]
mod tests;

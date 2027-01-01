/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice B: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean driver — no unwrap/panic/unsafe, sibling tests per convention
next: none | perf: N/A
*/
//! USB receipt printer driver (stub).
//!
//! Implements `ReceiptPrinter` via USB bulk-out transfers. Supports
//! standard ESC/POS commands for text printing and paper cutting.
//!
//! **Stub status:** This driver sends plain text wrapped in minimal
//! ESC/POS formatting. Advanced features (character encoding selection,
//! barcode printing, logo upload, NV graphics) are not yet implemented.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Mutex;
use tokio::task::spawn_blocking;

use crate::error::HalError;
use crate::traits::printer::ReceiptPrinter;
use crate::transport::usb::UsbDeviceInfo;
use crate::types::DeviceInfo;

use super::escpos;

/// Why a bulk transfer sequence stopped short.
#[derive(Debug, PartialEq, Eq)]
enum UsbWriteError {
    /// The device vanished mid-transfer (`rusb::Error::NoDevice`).
    Disconnected,
    /// Any other transport error.
    Usb(String),
    /// A transfer reported zero bytes written, so the loop cannot advance.
    ZeroProgress { written: usize, total: usize },
    /// A transfer claimed to move more bytes than it was handed, so its
    /// byte accounting cannot be trusted.
    OverAcknowledged {
        acknowledged: usize,
        remaining: usize,
    },
}

/// Write `data` until every byte has been transferred.
///
/// `write_bulk` returns the number of bytes it actually moved, and USB bulk
/// transfers may be shorter than requested. The previous code dropped that
/// `usize`, so a short transfer returned `Ok(())` with the tail of the receipt
/// (and its cut) never sent — a truncated receipt reported as a success
/// (`USB-SHORT-WRITE-REPORTED-OK-01`). This helper advances by what the device
/// acknowledged, and refuses to spin if it acknowledges nothing.
fn write_bulk_all<F>(data: &[u8], mut write: F) -> Result<(), UsbWriteError>
where
    F: FnMut(&[u8]) -> Result<usize, rusb::Error>,
{
    let mut written = 0usize;
    while written < data.len() {
        match write(&data[written..]) {
            Ok(0) => {
                return Err(UsbWriteError::ZeroProgress {
                    written,
                    total: data.len(),
                });
            }
            Ok(n) if n > data.len() - written => {
                return Err(UsbWriteError::OverAcknowledged {
                    acknowledged: n,
                    remaining: data.len() - written,
                });
            }
            Ok(n) => written += n,
            Err(rusb::Error::NoDevice) => return Err(UsbWriteError::Disconnected),
            Err(e) => return Err(UsbWriteError::Usb(e.to_string())),
        }
    }
    Ok(())
}

/// Settle a finished bulk-write outcome against the cached handle slot.
///
/// Only a disconnect drops the cached handle: the device is gone, so the
/// next write must re-open instead of reusing a dead handle
/// (`ensure_connected` treats a present handle as connected). A stall or a
/// transport error keeps the handle — the device may still be there, and
/// re-claiming the interface would fail while this handle holds it.
fn settle_write<T>(
    slot: &mut Option<T>,
    outcome: Result<(), UsbWriteError>,
) -> Result<(), HalError> {
    match outcome {
        Ok(()) => Ok(()),
        Err(UsbWriteError::Disconnected) => {
            *slot = None;
            Err(HalError::Disconnected)
        }
        Err(UsbWriteError::ZeroProgress { written, total }) => Err(HalError::Protocol(format!(
            "USB bulk transfer stalled after {written} of {total} bytes"
        ))),
        Err(UsbWriteError::OverAcknowledged {
            acknowledged,
            remaining,
        }) => Err(HalError::Protocol(format!(
            "USB bulk transfer acknowledged {acknowledged} bytes with only {remaining} remaining"
        ))),
        Err(UsbWriteError::Usb(msg)) => Err(HalError::Usb(msg)),
    }
}

/// Write `data` through the cached handle in `slot`, settling the slot
/// against the outcome.
///
/// This is the whole body the blocking write task runs, with the bulk
/// transfer itself as a parameter so the not-connected refusal and the
/// disconnect-clears-the-slot rule are testable without USB hardware. A
/// missing handle refuses BEFORE any transfer is attempted: claiming a
/// write happened when no device was ever opened would report a printed
/// receipt that does not exist.
fn write_via_slot<T, F>(slot: &mut Option<T>, data: &[u8], mut write: F) -> Result<(), HalError>
where
    F: FnMut(&mut T, &[u8]) -> Result<usize, rusb::Error>,
{
    let outcome = {
        let handle = slot
            .as_mut()
            .ok_or_else(|| HalError::NotFound("not connected".into()))?;
        write_bulk_all(data, |chunk| write(handle, chunk))
    };
    settle_write(slot, outcome)
}

/// The cut command for the configured cut kind.
///
/// Extracted pure because this driver has no fake-handle seam to
/// observe the bytes `cut()` sends (the serial and TCP twins pin
/// theirs end to end): swapping the two arms passed every test, so a
/// printer configured for a partial cut could sever the receipt
/// fully — or leave a full-cut receipt hanging by a tab — with
/// nothing reporting the difference.
fn cut_command(partial_cut: bool) -> &'static [u8] {
    if partial_cut {
        escpos::CUT_PARTIAL
    } else {
        escpos::CUT_FULL
    }
}

/// A receipt printer driven through a USB bulk OUT endpoint.
pub struct UsbReceiptPrinter {
    handle: Arc<Mutex<Option<rusb::DeviceHandle<rusb::Context>>>>,
    info: DeviceInfo,
    usb_info: UsbDeviceInfo,
    /// Whether to use a partial cut instead of a full cut.
    partial_cut: bool,
}

impl UsbReceiptPrinter {
    /// Attempt to create a driver for the given USB printer info.
    pub fn try_new(info: UsbDeviceInfo) -> Self {
        let device_info = DeviceInfo::new(&info.manufacturer, &info.product, &info.serial);

        Self {
            handle: Arc::new(Mutex::new(None)),
            info: device_info,
            usb_info: info,
            partial_cut: false,
        }
    }

    /// Set whether to use partial cut instead of full cut.
    pub fn with_partial_cut(mut self, partial: bool) -> Self {
        self.partial_cut = partial;
        self
    }

    /// Discover all known USB receipt printers.
    pub fn discover_all() -> Vec<Self> {
        let devices = match crate::transport::usb::probe_printers() {
            Ok(d) => d,
            Err(_) => return Vec::new(),
        };
        devices.into_iter().map(Self::try_new).collect()
    }

    async fn ensure_connected(&self) -> Result<(), HalError> {
        let mut guard = self.handle.lock().await;
        if guard.is_some() {
            return Ok(());
        }
        let handle = crate::transport::usb::open_device(
            self.usb_info.vid,
            self.usb_info.pid,
            self.usb_info.interface_number,
        )?;
        *guard = Some(handle);
        Ok(())
    }

    async fn write_to_endpoint(&self, data: &[u8]) -> Result<(), HalError> {
        if data.len() > escpos::MAX_PRINT_PAYLOAD_BYTES {
            return Err(HalError::Protocol(format!(
                "print payload ({} bytes) exceeds maximum allowable size ({} bytes)",
                data.len(),
                escpos::MAX_PRINT_PAYLOAD_BYTES
            )));
        }

        // Refuse before touching hardware: a printer record with no OUT
        // endpoint can never accept a write, so opening/claiming the
        // device first would hold the interface (and cache the handle)
        // for a write that is guaranteed to fail.
        let ep_out = self
            .usb_info
            .endpoint_out
            .ok_or(HalError::NotFound("no OUT endpoint on printer".into()))?;

        self.ensure_connected().await?;

        let handle_arc = self.handle.clone();

        let data_owned = data.to_vec();
        let timeout = Duration::from_secs(5);

        spawn_blocking(move || {
            let mut guard = handle_arc.blocking_lock();
            write_via_slot(&mut guard, &data_owned, |handle, chunk| {
                handle.write_bulk(ep_out, chunk, timeout)
            })
        })
        .await
        .map_err(|e| HalError::Usb(format!("write_bulk join error: {e}")))?
    }
}

#[async_trait]
impl ReceiptPrinter for UsbReceiptPrinter {
    async fn print_receipt(&self, body: &str) -> Result<(), HalError> {
        let data = escpos::format_receipt(body);
        self.print_raw(&data).await
    }

    async fn print_raw(&self, data: &[u8]) -> Result<(), HalError> {
        self.write_to_endpoint(data).await
    }

    async fn cut(&self) -> Result<(), HalError> {
        // No pre-connect: write_to_endpoint validates (size, endpoint)
        // before ensure_connected, so connecting here would claim the
        // device ahead of a refusal.
        let cut_cmd = cut_command(self.partial_cut);
        self.write_to_endpoint(cut_cmd).await
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[cfg(test)]
#[path = "usb_printer_tests.rs"]
mod tests;

#[test]
fn a_short_bulk_transfer_is_continued_until_the_payload_is_sent() {
    let payload = b"RECEIPT-AND-CUT";
    let mut delivered = Vec::new();
    let mut calls = 0;
    write_bulk_all(payload, |chunk| {
        calls += 1;
        // Each transfer acknowledges at most 4 bytes, like a real short write.
        let n = chunk.len().min(4);
        delivered.extend_from_slice(&chunk[..n]);
        Ok(n)
    })
    .expect("a sequence of short writes must still deliver the whole payload");
    assert_eq!(delivered, payload);
    assert_eq!(calls, 4, "9 bytes in 4-byte transfers is 3 calls, not one");
}

#[test]
fn a_transfer_that_acknowledges_nothing_is_a_stall_not_a_success() {
    let err = write_bulk_all(b"AB", |_| Ok(0)).expect_err("zero progress must not look done");
    assert_eq!(
        err,
        UsbWriteError::ZeroProgress {
            written: 0,
            total: 2
        }
    );
}

#[test]
fn a_vanished_device_mid_transfer_maps_to_disconnected() {
    let mut first = true;
    let err = write_bulk_all(b"ABCDEF", |chunk| {
        if first {
            first = false;
            Ok(2)
        } else {
            let _ = chunk;
            Err(rusb::Error::NoDevice)
        }
    })
    .expect_err("NoDevice must stop the loop");
    assert_eq!(err, UsbWriteError::Disconnected);
}

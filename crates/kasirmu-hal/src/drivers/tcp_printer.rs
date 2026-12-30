/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice B: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean driver — no unwrap/panic/unsafe, sibling tests per convention
next: none | perf: N/A
*/
//! TCP / network receipt printer driver.
//!
//! Implements `ReceiptPrinter` over raw TCP (port 9100). Many POS
//! printers support this directly: Epson TM-i series, Star mC-Print3,
//! Bixolon SRP-350plus, etc. The printer receives the data as-is and
//! interprets it as ESC/POS commands.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::error::HalError;
use crate::traits::printer::ReceiptPrinter;
use crate::transport::tcp;
use crate::types::DeviceInfo;

use super::escpos;

/// A receipt printer driven through a raw TCP (port 9100) connection.
pub struct TcpReceiptPrinter {
    addr: String,
    stream: Arc<Mutex<Option<TcpStream>>>,
    info: DeviceInfo,
    partial_cut: bool,
}

impl TcpReceiptPrinter {
    /// Create a new TCP printer targetting the given address.
    ///
    /// `addr` can be an IP (`"192.168.1.100"`) or hostname
    /// (`"printer.local"`). Port 9100 is used unless specified as
    /// `"host:port"`.
    pub fn new(addr: impl Into<String>, info: DeviceInfo) -> Self {
        Self {
            addr: addr.into(),
            stream: Arc::new(Mutex::new(None)),
            info,
            partial_cut: false,
        }
    }

    /// Set whether to use a partial cut instead of full cut.
    pub fn with_partial_cut(mut self, partial: bool) -> Self {
        self.partial_cut = partial;
        self
    }

    async fn ensure_connected(&self) -> Result<(), HalError> {
        let mut guard = self.stream.lock().await;
        if guard.is_some() {
            return Ok(());
        }

        let stream = tcp::connect(&self.addr).await?;
        *guard = Some(stream);
        Ok(())
    }

    /// Write `data` to the cached stream. If the write fails — which is
    /// the symptom of a stale/dropped connection (printer rebooted,
    /// network blip, idle TCP timeout) — the cached stream is discarded
    /// and a fresh connection is established for a single retry. Without
    /// this the driver is permanently stuck on a dead socket: the next
    /// `ensure_connected` still sees `guard.is_some()` and never
    /// reconnects, so every subsequent print silently fails or errors.
    async fn write_to_stream(&self, data: &[u8]) -> Result<(), HalError> {
        if data.len() > escpos::MAX_PRINT_PAYLOAD_BYTES {
            return Err(HalError::Protocol(format!(
                "print payload ({} bytes) exceeds maximum allowable size ({} bytes)",
                data.len(),
                escpos::MAX_PRINT_PAYLOAD_BYTES
            )));
        }

        let mut guard = self.stream.lock().await;

        // First attempt: write to the cached stream (if any).
        //
        // A failure reports WHICH chunk stopped, so the retry can resume there
        // instead of replaying a payload whose earlier chunks already reached the
        // device. The old code retried from byte zero and dropped the first error,
        // so a half-delivered receipt was duplicated and the real cause lost
        // (`TCP-PARTIAL-WRITE-REPLAYS-PAYLOAD-01`).
        let mut retry_from_chunk = 0usize;
        let mut first_error: Option<HalError> = None;
        if let Some(stream) = guard.as_ref() {
            if cached_stream_is_closed(stream).await {
                // The peer already closed (idle timeout, reboot): writing
                // would succeed into the kernel buffer and the receipt
                // would be silently discarded while reporting success.
                // Treat it as the first failure and reconnect from byte
                // zero — nothing of this payload reached the device.
                first_error = Some(HalError::Disconnected);
                *guard = None;
            }
        }
        if let Some(stream) = guard.as_mut() {
            match tcp::write_chunks(stream, data, 0).await {
                Ok(()) => return Ok(()),
                // A write error likely means the cached connection is
                // dead. Drop it and fall through to reconnect + retry.
                Err((e, failed_chunk)) => {
                    first_error = Some(e);
                    retry_from_chunk = resume_chunk(failed_chunk);
                    *guard = None;
                }
            }
        }

        // Reconnect and retry once from the chunk that failed. A chunk can be
        // partially delivered, so at most one chunk's bytes may repeat — never the
        // whole receipt. A refused reconnect is a consequence of the first
        // failure, not a replacement for it: report the cause.
        let mut stream = match tcp::connect(&self.addr).await {
            Ok(stream) => stream,
            Err(retry_error) => return Err(report_cause(first_error, retry_error)),
        };
        match tcp::write_chunks(&mut stream, data, retry_from_chunk).await {
            Ok(()) => {
                // Cache the healthy stream for future writes.
                *guard = Some(stream);
                Ok(())
            }
            // The retry's error is a consequence of the first; report the cause.
            Err((retry_error, _)) => Err(report_cause(first_error, retry_error)),
        }
    }
}

/// Whether the peer has already closed this stream (FIN or reset
/// already arrived), without consuming anything or waiting: a zero
/// timeout polls readiness once. Data waiting (an unsolicited status
/// byte) or no data both mean the stream may still be alive; only
/// EOF/reset prove it dead. A close still in flight cannot be seen
/// here — that residual is inherent to TCP — but the common case, a
/// printer that closed while idle between receipts, is caught before
/// the payload is written into a dead socket and reported printed.
async fn cached_stream_is_closed(stream: &TcpStream) -> bool {
    let mut byte = [0u8; 1];
    matches!(
        tokio::time::timeout(Duration::ZERO, stream.peek(&mut byte)).await,
        Ok(Ok(0)) | Ok(Err(_))
    )
}

/// The chunk a retry must resume from, given the chunk the first attempt failed on.
///
/// Extracted so the decision is testable without a socket: returning `failed_chunk`
/// is the whole point of the fix — the previous driver called `write_all(data)`
/// again, i.e. resumed from 0, duplicating everything the printer had received
/// (`TCP-PARTIAL-WRITE-REPLAYS-PAYLOAD-01`).
fn resume_chunk(failed_chunk: usize) -> usize {
    failed_chunk
}

/// Which error a failed retry reports: the first one, the retry's, or the retry's.
///
/// When both attempts fail, the first failure is the cause and the second is a
/// consequence (a dead cached socket, then a connection that could not be
/// re-established). The old code discarded the first error entirely.
fn report_cause(first: Option<HalError>, retry: HalError) -> HalError {
    first.unwrap_or(retry)
}

#[async_trait]
impl ReceiptPrinter for TcpReceiptPrinter {
    async fn print_receipt(&self, body: &str) -> Result<(), HalError> {
        let data = escpos::format_receipt(body);
        self.print_raw(&data).await
    }

    async fn print_raw(&self, data: &[u8]) -> Result<(), HalError> {
        if data.len() > escpos::MAX_PRINT_PAYLOAD_BYTES {
            return Err(HalError::Protocol(format!(
                "print payload ({} bytes) exceeds maximum allowable size ({} bytes)",
                data.len(),
                escpos::MAX_PRINT_PAYLOAD_BYTES
            )));
        }
        self.ensure_connected().await?;
        self.write_to_stream(data).await
    }

    async fn cut(&self) -> Result<(), HalError> {
        self.ensure_connected().await?;
        let data = if self.partial_cut {
            escpos::CUT_PARTIAL.to_vec()
        } else {
            escpos::CUT_FULL.to_vec()
        };
        self.write_to_stream(&data).await
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[cfg(test)]
#[path = "tcp_printer_tests.rs"]
mod tests;

#[test]
fn a_retry_resumes_at_the_chunk_that_failed() {
    // The bug was "resume from zero"; these assertions make zero the wrong answer
    // for every index and name the reason.
    for failed in 1..4usize {
        assert_eq!(resume_chunk(failed), failed);
    }
    assert_ne!(
        resume_chunk(2),
        0,
        "replaying the payload from byte zero duplicates the receipt the printer already got"
    );
}

#[test]
fn a_failed_retry_reports_the_first_error_not_the_last() {
    let first = HalError::Disconnected;
    let retry = HalError::Timeout(5_000);
    let cause = report_cause(Some(first), retry);
    assert!(
        matches!(cause, HalError::Disconnected),
        "the first failure is the cause; the retry error is a consequence, got {cause:?}"
    );
    // With no first error (a bare first-ever write) the retry error is all there is.
    let only = report_cause(None, HalError::Timeout(5_000));
    assert!(matches!(only, HalError::Timeout(5_000)));
}

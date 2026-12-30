/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice A: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean
next: none | perf: N/A
*/
//! TCP (raw / port 9100) connection helpers for network receipt printers.
//!
//! Many POS receipt printers (Epson TM-i series, Star mC-Print3, Bixolon)
//! support direct TCP printing on port 9100 ("raw protocol"). Data written
//! to the socket is interpreted as ESC/POS commands.

use std::net::Ipv6Addr;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::error::HalError;

/// Default TCP port for raw ESC/POS printing.
pub const RAW_PORT: u16 = 9100;

/// Default connection timeout in seconds.
pub const CONNECT_TIMEOUT_SECS: u64 = 5;

/// Per-chunk write timeout in seconds: a printer that stops accepting
/// bytes mid-receipt must error, not hang the checkout.
pub const WRITE_TIMEOUT_SECS: u64 = 10;

/// Flush timeout in seconds, after the last chunk is handed over.
pub const FLUSH_TIMEOUT_SECS: u64 = 5;

/// Normalise an operator-supplied printer address to `host:port` form.
///
/// The address comes from a settings field, so the shapes a person
/// actually types must all mean the printer they meant — and the shapes
/// that mean nothing must fail closed instead of dialling somewhere:
///
/// - `"192.168.1.100"`, `"printer.local"` → port [`RAW_PORT`] appended;
/// - `"host:port"` → unchanged; `"host:"` → the default port (a trailing
///   colon is a half-typed custom port, not a different printer);
/// - bare IPv6 `"::1"` and bracketed `"[::1]"` / `"[::1]:port"` → the
///   bracketed form `TcpStream::connect` requires. The old
///   `contains(':')` check passed a bare IPv6 address through untouched,
///   so it could never connect;
/// - surrounding whitespace is trimmed (a pasted address);
/// - `""`, `":9100"` and friends are refused. `""` used to become
///   `":9100"` — an empty host, i.e. this machine — so a blank setting
///   printed to whatever listened on localhost instead of erroring.
fn normalize_addr(addr: &str) -> Result<String, HalError> {
    let addr = addr.trim();
    let invalid =
        |why: &str| HalError::NotFound(format!("invalid printer address {addr:?}: {why}"));

    if addr.is_empty() {
        return Err(invalid("address is empty"));
    }
    if addr.chars().any(char::is_whitespace) {
        return Err(invalid("address contains whitespace"));
    }

    let parse_port = |port: &str| -> Result<u16, HalError> {
        match port.parse::<u16>() {
            Ok(0) | Err(_) => Err(invalid("port is not a number in 1..=65535")),
            Ok(port) => Ok(port),
        }
    };

    // Bracketed IPv6: "[::1]", "[::1]:", "[::1]:9100".
    if let Some(rest) = addr.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return Err(invalid("missing closing bracket"));
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(invalid("bracketed host is not an IPv6 address"));
        }
        return match tail {
            "" | ":" => Ok(format!("[{host}]:{RAW_PORT}")),
            _ => match tail.strip_prefix(':') {
                Some(port) => parse_port(port).map(|port| format!("[{host}]:{port}")),
                None => Err(invalid("expected :port after the closing bracket")),
            },
        };
    }

    // Bare IPv6 has several colons and no port: "::1" means [::1]:9100.
    if addr.matches(':').count() > 1 {
        return addr
            .parse::<Ipv6Addr>()
            .map(|ip| format!("[{ip}]:{RAW_PORT}"))
            .map_err(|_| invalid("not a valid IPv6 address; use [address]:port"));
    }

    match addr.split_once(':') {
        None => Ok(format!("{addr}:{RAW_PORT}")),
        Some((host, port)) => {
            if host.is_empty() {
                return Err(invalid("host is empty"));
            }
            if port.is_empty() {
                return Ok(format!("{host}:{RAW_PORT}"));
            }
            parse_port(port).map(|port| format!("{host}:{port}"))
        }
    }
}

/// Open a TCP connection to a receipt printer at the given address.
///
/// `addr` can be an IP address (`"192.168.1.100"`, `"::1"`,
/// `"[::1]:9100"`) or a hostname (`"printer.local"`). Uses port 9100 by
/// default; specify a custom port with `"host:port"` syntax. See
/// `normalize_addr` for the accepted shapes and the refused ones.
pub async fn connect(addr: &str) -> Result<TcpStream, HalError> {
    let full_addr = normalize_addr(addr)?;

    timeout(
        Duration::from_secs(CONNECT_TIMEOUT_SECS),
        TcpStream::connect(&full_addr),
    )
    .await
    .map_err(|_| HalError::Timeout(CONNECT_TIMEOUT_SECS as u32 * 1000))?
    .map_err(|e| HalError::NotFound(format!("cannot connect to printer at {full_addr}: {e}")))
}

/// Write ESC/POS data to a TCP stream and flush.
pub async fn write_all(stream: &mut TcpStream, data: &[u8]) -> Result<(), HalError> {
    write_chunks(stream, data, 0).await.map_err(|(e, _)| e)
}

/// Classify a socket write failure: a reset/aborted/broken-pipe socket
/// is a disconnected printer, anything else is a plain i/o error.
fn write_error(e: std::io::Error) -> HalError {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
            HalError::Disconnected
        }
        _ => HalError::Io(e),
    }
}

/// The chunk a flush failure must report so a retry resumes correctly.
///
/// Flush failing after every chunk was handed to the socket does not
/// prove the last chunk reached the printer, so the retry must resend
/// it. Reporting the chunk *count* (the old behaviour) made the retry
/// resume past the end of the payload, write nothing, and return Ok —
/// a receipt reported printed that never left the register.
fn flush_failure_index(chunk_count: usize) -> usize {
    chunk_count.saturating_sub(1)
}

/// Write `data` from chunk `start`, reporting which chunk failed.
///
/// The chunk index is what lets a caller resume on a fresh connection instead of
/// replaying the whole payload. `write_all` could only say "failed", so the
/// printer driver's retry resent every byte of a receipt whose first chunk had
/// already reached the device — a duplicated header and, if the payload carried a
/// cut, a cut in the middle of the paper (`TCP-PARTIAL-WRITE-REPLAYS-PAYLOAD-01`).
///
/// `start` must name a chunk that exists (or be 0 for an empty payload):
/// resuming at or past the end is a caller bug and errors instead of
/// writing nothing and reporting success.
pub async fn write_chunks(
    stream: &mut TcpStream,
    data: &[u8],
    start: usize,
) -> Result<(), (HalError, usize)> {
    use tokio::io::AsyncWriteExt;

    let chunk_size = crate::drivers::escpos::DEFAULT_PRINT_CHUNK_SIZE;
    let chunk_count = data.chunks(chunk_size).count();
    if start >= chunk_count.max(1) {
        return Err((
            HalError::Protocol(format!(
                "resume chunk {start} is beyond the payload's {chunk_count} chunk(s)"
            )),
            start,
        ));
    }

    for (index, chunk) in data.chunks(chunk_size).enumerate().skip(start) {
        timeout(
            Duration::from_secs(WRITE_TIMEOUT_SECS),
            stream.write_all(chunk),
        )
        .await
        .map_err(|_| (HalError::Timeout(WRITE_TIMEOUT_SECS as u32 * 1000), index))?
        .map_err(|e| (write_error(e), index))?;
    }

    timeout(Duration::from_secs(FLUSH_TIMEOUT_SECS), stream.flush())
        .await
        .map_err(|_| {
            (
                HalError::Timeout(FLUSH_TIMEOUT_SECS as u32 * 1000),
                flush_failure_index(chunk_count),
            )
        })?
        .map_err(|e| (HalError::Io(e), flush_failure_index(chunk_count)))?;

    Ok(())
}

#[cfg(test)]
#[path = "tcp_tests.rs"]
mod tests;

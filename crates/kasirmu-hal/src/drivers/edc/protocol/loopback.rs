/*
last audited 2026-09-29 by Antigravity
crate: kasirmu-hal | status: NEW | lint: CLEAN
findings: concrete implementation of ProtocolCodec for the loopback terminal simulator.
Implements standard POS binary framing with STX, length, command, payload, ETX, and LRC checksum.
Validates frame boundaries, truncation, and corruption to allow realistic protocol simulation before
vendor-specific binaries arrive.
next: vendor-specific codecs (pax, ingenico, verifone)
perf: zero-copy where possible; stack-allocated headers
*/
//! Loopback EDC protocol codec with standard POS binary framing.
//!
//! Real EDC terminals communicate over serial/USB/network using binary
//! framing on top of transaction data. This module provides a complete,
//! fully functional [`ProtocolCodec`] implementation for the loopback simulator:
//!
//! ```text
//! +------+--------+--------+-----+---------------+------+-----+
//! | STX  | LEN_HI | LEN_LO | CMD | PAYLOAD ...   | ETX  | LRC |
//! | 0x02 | 1 byte | 1 byte | 1 B | N bytes       | 0x03 | 1 B |
//! +------+--------+--------+-----+---------------+------+-----+
//! ```
//!
//! where:
//! - `STX` (0x02): Start of text.
//! - `LEN`: 2-byte big-endian length of the body (`CMD + PAYLOAD + ETX`).
//! - `CMD`: 1-byte command identifier (e.g. 0x01 = Sale, 0x81 = Sale Response).
//! - `PAYLOAD`: Command-specific payload.
//! - `ETX` (0x03): End of text.
//! - `LRC`: Longitudinal Redundancy Check — XOR of all bytes from `CMD` up to and
//!   including `ETX`.

use kasirmu_core::Money;

use super::{ProtocolCodec, ProtocolMessage};
use crate::error::HalError;

/// Start-of-text marker for POS framing.
pub const STX: u8 = 0x02;
/// End-of-text marker for POS framing.
pub const ETX: u8 = 0x03;

/// Sale request command byte.
pub const CMD_SALE_REQ: u8 = 0x01;
/// Refund request command byte.
pub const CMD_REFUND_REQ: u8 = 0x02;
/// Void request command byte.
pub const CMD_VOID_REQ: u8 = 0x03;
/// Status request command byte.
pub const CMD_STATUS_REQ: u8 = 0x00;

/// Status response command byte.
pub const CMD_STATUS_RESP: u8 = 0x80;
/// Sale response command byte.
pub const CMD_SALE_RESP: u8 = 0x81;
/// Refund response command byte.
pub const CMD_REFUND_RESP: u8 = 0x82;
/// Void response command byte.
pub const CMD_VOID_RESP: u8 = 0x83;

/// A fully functional protocol codec for loopback and simulator terminals.
#[derive(Debug, Clone, Copy, Default)]
pub struct LoopbackCodec;

impl LoopbackCodec {
    /// Calculate the Longitudinal Redundancy Check (LRC) over a slice of bytes.
    ///
    /// Computes the cumulative bitwise XOR of all input bytes.
    #[must_use]
    pub fn calculate_lrc(bytes: &[u8]) -> u8 {
        bytes.iter().fold(0u8, |acc, &b| acc ^ b)
    }

    /// Largest payload the u16 body-length field can frame
    /// (`CMD + PAYLOAD + ETX <= u16::MAX`).
    pub const MAX_PAYLOAD_LEN: usize = u16::MAX as usize - 2;

    /// Construct a complete framed packet with STX, Length, Body (CMD + Payload + ETX), and LRC.
    ///
    /// # Panics
    /// Panics if `payload` exceeds [`Self::MAX_PAYLOAD_LEN`]: truncating
    /// the length field would emit a corrupt frame the peer misparses,
    /// which is worse than failing loudly in the simulator helpers that
    /// use this. The fallible [`ProtocolCodec`] encode methods refuse
    /// oversize payloads with an error instead.
    #[must_use]
    pub fn encode_frame(cmd: u8, payload: &[u8]) -> Vec<u8> {
        assert!(
            payload.len() <= Self::MAX_PAYLOAD_LEN,
            "payload exceeds loopback frame capacity: {} > {}",
            payload.len(),
            Self::MAX_PAYLOAD_LEN
        );
        let mut body = Vec::with_capacity(1 + payload.len() + 1);
        body.push(cmd);
        body.extend_from_slice(payload);
        body.push(ETX);

        // INVARIANT: the assert above bounds body.len() to u16::MAX.
        let len = body.len() as u16;
        let lrc = Self::calculate_lrc(&body);

        let mut frame = Vec::with_capacity(1 + 2 + body.len() + 1);
        frame.push(STX);
        frame.extend_from_slice(&len.to_be_bytes());
        frame.extend_from_slice(&body);
        frame.push(lrc);
        frame
    }

    /// Encode an approved sale response frame for testing and simulation.
    #[must_use]
    pub fn encode_sale_approved(
        transaction_id: &str,
        auth_code: &str,
        card_scheme: &str,
        card_last4: &str,
    ) -> Vec<u8> {
        let payload = format!("00|{transaction_id}|{auth_code}|{card_scheme}|{card_last4}");
        Self::encode_frame(CMD_SALE_RESP, payload.as_bytes())
    }

    /// Encode a declined sale response frame for testing and simulation.
    #[must_use]
    pub fn encode_sale_declined(reason: &str) -> Vec<u8> {
        let payload = format!("05|{reason}");
        Self::encode_frame(CMD_SALE_RESP, payload.as_bytes())
    }

    /// Encode a hardware fault error frame for testing and simulation.
    #[must_use]
    pub fn encode_error(code: u32, message: &str) -> Vec<u8> {
        let payload = format!("99|{code}|{message}");
        Self::encode_frame(CMD_SALE_RESP, payload.as_bytes())
    }

    /// Encode a ready status response frame.
    #[must_use]
    pub fn encode_ready() -> Vec<u8> {
        Self::encode_frame(CMD_STATUS_RESP, b"READY")
    }
}

impl ProtocolCodec for LoopbackCodec {
    fn vendor(&self) -> &'static str {
        "loopback"
    }

    fn encode_sale(&self, amount: Money, reference: &str) -> Result<Vec<u8>, HalError> {
        validate_amount(amount)?;
        validate_field("reference", reference)?;
        let payload = format!("{}|{}", amount.minor_units, reference);
        encode_checked(CMD_SALE_REQ, payload.as_bytes())
    }

    fn encode_refund(&self, amount: Money, transaction_id: &str) -> Result<Vec<u8>, HalError> {
        validate_amount(amount)?;
        validate_field("transaction_id", transaction_id)?;
        let payload = format!("{}|{}", amount.minor_units, transaction_id);
        encode_checked(CMD_REFUND_REQ, payload.as_bytes())
    }

    fn encode_void(&self, transaction_id: &str) -> Result<Vec<u8>, HalError> {
        validate_field("transaction_id", transaction_id)?;
        encode_checked(CMD_VOID_REQ, transaction_id.as_bytes())
    }

    fn decode(&self, wire_data: &[u8]) -> Result<ProtocolMessage, HalError> {
        if wire_data.len() < 6 {
            return Err(HalError::Protocol(format!(
                "loopback frame too short: minimum 6 bytes required, got {}",
                wire_data.len()
            )));
        }

        if wire_data[0] != STX {
            return Err(HalError::Protocol(format!(
                "invalid loopback framing: expected STX (0x02), got 0x{:02X}",
                wire_data[0]
            )));
        }

        let body_len = u16::from_be_bytes([wire_data[1], wire_data[2]]) as usize;
        let expected_total_len = 1 + 2 + body_len + 1; // STX + LEN + BODY + LRC

        if wire_data.len() < expected_total_len {
            return Err(HalError::Protocol(format!(
                "loopback frame truncated: expected {expected_total_len} bytes, got {}",
                wire_data.len()
            )));
        }
        // Exact length only: trailing bytes are a second frame or line
        // noise, and silently dropping them would let a concatenated
        // approval ride unexamined behind the frame that was checked.
        if wire_data.len() > expected_total_len {
            return Err(HalError::Protocol(format!(
                "loopback frame has {} trailing byte(s) after LRC",
                wire_data.len() - expected_total_len
            )));
        }
        // Invariant from here on: total length >= 6 (floor above) and
        // exactly 4 + body_len, so body_len >= 2 — the body always holds
        // at least CMD + ETX and the payload slice below cannot panic
        // on a degenerate 0/1-byte body.

        let body = &wire_data[3..3 + body_len];
        if body.is_empty() || body[body.len() - 1] != ETX {
            return Err(HalError::Protocol(
                "invalid loopback framing: body does not terminate with ETX (0x03)".into(),
            ));
        }

        let received_lrc = wire_data[3 + body_len];
        let calculated_lrc = Self::calculate_lrc(body);
        if received_lrc != calculated_lrc {
            return Err(HalError::Protocol(format!(
                "loopback LRC checksum mismatch: expected 0x{calculated_lrc:02X}, got 0x{received_lrc:02X}"
            )));
        }

        let cmd = body[0];
        let payload_bytes = &body[1..body.len() - 1]; // strip CMD and ETX
        let payload_str = std::str::from_utf8(payload_bytes)
            .map_err(|e| HalError::Protocol(format!("loopback payload is not valid UTF-8: {e}")))?;

        match cmd {
            // Only the exact READY payload means the terminal is idle;
            // any other status payload must not read as Ready.
            CMD_STATUS_RESP if payload_str == "READY" => Ok(ProtocolMessage::Ready),
            CMD_STATUS_RESP => Err(HalError::Protocol(
                "loopback status response payload is not READY".into(),
            )),
            CMD_SALE_RESP | CMD_REFUND_RESP | CMD_VOID_RESP => {
                // Split off the status code only: the remainder may
                // legitimately contain '|' (a decline reason, a fault
                // message), and splitting it all would truncate it.
                let (status, rest) = match payload_str.split_once('|') {
                    Some((status, rest)) => (status, Some(rest)),
                    None => (payload_str, None),
                };
                match status {
                    "00" => {
                        let parts: Vec<&str> = rest.unwrap_or("").split('|').collect();
                        // id + auth are mandatory and non-blank: an
                        // authorised record without them cannot be
                        // captured or reconciled. More than the four
                        // known fields means a delimiter was injected
                        // into a field; refuse rather than drop data.
                        let field = |i: usize| parts.get(i).copied().unwrap_or("");
                        if parts.len() > 4
                            || field(0).trim().is_empty()
                            || field(1).trim().is_empty()
                        {
                            return Err(HalError::Protocol(
                                "loopback authorised response lacks a transaction id / auth code"
                                    .into(),
                            ));
                        }
                        let optional = |i: usize| {
                            parts
                                .get(i)
                                .copied()
                                .filter(|s| !s.trim().is_empty())
                                .map(str::to_owned)
                        };
                        Ok(ProtocolMessage::Authorised {
                            transaction_id: field(0).to_owned(),
                            auth_code: field(1).to_owned(),
                            card_scheme: optional(2),
                            card_last4: optional(3),
                        })
                    }
                    "05" => Ok(ProtocolMessage::Declined {
                        reason: rest.filter(|r| !r.trim().is_empty()).map(str::to_owned),
                    }),
                    "99" => {
                        let (code_str, message) =
                            rest.and_then(|r| r.split_once('|')).unwrap_or(("", ""));
                        let code = code_str.parse::<u32>().map_err(|_| {
                            HalError::Protocol(
                                "loopback error response has no parseable fault code".into(),
                            )
                        })?;
                        if message.trim().is_empty() {
                            return Err(HalError::Protocol(
                                "loopback error response has no fault message".into(),
                            ));
                        }
                        Ok(ProtocolMessage::Error {
                            code,
                            message: message.to_owned(),
                        })
                    }
                    // An empty payload carries no status code at all —
                    // malformed, not merely unrecognised.
                    "" => Err(HalError::Protocol(
                        "loopback response payload is empty".into(),
                    )),
                    _ => Ok(ProtocolMessage::Raw(wire_data.to_vec())),
                }
            }
            _ => Ok(ProtocolMessage::Raw(wire_data.to_vec())),
        }
    }
}

/// Refuse a non-positive amount: a sale/refund of zero or less is a
/// caller bug, and framing it would let the terminal decide what it means.
fn validate_amount(amount: Money) -> Result<(), HalError> {
    if amount.minor_units <= 0 {
        return Err(HalError::Protocol(format!(
            "loopback amount must be positive, got {} minor units",
            amount.minor_units
        )));
    }
    Ok(())
}

/// Refuse a field that decoding would reject or misread: blank, or
/// carrying the '|' delimiter / framing control bytes, which would shift
/// every following field (delimiter injection).
fn validate_field(name: &str, value: &str) -> Result<(), HalError> {
    if value.trim().is_empty() || value.chars().any(|c| c == '|' || c.is_control()) {
        return Err(HalError::Protocol(format!(
            "loopback {name} is blank or contains a delimiter/control character"
        )));
    }
    Ok(())
}

/// Frame a payload, refusing one the u16 length field cannot describe
/// instead of truncating the length into a corrupt frame.
fn encode_checked(cmd: u8, payload: &[u8]) -> Result<Vec<u8>, HalError> {
    if payload.len() > LoopbackCodec::MAX_PAYLOAD_LEN {
        return Err(HalError::Protocol(format!(
            "loopback payload of {} bytes exceeds frame capacity {}",
            payload.len(),
            LoopbackCodec::MAX_PAYLOAD_LEN
        )));
    }
    Ok(LoopbackCodec::encode_frame(cmd, payload))
}

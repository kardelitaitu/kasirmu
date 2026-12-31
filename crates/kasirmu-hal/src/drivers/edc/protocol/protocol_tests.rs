//! EDC protocol codecs — stub coverage.
//!
//! The codecs carry no logic until the real vendor framing lands, so these
//! tests pin the two things that are load-bearing today: the vendor names
//! the transport layer keys off, and the fail-closed contract that stops an
//! unimplemented codec from ever looking like a decoded approval.

use kasirmu_core::{Currency, Money};

use super::ingenico::IngenicoCodec;
use super::pax::PaxCodec;
use super::verifone::VerifoneCodec;
use super::{ProtocolCodec, ProtocolMessage};

fn usd(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "USD".parse::<Currency>().unwrap(),
    }
}

#[test]
fn vendor_names_are_stable() {
    // The transport and the edc_terminals table both key off these.
    assert_eq!(IngenicoCodec.vendor(), "ingenico");
    assert_eq!(VerifoneCodec.vendor(), "verifone");
    assert_eq!(PaxCodec.vendor(), "pax");
}

#[test]
fn every_codec_method_fails_closed() {
    let codecs: Vec<&dyn ProtocolCodec> = vec![&IngenicoCodec, &PaxCodec, &VerifoneCodec];
    for codec in codecs {
        let vendor = codec.vendor();

        let sale = codec.encode_sale(usd(1000), "ref-1");
        assert!(
            matches!(sale, Err(crate::error::HalError::Unsupported(_))),
            "{vendor}.encode_sale must not succeed while stubbed"
        );

        let refund = codec.encode_refund(usd(1000), "txn-1");
        assert!(
            matches!(refund, Err(crate::error::HalError::Unsupported(_))),
            "{vendor}.encode_refund must not succeed while stubbed"
        );

        let void = codec.encode_void("txn-1");
        assert!(
            matches!(void, Err(crate::error::HalError::Unsupported(_))),
            "{vendor}.encode_void must not succeed while stubbed"
        );

        let decoded = codec.decode(&[0x00, 0x01, 0x02]);
        assert!(
            matches!(decoded, Err(crate::error::HalError::Unsupported(_))),
            "{vendor}.decode must not succeed while stubbed"
        );
    }
}

#[test]
fn stub_error_names_the_vendor_and_method() {
    let err = PaxCodec.encode_void("txn-9").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("pax"), "vendor missing from: {msg}");
    assert!(msg.contains("encode_void"), "method missing from: {msg}");
}

#[test]
fn protocol_message_variants_hold_their_payloads() {
    // The state machine a real driver will build reads these fields, so
    // pin the shape now rather than after three vendors depend on it.
    let msg = ProtocolMessage::Authorised {
        transaction_id: "txn-1".into(),
        auth_code: "001234".into(),
        card_scheme: Some("VISA".into()),
        card_last4: Some("1111".into()),
    };
    match msg {
        ProtocolMessage::Authorised {
            transaction_id,
            auth_code,
            card_scheme,
            card_last4,
        } => {
            assert_eq!(transaction_id, "txn-1");
            assert_eq!(auth_code, "001234");
            assert_eq!(card_scheme.as_deref(), Some("VISA"));
            assert_eq!(card_last4.as_deref(), Some("1111"));
        }
        other => panic!("expected Authorised, got {other:?}"),
    }

    assert!(matches!(
        ProtocolMessage::Raw(vec![0x01, 0x02]),
        ProtocolMessage::Raw(_)
    ));
}

// ── Loopback codec decode hardening (HAL-1) ─────────────────────────────
//
// The loopback codec is the only non-stub codec, so its decoder is the
// reference for what "fail closed" means on the wire: a malformed frame
// must never decode as an approval, a ready terminal, or a fabricated
// fault — and must never panic on attacker/terminal-controlled lengths.

use super::LoopbackCodec;
use super::loopback::{CMD_REFUND_RESP, CMD_SALE_RESP, CMD_STATUS_RESP, CMD_VOID_RESP, ETX, STX};
use crate::error::HalErrorKind;

fn assert_protocol<T>(result: Result<T, crate::error::HalError>) {
    match result {
        Err(e) => assert_eq!(e.kind(), HalErrorKind::Protocol, "wrong kind: {e:?}"),
        Ok(_) => panic!("expected Protocol error, got Ok"),
    }
}

/// A body of length 1 is just ETX: no command byte exists. The decoder
/// must refuse it, not slice `body[1..0]` and panic.
#[test]
fn decode_rejects_degenerate_body_lengths_without_panicking() {
    let codec = LoopbackCodec;
    // STX, LEN=1, body=[ETX], LRC=ETX, one pad byte to reach the 6-byte floor.
    assert_protocol(codec.decode(&[STX, 0, 1, ETX, ETX, 0]));
    // STX, LEN=0: no body at all.
    assert_protocol(codec.decode(&[STX, 0, 0, ETX, ETX, 0]));
    // Body = CMD + ETX with an empty payload is not an approval either.
    assert_protocol(codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, b"")));
}

/// Bytes after the LRC are a second frame or line noise; silently
/// dropping them lets a concatenated approval ride behind a decline.
#[test]
fn decode_rejects_trailing_bytes_after_lrc() {
    let codec = LoopbackCodec;
    let mut frame = LoopbackCodec::encode_sale_declined("no");
    frame.extend_from_slice(&LoopbackCodec::encode_sale_approved(
        "T1", "A1", "Visa", "4242",
    ));
    assert_protocol(codec.decode(&frame));

    let mut frame = LoopbackCodec::encode_ready();
    frame.push(0x00);
    assert_protocol(codec.decode(&frame));
}

/// An authorised response with no transaction id or no auth code is not
/// an authorisation a caller can capture or reconcile.
#[test]
fn decode_rejects_authorised_with_blank_id_or_auth() {
    let codec = LoopbackCodec;
    for payload in [
        &b"00"[..],
        b"00||AUTH1",
        b"00|TXN-1|",
        b"00|   |AUTH1",
        b"00|TXN-1|  ",
        // A sixth field means a delimiter was injected into a field;
        // dropping it silently rewrites the record.
        b"00|TXN-1|AUTH1|Visa|4242|EXTRA",
    ] {
        assert_protocol(codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, payload)));
    }
}

/// Only the exact READY payload means ready; any other status payload
/// (busy, fault, empty) must not read as an idle terminal.
#[test]
fn decode_ready_requires_exact_ready_payload() {
    let codec = LoopbackCodec;
    for payload in [&b""[..], b"BUSY", b"READYX", b"ready", b" READY"] {
        assert_protocol(codec.decode(&LoopbackCodec::encode_frame(CMD_STATUS_RESP, payload)));
    }
    assert!(matches!(
        codec.decode(&LoopbackCodec::encode_ready()),
        Ok(ProtocolMessage::Ready)
    ));
}

/// An error frame whose code does not parse must not be reported with a
/// fabricated code, and a fault with no message is not a diagnosis.
#[test]
fn decode_error_rejects_unparseable_code_or_blank_message() {
    let codec = LoopbackCodec;
    for payload in [&b"99|abc|boom"[..], b"99||boom", b"99|7|", b"99|7", b"99"] {
        assert_protocol(codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, payload)));
    }
    // Delimiters inside the message are part of the message.
    match codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, b"99|7|a|b")) {
        Ok(ProtocolMessage::Error { code, message }) => {
            assert_eq!(code, 7);
            assert_eq!(message, "a|b");
        }
        other => panic!("expected Error, got {other:?}"),
    }
}

/// A decline reason may contain the delimiter; it must survive whole,
/// and an absent/blank reason is `None`, not an empty string.
#[test]
fn decode_declined_preserves_reason_and_blanks_to_none() {
    let codec = LoopbackCodec;
    match codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, b"05|a|b")) {
        Ok(ProtocolMessage::Declined { reason }) => assert_eq!(reason.as_deref(), Some("a|b")),
        other => panic!("expected Declined, got {other:?}"),
    }
    for payload in [&b"05"[..], b"05|", b"05|   "] {
        match codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, payload)) {
            Ok(ProtocolMessage::Declined { reason }) => assert_eq!(reason, None),
            other => panic!("expected Declined, got {other:?}"),
        }
    }
}

/// Unknown commands stay `Raw` (the documented caller-interprets seam) —
/// crucially, never `Authorised` or `Ready`.
#[test]
fn decode_unknown_command_is_raw_never_an_approval() {
    let codec = LoopbackCodec;
    let frame = LoopbackCodec::encode_frame(0x7F, b"00|TXN-1|AUTH1");
    assert!(matches!(codec.decode(&frame), Ok(ProtocolMessage::Raw(_))));
    let frame = LoopbackCodec::encode_frame(CMD_SALE_RESP, b"51|insufficient");
    assert!(matches!(codec.decode(&frame), Ok(ProtocolMessage::Raw(_))));
}

/// Encoding must refuse what decoding would reject or misread: a
/// non-positive amount, a blank identifier, or a field carrying the
/// delimiter / framing control bytes (delimiter injection shifts every
/// following field).
#[test]
fn encode_rejects_non_positive_amounts_and_injectable_fields() {
    let codec = LoopbackCodec;
    assert_protocol(codec.encode_sale(usd(0), "INV-1"));
    assert_protocol(codec.encode_sale(usd(-500), "INV-1"));
    assert_protocol(codec.encode_refund(usd(0), "TXN-1"));
    assert_protocol(codec.encode_refund(usd(-1), "TXN-1"));
    for bad in ["", "   ", "INV|1", "INV\n1", "INV\u{3}1", "INV\u{2}1"] {
        assert_protocol(codec.encode_sale(usd(100), bad));
        assert_protocol(codec.encode_refund(usd(100), bad));
        assert_protocol(codec.encode_void(bad));
    }
    // The well-formed forms still encode.
    assert!(codec.encode_sale(usd(100), "INV-1").is_ok());
    assert!(codec.encode_refund(usd(100), "TXN-1").is_ok());
    assert!(codec.encode_void("TXN-1").is_ok());
}

/// The length field is u16 over CMD+PAYLOAD+ETX, so a payload over
/// 65533 bytes cannot be framed. Truncating the length would emit a
/// corrupt frame the peer misparses; refuse instead, at the boundary.
#[test]
fn encode_rejects_payload_beyond_u16_frame_capacity() {
    let codec = LoopbackCodec;
    // Payload is "100|" + reference: 4 + 65529 = 65533 is the maximum.
    let at_capacity = "R".repeat(65_529);
    let frame = codec
        .encode_sale(usd(100), &at_capacity)
        .expect("payload at capacity encodes");
    assert_eq!(&frame[1..3], &[0xFF, 0xFF], "body length is u16::MAX");

    let over_capacity = "R".repeat(65_530);
    assert_protocol(codec.encode_sale(usd(100), &over_capacity));
    assert_protocol(codec.encode_void(&"T".repeat(65_534)));
}

/// The infallible frame builder used by the simulator helpers must not
/// silently truncate an oversize payload either.
#[test]
#[should_panic(expected = "payload exceeds loopback frame capacity")]
fn encode_frame_panics_rather_than_truncating_oversize_payload() {
    let _ = LoopbackCodec::encode_frame(CMD_SALE_RESP, &vec![b'a'; 65_534]);
}

// ── Mutation pins (2026-12-31) ──────────────────────────────────────────
//
// Manual mutation of loopback.rs left 12 survivors in the scoped suite:
// the exact request command bytes / payload order / amount, the exact
// LRC value (encode and decode share the helper, so a wrong LRC was
// self-consistent), the ETX terminator check, the 6-byte floor, blank
// optional authorised fields, and refund/void response decoding. The
// pins below kill each survivor with literal wire bytes or the exact
// decoded variant.

/// A sale framed as a refund (or with the amount altered / fields
/// swapped) moves money the wrong way; pin the whole frame byte for
/// byte, LRC included, for every request kind.
#[test]
fn encode_requests_pin_exact_wire_bytes() {
    let codec = LoopbackCodec;
    assert_eq!(
        codec.encode_sale(usd(12345), "INV-1").unwrap().as_slice(),
        b"\x02\x00\x0d\x0112345|INV-1\x03\x02"
    );
    assert_eq!(
        codec.encode_refund(usd(500), "TXN-9").unwrap().as_slice(),
        b"\x02\x00\x0b\x02500|TXN-9\x03\x1e"
    );
    assert_eq!(
        codec.encode_void("TXN-9").unwrap().as_slice(),
        b"\x02\x00\x07\x03TXN-9\x03\x56"
    );
    assert_eq!(
        LoopbackCodec::encode_ready().as_slice(),
        b"\x02\x00\x07\x80READY\x03\xc8"
    );
}

/// The body must terminate with ETX even when the LRC over the
/// (unterminated) body is correct — otherwise a frame whose payload
/// swallowed the terminator decodes as an approval.
#[test]
fn decode_rejects_frame_without_etx_even_with_valid_lrc() {
    let codec = LoopbackCodec;
    let mut body = vec![CMD_SALE_RESP];
    body.extend_from_slice(b"00|TXN-1|AUTH1");
    body.push(0x04); // not ETX
    let mut frame = vec![STX, 0, body.len() as u8];
    frame.extend_from_slice(&body);
    frame.push(LoopbackCodec::calculate_lrc(&body));
    assert_protocol(codec.decode(&frame));
}

/// The 6-byte floor is load-bearing: a 5-byte frame claiming a 1-byte
/// ETX-only body has no command byte and must refuse, not panic
/// slicing the payload.
#[test]
fn decode_rejects_five_byte_frame_without_panicking() {
    let codec = LoopbackCodec;
    assert_protocol(codec.decode(&[STX, 0, 1, ETX, ETX]));
}

/// Absent or blank card scheme / last4 are `None`, never `Some("")` —
/// a blank scheme on the authorised record reads as reported data.
#[test]
fn decode_authorised_blank_or_absent_optional_fields_are_none() {
    let codec = LoopbackCodec;
    for payload in [
        &b"00|TXN-1|AUTH1"[..],
        b"00|TXN-1|AUTH1||",
        b"00|TXN-1|AUTH1|  | ",
    ] {
        match codec.decode(&LoopbackCodec::encode_frame(CMD_SALE_RESP, payload)) {
            Ok(ProtocolMessage::Authorised {
                transaction_id,
                auth_code,
                card_scheme,
                card_last4,
            }) => {
                assert_eq!(transaction_id, "TXN-1");
                assert_eq!(auth_code, "AUTH1");
                assert_eq!(card_scheme, None);
                assert_eq!(card_last4, None);
            }
            other => panic!("expected Authorised, got {other:?}"),
        }
    }
    match codec.decode(&LoopbackCodec::encode_frame(
        CMD_SALE_RESP,
        b"00|TXN-1|AUTH1|Visa|",
    )) {
        Ok(ProtocolMessage::Authorised {
            card_scheme,
            card_last4,
            ..
        }) => {
            assert_eq!(card_scheme.as_deref(), Some("Visa"));
            assert_eq!(card_last4, None);
        }
        other => panic!("expected Authorised, got {other:?}"),
    }
}

/// Refund and void responses carry the same status payloads as sale
/// responses; decoding them as `Raw` would leave a refund approval
/// unrecognised by the caller's state machine.
#[test]
fn decode_refund_and_void_responses_like_sale() {
    let codec = LoopbackCodec;
    for cmd in [CMD_REFUND_RESP, CMD_VOID_RESP] {
        match codec.decode(&LoopbackCodec::encode_frame(
            cmd,
            b"00|TXN-2|AUTH2|Visa|4242",
        )) {
            Ok(ProtocolMessage::Authorised {
                transaction_id,
                auth_code,
                card_scheme,
                card_last4,
            }) => {
                assert_eq!(transaction_id, "TXN-2");
                assert_eq!(auth_code, "AUTH2");
                assert_eq!(card_scheme.as_deref(), Some("Visa"));
                assert_eq!(card_last4.as_deref(), Some("4242"));
            }
            other => panic!("cmd {cmd:#04x}: expected Authorised, got {other:?}"),
        }
        match codec.decode(&LoopbackCodec::encode_frame(cmd, b"05|already voided")) {
            Ok(ProtocolMessage::Declined { reason }) => {
                assert_eq!(reason.as_deref(), Some("already voided"));
            }
            other => panic!("cmd {cmd:#04x}: expected Declined, got {other:?}"),
        }
        match codec.decode(&LoopbackCodec::encode_frame(cmd, b"99|7|jammed")) {
            Ok(ProtocolMessage::Error { code, message }) => {
                assert_eq!(code, 7);
                assert_eq!(message, "jammed");
            }
            other => panic!("cmd {cmd:#04x}: expected Error, got {other:?}"),
        }
    }
}

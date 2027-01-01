//! Stripe and Square webhook signature verification: the constant-time
//! HMAC-SHA256 checks (CS-1) with their replay/freshness windows (CS-2 for
//! Stripe's timestamp, the signed `created_at` for Square), plus the
//! hand-rolled base64 decoder Square's signature header needs. Moved
//! verbatim out of `webhooks` so the parent stays under the per-file line
//! budget; the handlers, subscription lifecycle and shared payment helpers
//! stay in the parent, and Midtrans keeps its own verifier in
//! `webhooks::midtrans`.
//!
//! Only the two verifiers are named by the parent's handlers, so they are
//! `pub(super)` and nothing is re-exported; `decode_base64` is reached from
//! `webhooks_tests.rs` through the parent's `#[cfg(test)]` import.

use hmac::{KeyInit, Mac};

use super::HmacSha256;

/// Verify a Stripe webhook signature.
///
/// Stripe sends `Stripe-Signature: t=<timestamp>,v1=<signature>`.
/// The signature is HMAC-SHA256 of `<timestamp>.<payload>`.
/// See: <https://docs.stripe.com/webhooks/signatures>
pub(super) fn verify_stripe_signature(
    payload: &[u8],
    signature_header: &str,
    secret: &str,
) -> bool {
    // Parse the signature header: t=...,v1=...
    // During secret rotation Stripe keeps the old secret active
    // alongside the new one and sends one `v1` per active secret;
    // the delivery is genuine when ANY `v1` matches the configured
    // secret. Keeping only the last `v1` refused every genuine
    // delivery for whichever secret signed first, retries included.
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in signature_header.split(',') {
        if let Some((key, value)) = part.split_once('=') {
            match key.trim() {
                // Exactly one `t`: Stripe duplicates `v1` during secret
                // rotation, never `t`, and the timestamp is both the
                // freshness input and part of the signed preimage. A
                // second `t=` is an ambiguous header -- last-wins would
                // silently pick which timestamp freshness and the HMAC
                // are judged against, a parser differential against any
                // other reader of the header. Refuse it outright.
                "t" => {
                    if timestamp.is_some() {
                        return false;
                    }
                    timestamp = Some(value.trim());
                }
                "v1" => signatures.push(value.trim()),
                _ => {}
            }
        }
    }

    let Some(ts) = timestamp else {
        return false;
    };
    if signatures.is_empty() {
        return false;
    }

    // CS-2 fix: reject stale timestamps (Stripe guidance: ±5 minutes) so a
    // captured valid payload+signature cannot be replayed indefinitely once
    // its idempotency row has been pruned.
    let ts_unix: i64 = match ts.parse() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    // `abs_diff`, not `(now - ts).abs()`: `ts` is attacker-controlled
    // and parsed before the HMAC check, and the release profile sets
    // overflow-checks = true, so an extreme `t=` panicked the handler
    // instead of refusing as stale.
    if now_unix.abs_diff(ts_unix) > 300 {
        return false;
    }

    // Build the signed payload: timestamp + "." + raw body
    let mut signed_bytes = Vec::with_capacity(ts.len() + 1 + payload.len());
    signed_bytes.extend_from_slice(ts.as_bytes());
    signed_bytes.push(b'.');
    signed_bytes.extend_from_slice(payload);

    // Compute expected HMAC
    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(&signed_bytes);

    // CS-1 fix: verify in constant time against the RAW bytes via
    // `verify_slice` instead of comparing hex strings with `==` (a
    // short-circuiting compare is a timing oracle on internet-facing
    // endpoints). Hex decoding also validates the signature format.
    // A malformed sibling `v1` is skipped, never a veto: it simply is
    // not the signature our secret produced.
    signatures.iter().any(|sig| {
        hex::decode(sig).is_ok_and(|provided| mac.clone().verify_slice(&provided).is_ok())
    })
}

/// Verify a Square webhook signature.
///
/// Square sends `x-square-hmacsha256-signature: <base64 signature>`: the
/// base64-encoded HMAC-SHA256 of `notification_url + raw_body` — no
/// separators and no timestamp in the preimage (the previous
/// `<url>.<body>.<timestamp>` hex scheme matched no Square delivery, so
/// genuine events could never verify).
/// See: <https://developer.squareup.com/docs/webhooks/step-verify>
///
/// Freshness is enforced separately against the event `created_at`
/// inside the signed body (CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01): a
/// captured delivery must not stay valid forever.
pub(super) fn verify_square_signature(
    payload: &[u8],
    signature_header: &str,
    webhook_url: &str,
    secret: &str,
    timestamp: &str,
) -> bool {
    let signed_at = match chrono::DateTime::parse_from_rfc3339(timestamp) {
        Ok(at) => at.timestamp(),
        Err(_) => return false,
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if now_unix.abs_diff(signed_at) > 300 {
        return false;
    }

    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(webhook_url.as_bytes());
    mac.update(payload);

    // CS-1 discipline: constant-time verification against the raw bytes.
    // Hand-rolled base64 decode: cloud-server has no base64 dependency and
    // adding one would churn the shared Cargo.lock for 30 lines.
    let Some(provided) = decode_base64(signature_header.trim()) else {
        return false;
    };
    mac.verify_slice(&provided).is_ok()
}

/// Minimal standard-alphabet base64 decoder (padding required, whitespace
/// refused). Returns `None` on any malformed input.
pub(super) fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    // Padding is trailing-only, in the final quartet: an `=` followed by
    // data (or closing an earlier quartet) is malformed, not a zero
    // sextet. The discarded trailing bits must also be zero, so one
    // signature has exactly one accepted spelling.
    if bytes[..bytes.len() - padding].contains(&b'=') {
        return None;
    }
    let discarded_bits_ok = match padding {
        1 => value(bytes[bytes.len() - 2]).is_some_and(|v| v & 0b11 == 0),
        2 => value(bytes[bytes.len() - 3]).is_some_and(|v| v & 0b1111 == 0),
        _ => true,
    };
    if !discarded_bits_ok {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut acc: u32 = 0;
        for (i, &byte) in chunk.iter().enumerate() {
            let v = if byte == b'=' {
                if i < 2 {
                    return None;
                }
                0
            } else {
                value(byte)?
            };
            acc = (acc << 6) | v;
        }
        out.push((acc >> 16) as u8);
        out.push((acc >> 8) as u8);
        out.push(acc as u8);
    }
    out.truncate(out.len() - padding);
    Some(out)
}

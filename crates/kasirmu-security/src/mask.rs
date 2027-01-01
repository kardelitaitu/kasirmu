/*
last audited 25-07-26 by RSA-Agent
crate: kasirmu-security | status: SAFE | lint: CLEAN
findings: PCI-DSS masking verified; digit-only filtering makes byte slicing panic-free (no multibyte hazard); mask_name byte-vs-char length caveat already pinned by mask_name_byte_vs_char_caveat test (SEC-8)
next: none | perf: N/A
*/
//! PCI-DSS helpers for cardholder data handling.
//!
//! This module provides functions for masking Primary Account Numbers
//! (PAN) in compliance with PCI-DSS requirement 3.3 — display only the
//! first six and last four digits.
//!
//! # Wiring status (SEC-A)
//!
//! Only [`mask_token`] has callers today (the session-token log paths in
//! `desktop-tauri`, `mobile-tauri` and `kasirmu-bridge`). [`mask_pan`],
//! [`is_valid_pan`], [`mask_name`] and [`mask_cvv`] are implemented and tested
//! but currently inert: no PAN reaches this app, because card data is captured
//! by the payment gateway / EDC terminal rather than keyed into the register.
//! They are kept ready for a card-present or keyed-entry surface; do not read
//! their presence as evidence that this app handles PANs.
//!
//! # Example
//!
//! ```
//! use kasirmu_security::mask::mask_pan;
//!
//! assert_eq!(mask_pan("4111111111111111"), "411111******1111");
//! assert_eq!(mask_pan("4111-1111-1111-1111"), "411111******1111");
//! assert_eq!(mask_pan("411111111111"), "411111**1111");
//! assert_eq!(mask_pan("123"), "****");
//! ```

/// Mask a PAN (Primary Account Number) for PCI-DSS compliant display.
///
/// Shows only the first six and last four digits. All other digits are
/// replaced with `*`. Non-digit characters (spaces, hyphens) are
/// stripped before masking.
///
/// # Panics
///
/// Does not panic — returns a masked string even for short inputs.
///
/// # PCI-DSS Requirement 3.3
///
/// > Render PAN unreadable anywhere it is stored by using any of the
/// > following approaches: truncation, masking, hashing, or encryption.
/// > Mask PAN when displayed such that only the first six and last four
/// > digits are visible.
pub fn mask_pan(pan: &str) -> String {
    // Strip non-digit characters.
    let digits: String = pan.matches(|c: char| c.is_ascii_digit()).collect();

    if digits.len() <= 6 {
        // Too short for meaningful masking — mask all.
        return "****".to_string();
    }

    // PCI-DSS 3.3: show first 6 + last 4 digits. But when the PAN is
    // ≤ 10 digits, first_six and last_four overlap (or cover the entire
    // PAN), so showing both exposes the full PAN. In that case, show
    // only the last 4 digits (the more sensitive part to hide is the
    // beginning, per PCI-DSS truncation guidance).
    if digits.len() <= 10 {
        let last_four = &digits[digits.len() - 4..];
        let masked_len = digits.len() - 4;
        let masked = "*".repeat(masked_len.max(4));
        return format!("{masked}{last_four}");
    }

    let first_six = &digits[..6];
    let last_four = &digits[digits.len() - 4..];
    let masked_len = digits.len() - 10;
    let masked = "*".repeat(masked_len);

    format!("{first_six}{masked}{last_four}")
}

/// Check whether a string contains a valid PAN format (at least 13
/// digits, at most 19 digits, passes Luhn check).
///
/// This is a basic validation — it does NOT verify that the PAN is
/// actually issued by a real financial institution.
///
/// # Example
///
/// ```
/// use kasirmu_security::mask::is_valid_pan;
///
/// // Visa test number
/// assert!(is_valid_pan("4111111111111111"));
/// // Invalid Luhn
/// assert!(!is_valid_pan("4111111111111112"));
/// ```
pub fn is_valid_pan(pan: &str) -> bool {
    let digits: String = pan.matches(|c: char| c.is_ascii_digit()).collect();

    if digits.len() < 13 || digits.len() > 19 {
        return false;
    }

    // Luhn check.
    let mut sum = 0u32;
    let mut double = false;

    for c in digits.chars().rev() {
        let digit = c.to_digit(10).unwrap_or(0);
        if double {
            let doubled = digit * 2;
            sum += if doubled > 9 { doubled - 9 } else { doubled };
        } else {
            sum += digit;
        }
        double = !double;
    }

    sum.is_multiple_of(10)
}

/// Mask a cardholder name — show only the first and last letter of
/// each name part.
///
/// # Example
///
/// ```
/// use kasirmu_security::mask::mask_name;
///
/// assert_eq!(mask_name("John A. Doe"), "J**n A. D*e");
/// ```
pub fn mask_name(name: &str) -> String {
    name.split_whitespace()
        .map(|part| {
            // CHARACTERS, not bytes. A name is text, and measuring it in bytes let a
            // 4-byte single-character emoji skip this short-part guard and reach the
            // masking branch, where the byte-based length then produced MORE characters
            // than the input and repeated its only character at both ends.
            if part.chars().count() <= 2 {
                part.to_string()
            } else {
                let first = part.chars().next().unwrap_or('*');
                let last = part.chars().last().unwrap_or('*');
                let masked_len = part.chars().count().saturating_sub(2);
                let masked = "*".repeat(masked_len);
                format!("{first}{masked}{last}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Mask a card verification value (CVV/CVC) — always returns `"***"`.
///
/// PCI-DSS prohibits storing CVV/CVC after authorization.
/// This function is a visual indicator that the value should NOT
/// be stored or displayed.
///
/// # Example
///
/// ```
/// use kasirmu_security::mask::mask_cvv;
///
/// assert_eq!(mask_cvv("123"), "***");
/// ```
pub fn mask_cvv(_cvv: &str) -> String {
    "***".to_string()
}

/// Mask an opaque bearer token for logging: `"..."` plus a stable tail, or
/// `"***"` when there is nothing meaningful to show.
///
/// A session token is a bearer credential — whoever holds it acts as that
/// session without knowing the user's PIN — so it must never reach a log
/// intact. A bare `"***"` is not good enough either: the eviction, expiry
/// and PIN-rotation lines each name a specific session, and support cannot
/// correlate them without some stable suffix.
///
/// The tail is eight characters, and that size is a deliberate compromise
/// rather than a round number. Four characters (16 bits) would collide
/// between two of the 256 sessions the store allows roughly half the time,
/// which makes the logs actively misleading — the failure is invisible and
/// looks like a real event about the wrong session. Eight characters
/// (32 bits) puts that below one in a hundred thousand while revealing 32 of
/// a UUID v7's ~122 random bits, leaving ~90 unguessable. Same reasoning
/// PCI-DSS accepts for PAN last-four, scaled to how many tokens are in
/// flight at once.
///
/// Inputs no longer than twice the tail are fully masked. Showing eight
/// characters of a ten-character token would leak 80% of its entropy and
/// produce a "masked" string LONGER than the secret — masking that reveals
/// most of the value is not masking, so the tail is only worth showing when
/// it is a small fraction of the whole.
///
/// # Example
///
/// ```
/// use kasirmu_security::mask::mask_token;
///
/// assert_eq!(mask_token("018f3b2c-7de7-7a91-9c4d-2f1b8a6e5d44"), "...8a6e5d44");
/// assert_eq!(mask_token("abcd1234ef01"), "***");
/// assert_eq!(mask_token(""), "***");
/// ```
pub fn mask_token(token: &str) -> String {
    const TAIL_CHARS: usize = 8;
    // Chars, not bytes: a byte slice can split a multibyte sequence and
    // panic (the hazard SEC-8 pinned for mask_name).
    let count = token.chars().count();
    if count <= TAIL_CHARS * 2 {
        return "***".to_string();
    }
    let tail: String = token.chars().skip(count - TAIL_CHARS).collect();
    format!("...{tail}")
}

/// Find an ASCII `needle` in `haystack` at or after `from`, ASCII
/// case-insensitively, returning a byte offset into `haystack` itself.
///
/// Searching the original text matters: lowercasing is not
/// length-preserving ('İ' grows by a byte, 'K' shrinks by two), so an
/// offset measured on a lowercased copy points at the wrong bytes of the
/// original -- shifting the redaction window off the secret, or into the
/// middle of a character. An ASCII needle is safe to match bytewise in
/// UTF-8: ASCII bytes never occur inside a multi-byte sequence, so every
/// match starts on a character boundary.
fn find_ascii_case_insensitive(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let bytes = haystack.as_bytes().get(from..)?;
    let needle = needle.as_bytes();
    bytes
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|offset| from + offset)
}

/// Redact every `Bearer <token>` on the line, not just the first: a retry
/// line can carry the old credential and the new one side by side.
fn redact_bearer_tokens(clean: &mut String) {
    let mut cursor = 0;
    while let Some(idx) = find_ascii_case_insensitive(clean, "bearer", cursor) {
        // The separator is a whitespace RUN, not exactly one space: with a
        // single-space needle, "Bearer  <token>" made the redaction window
        // empty (it ended at the second space) and left the token itself
        // in the line, and a tab separator was not recognised at all.
        let after = idx + "bearer".len();
        let rest = &clean[after..];
        let separator_len = rest.len()
            - rest
                .trim_start_matches(|c: char| c.is_whitespace() && c != '\n')
                .len();
        if separator_len == 0 {
            cursor = after;
            continue;
        }
        let start = after + separator_len;
        // A quoted credential (`Bearer "<token>"`) starts inside the
        // quotes: starting the window AT the opening quote made it end
        // there too, inserting [REDACTED] before the token and leaving
        // the token itself in the line.
        let (start, end) = match clean[start..].chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let inner = start + quote.len_utf8();
                let end = clean[inner..]
                    .find(quote)
                    .map_or(clean.len(), |offset| inner + offset);
                (inner, end)
            }
            _ => {
                let end = clean[start..]
                    .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                    .map_or(clean.len(), |offset| start + offset);
                (start, end)
            }
        };
        clean.replace_range(start..end, "[REDACTED]");
        cursor = start + "[REDACTED]".len();
    }
}

/// Redact every `"key": "value"` string value for `key` on the line.
/// A malformed occurrence (no colon, non-string or unterminated value) is
/// skipped, never allowed to shield a later well-formed one.
fn redact_json_string_values(clean: &mut String, key: &str) {
    let mut cursor = 0;
    while let Some(idx) = find_ascii_case_insensitive(clean, key, cursor) {
        let after_key = idx + key.len();
        let value = clean[after_key..]
            .trim_start()
            .strip_prefix(':')
            .map(str::trim_start)
            .and_then(|rest| rest.strip_prefix('"'));
        let Some(value) = value else {
            cursor = after_key;
            continue;
        };
        let value_start = clean.len() - value.len();
        // The value ends at the first UNESCAPED quote: a password may
        // contain \" and everything after it is still secret, so
        // stopping at the escaped quote leaked the remainder.
        let mut end_quote = None;
        let mut escaped = false;
        for (offset, c) in value.char_indices() {
            if c == '\n' {
                // A JSON string cannot contain a literal newline, so
                // this value is unterminated. Bail instead of letting
                // the scan run into a later line and consume its
                // quotes, which would shield that line's secrets.
                break;
            }
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                end_quote = Some(offset);
                break;
            }
        }
        let Some(end_quote) = end_quote else {
            cursor = after_key;
            continue;
        };
        clean.replace_range(value_start..value_start + end_quote, "[REDACTED]");
        cursor = value_start + "[REDACTED]".len() + 1;
    }
}

/// Redact sensitive secrets from log text before packaging.
///
/// Runs on the whole text, not line by line: a pretty-printed or
/// line-wrapped JSON payload can put a secret value on the line after
/// its key, and per-line redaction shipped that line untouched. The
/// Bearer separator still may not cross a newline, and a JSON value
/// containing a literal newline is unterminated and left alone, so a
/// malformed line cannot shield secrets on later lines. CRLF folds to
/// LF, and a final newline is added when the input lacked one.
pub fn sanitize_log_text(input: &str) -> String {
    if input.is_empty() {
        return String::default();
    }
    let mut clean = input.replace("\r\n", "\n");
    redact_bearer_tokens(&mut clean);
    // The whole quoted key is the needle, so lookalike metadata
    // (`token_type`, `api_key_id`, `password_hint`) passes through
    // while every credential spelling a logged JSON payload actually
    // uses is redacted -- not only pin/password/session_token. The
    // logging crate's field redactor already treats the api/private
    // key, passphrase and token spellings as credentials; this list
    // is its JSON twin, in both snake_case and camelCase because the
    // case-insensitive search does not fold the underscore away.
    for key in [
        "\"pin\"",
        "\"password\"",
        "\"passphrase\"",
        "\"session_token\"",
        "\"sessiontoken\"",
        "\"api_key\"",
        "\"apikey\"",
        "\"access_token\"",
        "\"accesstoken\"",
        "\"refresh_token\"",
        "\"refreshtoken\"",
        "\"client_secret\"",
        "\"clientsecret\"",
        "\"private_key\"",
        "\"privatekey\"",
        "\"authorization\"",
        "\"secret\"",
        "\"token\"",
        "\"psk\"",
        "\"otp\"",
        "\"cookie\"",
        "\"cvv\"",
    ] {
        redact_json_string_values(&mut clean, key);
    }
    if !clean.ends_with('\n') {
        clean.push('\n');
    }
    clean
}

#[cfg(test)]
#[path = "mask_tests.rs"]
mod tests;

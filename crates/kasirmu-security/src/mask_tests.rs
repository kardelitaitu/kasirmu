use super::*;

#[test]
fn mask_pan_standard() {
    assert_eq!(mask_pan("4111111111111111"), "411111******1111");
}

#[test]
fn mask_pan_with_dashes() {
    assert_eq!(mask_pan("4111-1111-1111-1111"), "411111******1111");
}

#[test]
fn mask_pan_with_spaces() {
    assert_eq!(mask_pan("4111 1111 1111 1111"), "411111******1111");
}

#[test]
fn mask_pan_short() {
    assert_eq!(mask_pan("123"), "****");
}

#[test]
fn mask_pan_exactly_10_digits() {
    // 10-digit PAN: first_six + last_four would cover the entire
    // PAN, so only last 4 is shown (PCI-DSS 3.3 compliant).
    assert_eq!(mask_pan("1234567890"), "******7890");
}

#[test]
fn mask_pan_12_digits() {
    // 12-digit PAN: first 6 + last 4 cover 10 digits, leaving 2 masked.
    assert_eq!(mask_pan("411111111111"), "411111**1111");
}

#[test]
fn mask_pan_amex() {
    // Amex is 15 digits: 378282246310005
    assert_eq!(mask_pan("378282246310005"), "378282*****0005");
}

#[test]
fn mask_pan_empty() {
    assert_eq!(mask_pan(""), "****");
}

#[test]
fn is_valid_pan_visa() {
    assert!(is_valid_pan("4111111111111111"));
}

#[test]
fn is_valid_pan_mastercard() {
    assert!(is_valid_pan("5555555555554444"));
}

#[test]
fn is_valid_pan_amex() {
    assert!(is_valid_pan("378282246310005"));
}

#[test]
fn is_valid_pan_invalid_luhn() {
    assert!(!is_valid_pan("4111111111111112"));
}

#[test]
fn is_valid_pan_too_short() {
    assert!(!is_valid_pan("411111111111"));
}

#[test]
fn is_valid_pan_too_long() {
    assert!(!is_valid_pan("411111111111111111111"));
}

#[test]
fn is_valid_pan_with_formatting() {
    assert!(is_valid_pan("4111-1111-1111-1111"));
}

#[test]
fn mask_name_standard() {
    // "John" → J**n, "A." → A. (len <= 2), "Doe" → D*e
    assert_eq!(mask_name("John A. Doe"), "J**n A. D*e");
}

#[test]
fn mask_name_short() {
    assert_eq!(mask_name("Al"), "Al");
}

#[test]
fn mask_name_single() {
    assert_eq!(mask_name("John"), "J**n");
}

#[test]
fn mask_cvv_always_stars() {
    assert_eq!(mask_cvv("123"), "***");
    assert_eq!(mask_cvv(""), "***");
    assert_eq!(mask_cvv("9999"), "***");
}

// ── PCI-DSS 3.3: mask_pan must not expose the full PAN (Bug #16) ────
//
// PCI-DSS Requirement 3.3: "Mask PAN when displayed such that only
// the first six and last four digits are visible."
//
// For PANs of length 7-10, the current implementation shows BOTH
// the first 6 and last 4 digits. When the PAN is <= 10 digits,
// first_six + last_four covers (or exceeds) the entire PAN — so
// the full PAN is reconstructable from the "masked" output.
// The `.max(4)` on masked_len adds 4 stars, giving the *illusion*
// of masking while exposing the full number. This is a PCI-DSS
// violation and a security bug.

#[test]
fn mask_pan_10_digits_does_not_expose_full_pan() {
    // A 10-digit "PAN": first_six="123456", last_four="7890".
    // Together they cover ALL 10 digits — the full PAN is
    // reconstructable by concatenating the visible first 6 and
    // last 4. PCI-DSS 3.3 requires that the PAN NOT be fully
    // recoverable from the masked display.
    let pan = "1234567890";
    let masked = mask_pan(pan);
    // Extract all digit groups from the masked output (split on '*').
    let visible_digits: String = masked
        .split('*')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .concat();
    // The visible digits (first 6 + last 4 concatenated) must NOT
    // reconstruct the full original PAN.
    assert_ne!(
        visible_digits, pan,
        "mask_pan must not expose enough digits to reconstruct the \
         full 10-digit PAN — got '{masked}' (visible digits: '{visible_digits}' \
         reconstruct the full PAN '{pan}')"
    );
}

#[test]
fn mask_pan_7_digits_does_not_leak_more_than_4() {
    // A 7-digit "PAN": first_six="123456", last_four="4567".
    // These OVERLAP (digits 4-6 appear in both), so the masked
    // output exposes all 7 digits — more than the 4 PCI-DSS allows
    // for the "last four" display of a short PAN. The fix: when
    // first_six and last_four overlap (PAN <= 10 digits), don't
    // show first_six (show only last 4 with the rest masked).
    let pan = "1234567";
    let masked = mask_pan(pan);
    // Extract all digit groups from the masked output.
    let visible_digits: String = masked
        .split('*')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .concat();
    // For a 7-digit PAN, at most 4 digits should be visible (last 4).
    assert!(
        visible_digits.len() <= 4,
        "mask_pan must show at most 4 digits for a 7-digit PAN (PCI-DSS \
         allows first 6 + last 4 only when they don't overlap) — got \
         '{masked}' (visible digits: '{visible_digits}', {} visible)",
        visible_digits.len()
    );
}

// ── Edge cases: non-ASCII digits, formatting, length boundaries ──

/// Unicode numeral-like characters (Arabic-Indic ٠-٩, emoji, etc.)
/// are NOT `is_ascii_digit` and must be filtered out before masking.
/// A pure Unicode-digit input strips to empty digits → falls back
/// to `"****"`. Mixed inputs strip non-digits and mask the
/// remaining ASCII digits per the standard rule.
#[test]
fn mask_pan_non_ascii_digits() {
    // Eleven Arabic-Indic digits (0x0660-0x0669) are visually
    // digits but not ASCII. After the `is_ascii_digit` filter, no
    // digits remain → fallback `"****"`.
    assert_eq!(
        mask_pan(
            "\u{0660}\u{0661}\u{0662}\u{0663}\u{0664}\u{0665}\u{0666}\u{0667}\u{0668}\u{0669}\u{0660}"
        ),
        "****"
    );
    // Mixed ASCII digits + letters + emoji: only the 12 ASCII digits
    // count, so the result is the standard 12-digit mask.
    assert_eq!(mask_pan("1234abcd5678\u{01F440}9012"), "123456**9012");
}

/// 11-digit boundary: the smallest length where the first_six +
/// last_four branch kicks in (1 star of masking).
#[test]
fn mask_pan_11_digits_boundary() {
    assert_eq!(mask_pan("12345678901"), "123456*8901");
}

/// 19-digit maximum (per ISO/IEC 7812). 9 stars between first_six
/// and last_four.
#[test]
fn mask_pan_19_digits_max() {
    assert_eq!(mask_pan("1234567890123456789"), "123456*********6789");
}

/// 20+ digit input is over-length. The current implementation
/// does not validate; the slice arithmetic still applies, producing
/// `(len-10)` stars between first 6 and last 4. This test pins the
/// non-panicking behavior so any future `digits.len() > 19` guard
/// is a deliberate change, not an accidental regression.
#[test]
fn mask_pan_20_digits_over_length() {
    assert_eq!(mask_pan("12345678901234567890"), "123456**********7890");
}

/// Inputs containing no ASCII digits (letters, whitespace-only)
/// filter to an empty digit set and fall back to `"****"`.
#[test]
fn mask_pan_letters_only() {
    assert_eq!(mask_pan("ABCD-EFGH-IJKL-MNOP"), "****");
    assert_eq!(mask_pan("         "), "****");
}

// ── is_valid_pan length boundary tests ────────────────────────

/// 13 digits is the minimum valid length per ISO/IEC 7812. Zero-only
/// input trivially passes Luhn (0×2=0 ⇒ sum=0 ⇒ divisible by 10),
/// so this is a clean boundary marker independent of any single
/// test card being valid.
#[test]
fn is_valid_pan_13_digits_edge() {
    assert!(is_valid_pan("0000000000000"));
}

/// 19 digits is the maximum valid length per ISO/IEC 7812.
#[test]
fn is_valid_pan_19_digits_edge() {
    assert!(is_valid_pan("0000000000000000000"));
}

/// Strings composed entirely of Unicode digit-like characters
/// (Arabic-Indic ٠-٩) are NOT ASCII digits — `is_ascii_digit`
/// filters every char, leaving 0 digits. Length 0 < 13 ⇒ rejected.
/// This guards against Unicode-based Luhn-injection attempts.
#[test]
fn is_valid_pan_unicode_digits() {
    assert!(!is_valid_pan(
        "\u{0664}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}\u{0661}"
    ));
}

// ── PCI-DSS 3.3 invariant: exhaustive length sweep ──────────────

/// For every valid length 11..=19, `mask_pan` must produce exactly
/// `first_six + (len-10 stars) + last_four` from the input — no
/// other digits visible, no deviation from the PCI-DSS 3.3 mask
/// structure. This is the core invariant: the visible digits
/// never extend beyond first 6 and last 4, and never overlap.
#[test]
fn mask_pan_exact_invariant_11_through_19() {
    for len in 11..=19 {
        let pan = "1".repeat(6) + &"2".repeat(len - 10) + &"3".repeat(4);
        let expected = format!("{}{}{}", "111111", "*".repeat(len - 10), "3333");
        assert_eq!(mask_pan(&pan), expected, "len = {len}");
    }
}

// ── mask_name byte vs. char semantics ───────────────────────────

/// `mask_name` keys off `String::len()`, which counts **bytes**
/// (not Unicode scalar values). This test documents the boundary
/// so future readers know what to expect for multi-byte input.
///
/// Masking must never produce MORE characters than the input.
///
/// WAS A CAVEAT, NOW AN INVARIANT. This test previously pinned
/// `mask_name('😊') == '😊**😊'` as EXPECTED, which recorded a byte-vs-char bug as
/// a contract. `part.len()` counts BYTES, so a 4-byte single-character emoji yielded
/// `masked_len = 2` and came back three characters long — longer than the one-character
/// secret, with that character visible at both ends. `"ééé"` (6 bytes, 3 chars) came back
/// as `"é****é"`: six characters from three.
///
/// A name is TEXT, so the unit is the character. The property below is what the function
/// is for; the byte length is an implementation detail that must not leak into the result.
#[test]
fn mask_name_never_grows_the_value_it_masks() {
    for name in [
        "\u{00E9}",
        "\u{1F60A}",
        "\u{00E9}\u{00E9}\u{00E9}",
        "J\u{00F6}hn",
        "\u{1F60A}\u{1F60A}\u{1F60A}\u{1F60A}",
    ] {
        let masked = mask_name(name);
        assert!(
            masked.chars().count() <= name.chars().count(),
            "masking must never emit MORE characters than the input: {name:?} ({} chars) \
             became {masked:?} ({} chars)",
            name.chars().count(),
            masked.chars().count()
        );
    }
    // A part of one or two characters is too short to mask and is returned as-is.
    assert_eq!(mask_name("\u{00E9}"), "\u{00E9}");
    assert_eq!(mask_name("\u{1F60A}"), "\u{1F60A}");
    // Three characters mask exactly the middle one, whatever its byte width.
    assert_eq!(mask_name("\u{00E9}\u{00E9}\u{00E9}"), "\u{00E9}*\u{00E9}");
    assert_eq!(mask_name("Bob"), "B*b");
}

/// `split_whitespace` collapses runs of any unicode whitespace
/// (spaces, tabs, newlines), so `"John \t\n  Doe"` parses into
/// `["John", "Doe"]` and masks each part separately.
#[test]
fn mask_name_collapses_whitespace() {
    assert_eq!(mask_name("John \t\n  Doe"), "J**n D*e");
}

// ── mask_cvv universal-masking guarantee ───────────────────────

/// PCI-DSS prohibits CVV display/storage after authorization.
/// `mask_cvv` must return `"***"` for **every** input — empty,
/// extreme length, emoji-prefixed, mixed-symbol. This pins the
/// invariant so any future change that exposes even a partial
/// digit of input is loudly caught by tests.
#[test]
fn mask_cvv_extreme_inputs() {
    assert_eq!(mask_cvv(""), "***");
    assert_eq!(mask_cvv("\u{1F60A}9!"), "***");
    assert_eq!(mask_cvv("123456789012345"), "***");
}

// ── mask_token: bearer credentials in logs ───────────────────

/// Session tokens are bearer credentials: whoever holds one acts as that
/// session without knowing the PIN. The point of `mask_token` is that a log
/// line can name a session without handing over the ability to *be* it, so
/// the front of the value — where a UUID v7 carries its timestamp — must
/// never appear.
#[test]
fn mask_token_keeps_only_a_stable_tail() {
    let token = "018f3b2c-7de7-7a91-9c4d-2f1b8a6e5d44";
    let masked = mask_token(token);
    assert_eq!(masked, "...8a6e5d44");
    assert!(!masked.contains("018f3b2c"), "front half leaked: {masked}");
    assert!(!masked.contains(token), "full token leaked: {masked}");
}

#[test]
fn mask_token_never_emits_a_value_it_could_be_recovered_from() {
    // Short tokens are the case a naive implementation gets wrong: showing
    // 8 of 10 characters leaks 80% of the entropy and returns a string
    // LONGER than the secret. Anything at or below twice the tail is fully
    // masked, so the output is always strictly smaller than a real token.
    for (token, shows_tail) in [
        ("018f3b2c-7de7-7a91-9c4d-2f1b8a6e5d44", true),
        ("018f3b2c7de77a919c4d2f1b8a6e5d44", true),
        ("sk_live_test_fixture_not_a_secret", true),
        ("0123456789", false),
        ("abcd1234ef01", false),
        ("a", false),
        ("", false),
    ] {
        let masked = mask_token(token);
        if shows_tail {
            assert!(masked.starts_with("..."), "got {masked:?} for {token:?}");
            assert!(
                !masked.contains(token),
                "{token:?} leaked through as {masked:?}"
            );
            assert!(
                masked.len() < token.len(),
                "masking must shrink the value, got {masked:?} for {token:?}"
            );
        } else {
            assert_eq!(masked, "***", "{token:?} is too short to show a tail");
        }
    }
}

/// Eight characters, not four: with the 256 sessions the desktop store
/// allows, a 16-bit suffix collides between two sessions about half the
/// time, which makes the log misleading rather than merely lossy. The
/// failure is invisible — it looks like a real event about the wrong
/// session — so the size is pinned, not left as a round-number preference.
#[test]
fn mask_token_tail_is_eight_characters() {
    let masked = mask_token("018f3b2c-7de7-7a91-9c4d-2f1b8a6e5d44");
    assert_eq!(masked.chars().count(), 11, "expected '...' + 8 chars");
    assert_eq!(masked.chars().count() - "...".chars().count(), 8);
}

#[test]
fn mask_token_handles_multibyte_without_panicking() {
    // The SEC-8 hazard that byte-slicing mask_name has: a byte-based tail
    // would split one of these and panic at the char boundary.
    let token = "🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉tailhere";
    let masked = mask_token(token);
    assert!(masked.starts_with("..."), "got {masked:?}");
    assert_eq!(masked.chars().count(), 11);
}

#[test]
fn mask_token_is_deterministic_so_logs_can_correlate() {
    let token = "018f3b2c-7de7-7a91-9c4d-2f1b8a6e5d44";
    assert_eq!(mask_token(token), mask_token(token));
    assert_ne!(
        mask_token(token),
        mask_token("018f3b2c-7de7-7a91-9c4d-2f1b8a6e0000"),
        "two different sessions must not collapse onto one label"
    );
}

// ── mask_pan: the short-PAN branch and its floor ─────────────────────

/// A 7-DIGIT input must still come back with its leading digits replaced.
///
/// WHY THIS EXISTS. `mask_pan`'s `digits.len() <= 10` branch computes
/// `masked_len = len - 4`, so for lengths 7, 8 and 9 the raw subtraction gives 3, 4 and
/// 5. The `.max(4)` floor is what keeps the prefix at four stars. MEASURED: deleting the
/// floor left all 38 tests in this file GREEN at the time, and for a 7-digit value the function then
/// returns THE INPUT UNCHANGED -- the mask disappears exactly where it is needed.
/// `mask_pan` does not validate before masking (its docs promise a masked string "even
/// for short inputs"), so it must not be assumed to always see a 13-19 digit PAN.
#[test]
fn mask_pan_seven_digits_does_not_return_the_input() {
    let input = "1234567";
    let masked = mask_pan(input);
    assert_ne!(
        masked, input,
        "a 7-digit value must never come back unchanged: that is a total masking failure"
    );
    assert_eq!(masked, "****4567");
}

/// The 8- and 9-digit boundaries, pinned as literals so an edit to the arithmetic
/// cannot move the expectation with it.
#[test]
fn mask_pan_eight_and_nine_digit_boundaries() {
    assert_eq!(mask_pan("12345678"), "****5678");
    assert_eq!(mask_pan("123456789"), "*****6789");
}

/// The 11-digit boundary, where the general first-6/last-4 branch sees its
/// thinnest-ever masking (a single star). The 10-digit case sits beside it because the
/// two branches meet between them.
#[test]
fn mask_pan_eleven_digit_boundary_shows_only_six_plus_four() {
    assert_eq!(mask_pan("12345678901"), "123456*8901");
    assert_eq!(mask_pan("1234567890"), "******7890");
}

/// A property over the whole short branch: for every length 7..=10 the result must keep
/// at least four masked characters, still end with the last four digits, and never be
/// SHORTER than the input (a shorter result would mean a digit was dropped rather than
/// replaced).
#[test]
fn mask_pan_short_branch_never_leaks_the_masked_prefix() {
    for len in 7..=10usize {
        let digits: String = (0..len)
            .map(|d| char::from(b'0' + (d % 10) as u8))
            .collect();
        let masked = mask_pan(&digits);
        let stars = masked.chars().take_while(|c| *c == '*').count();
        assert!(
            stars >= 4,
            "length {len} produced only {stars} masked characters: {masked}"
        );
        assert!(
            masked.ends_with(&digits[digits.len() - 4..]),
            "length {len} must still end with the last four digits: {masked}"
        );
        assert!(
            masked.len() >= digits.len(),
            "length {len}: masked form {masked} is SHORTER than the input"
        );
    }
}

// ── sanitize_log_text ────────────────────────────────────────────────
//
// Bridge tests exercise this through diagnostics; these pin it in the
// crate that owns it, so a per-crate run measures the redaction logic
// rather than reporting it uncovered.

#[test]
fn sanitize_redacts_every_bearer_token_on_a_line() {
    assert_eq!(
        sanitize_log_text("Bearer aaa111 retry BEARER bbb222 done"),
        "Bearer [REDACTED] retry BEARER [REDACTED] done\n"
    );
    assert_eq!(
        sanitize_log_text("auth=\"Bearer ccc333\" next"),
        "auth=\"Bearer [REDACTED]\" next\n"
    );
}

#[test]
fn sanitize_redacts_json_secret_values_case_insensitively() {
    assert_eq!(
        sanitize_log_text(r#"{"pin": "1234", "Password": "hunter2", "sessionToken": "abc"}"#),
        "{\"pin\": \"[REDACTED]\", \"Password\": \"[REDACTED]\", \"sessionToken\": \"[REDACTED]\"}\n"
    );
}

#[test]
fn sanitize_malformed_json_does_not_shield_a_later_secret() {
    // The first "pin" has no string value; the well-formed second one
    // must still be redacted.
    assert_eq!(
        sanitize_log_text(r#"{"pin": 1234, "pin": "9876"}"#),
        "{\"pin\": 1234, \"pin\": \"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text(r#"{"password": "unterminated"#),
        "{\"password\": \"unterminated\n"
    );
}

#[test]
fn sanitize_offsets_survive_length_changing_lowercase() {
    // 'İ' lowercases to two chars / three bytes; an offset measured on a
    // lowercased copy would shift the redaction window off the secret.
    assert_eq!(
        sanitize_log_text("İ Bearer secret123 ok"),
        "İ Bearer [REDACTED] ok\n"
    );
}

#[test]
fn sanitize_preserves_plain_and_multiline_text() {
    assert_eq!(sanitize_log_text(""), "");
    assert_eq!(sanitize_log_text("plain line"), "plain line\n");
    assert_eq!(
        sanitize_log_text("one\nBearer tok123\nthree"),
        "one\nBearer [REDACTED]\nthree\n"
    );
}

/// Exactly six digits is the last length that must show NOTHING: the
/// <=10 branch shows the last four, so a boundary slip here would put
/// four of a six-digit value in the log. (Mutation survivor: <=6 -> <6.)
#[test]
fn mask_pan_exactly_six_digits_shows_nothing() {
    assert_eq!(mask_pan("123456"), "****");
    assert_eq!(mask_pan("1234567"), "****4567");
}

/// The 13..=19 length gate must refuse on length alone. The older
/// too-short/too-long fixtures also fail Luhn, so they cannot tell a
/// length refusal from a checksum refusal; all-zero strings pass Luhn
/// at any length, isolating the gate. (Mutation survivors: <13 -> <12
/// and >19 -> >20 both lived.)
#[test]
fn is_valid_pan_length_gate_refuses_luhn_valid_out_of_range() {
    assert!(
        !is_valid_pan(&"0".repeat(12)),
        "12 digits is below the minimum"
    );
    assert!(
        !is_valid_pan(&"0".repeat(20)),
        "20 digits is above the maximum"
    );
}

/// The tail threshold is exactly twice the tail: 16 characters show
/// nothing (half the secret is not a mask), 17 show the last eight.
/// (Mutation survivor: <= 2*tail -> < 2*tail.)
#[test]
fn mask_token_threshold_is_exactly_twice_the_tail() {
    assert_eq!(mask_token("0123456789abcdef"), "***");
    assert_eq!(mask_token("0123456789abcdefg"), "...9abcdefg");
}

/// Every key spelling the redactor claims must actually redact, and a
/// single-quoted Bearer token must end at the quote rather than
/// swallowing the rest of the line. (Mutation survivors: dropping the
/// session_token key, and dropping the single-quote terminator.)
#[test]
fn sanitize_covers_session_token_key_and_single_quoted_bearer() {
    assert_eq!(
        sanitize_log_text(r#"{"session_token": "abc123", "user": "u1"}"#),
        "{\"session_token\": \"[REDACTED]\", \"user\": \"u1\"}\n"
    );
    assert_eq!(
        sanitize_log_text("auth='Bearer abc123' next"),
        "auth='Bearer [REDACTED]' next\n"
    );
}

/// A Bearer credential separated by a tab or a run of spaces is still
/// a credential. The old needle required exactly one space, so a
/// second space made the redaction window empty and left the token
/// itself in the packaged log.
#[test]
fn sanitize_redacts_bearer_after_any_whitespace_run() {
    assert_eq!(
        sanitize_log_text("Bearer  abc123 done"),
        "Bearer  [REDACTED] done\n"
    );
    assert_eq!(
        sanitize_log_text("Bearer\tabc123 done"),
        "Bearer\t[REDACTED] done\n"
    );
}

/// A JSON string value may contain an escaped quote; the secret does
/// not end there. Stopping at the first quote redacted only the part
/// before it and left the remainder of the password in the log.
#[test]
fn sanitize_redacts_json_value_past_an_escaped_quote() {
    assert_eq!(
        sanitize_log_text(r#"{"password": "a\"b-secret", "user": "u1"}"#),
        "{\"password\": \"[REDACTED]\", \"user\": \"u1\"}\n"
    );
}

/// The Luhn checksum is mod 10 and the digit 9 participates. The older
/// fixtures cannot tell: every invalid fixture's sum is a multiple of
/// neither 5 nor 10 (a mod-5 checksum survived), and no fixture contains
/// a 9 at all (reading digits in base 9, where 9 counts as 0, survived).
#[test]
fn is_valid_pan_luhn_uses_mod_ten_and_the_digit_nine() {
    // The Visa fixture with its check digit raised by 5: the Luhn sum
    // is a multiple of 5 but not of 10.
    assert!(!is_valid_pan("4111111111111116"));
    // A leading 9 is doubled and contributes 9, so check digit 1 makes
    // the sum exactly 10; counting the 9 as 0 would refuse it.
    assert!(is_valid_pan("9000000000000001"));
    assert!(!is_valid_pan("9000000000000002"));
}

/// JSON allows whitespace between a key and its colon. Every older
/// fixture puts the colon immediately after the key, so dropping the
/// trim before the colon survived while `"pin" : "1234"` would leak.
#[test]
fn sanitize_redacts_json_value_with_whitespace_before_the_colon() {
    assert_eq!(
        sanitize_log_text("{\"pin\" : \"1234\", \"password\"\t: \"hunter2\"}"),
        "{\"pin\" : \"[REDACTED]\", \"password\"\t: \"[REDACTED]\"}\n"
    );
}

/// A quoted Bearer credential is still a credential. The redaction
/// window used to start at the opening quote, end immediately at that
/// same quote, and leave the token itself in the packaged log.
#[test]
fn sanitize_redacts_a_quoted_bearer_token() {
    assert_eq!(
        sanitize_log_text("auth=Bearer \"abc123\" next"),
        "auth=Bearer \"[REDACTED]\" next\n"
    );
    assert_eq!(
        sanitize_log_text("auth=Bearer 'abc123' next"),
        "auth=Bearer '[REDACTED]' next\n"
    );
}

/// A JSON secret whose value wraps onto the next line (pretty-printed
/// or line-wrapped payloads in a log file) must still be redacted:
/// sanitizing line by line left the value line untouched. An
/// unterminated value must not shield a secret on a later line either.
#[test]
fn sanitize_redacts_json_value_wrapped_onto_the_next_line() {
    assert_eq!(
        sanitize_log_text("{\n  \"password\":\n    \"hunter2\",\n  \"user\": \"u1\"\n}"),
        "{\n  \"password\":\n    \"[REDACTED]\",\n  \"user\": \"u1\"\n}\n"
    );
    assert_eq!(
        sanitize_log_text("{\"password\": \"unterminated\n{\"pin\": \"1234\"}"),
        "{\"password\": \"unterminated\n{\"pin\": \"[REDACTED]\"}\n"
    );
}

/// The Bearer separator may not cross a newline: a bare "Bearer" at the
/// end of a line must not swallow the first word of the next line, and
/// skipping it must not shield a real credential later in the text.
/// (Mutation survivor: allowing '\n' in the separator run.)
#[test]
fn sanitize_bearer_separator_does_not_cross_a_newline() {
    assert_eq!(
        sanitize_log_text("Bearer\nabc123 done"),
        "Bearer\nabc123 done\n"
    );
    assert_eq!(
        sanitize_log_text("Bearer\nretry Bearer abc123 done"),
        "Bearer\nretry Bearer [REDACTED] done\n"
    );
}

/// A quoted Bearer credential whose closing quote never arrives is
/// redacted to the end of the text, not left in the packaged log.
/// (Mutation survivor: unterminated-quote end falling back to the
/// start of the value, which redacts nothing.)
#[test]
fn sanitize_redacts_unterminated_quoted_bearer_to_end_of_text() {
    assert_eq!(
        sanitize_log_text("auth=Bearer \"abc123"),
        "auth=Bearer \"[REDACTED]\n"
    );
    assert_eq!(
        sanitize_log_text("auth=Bearer 'abc123"),
        "auth=Bearer '[REDACTED]\n"
    );
}

/// An unterminated JSON value must not shield a later value for the
/// SAME key: the scan resumes after the malformed key, not at the end
/// of the text. The older fixture pairs the malformed value with a
/// different key, whose own pass would find it either way.
/// (Mutation survivor: unterminated-value cursor jumping to the end.)
#[test]
fn sanitize_unterminated_json_value_does_not_shield_same_key() {
    assert_eq!(
        sanitize_log_text("{\"password\": \"unterminated\n{\"password\": \"hunter2\"}"),
        "{\"password\": \"unterminated\n{\"password\": \"[REDACTED]\"}\n"
    );
}

/// CRLF line endings fold to LF in the packaged text, including around
/// a redacted credential; a lone CR is data and survives.
/// (Mutation survivor: dropping the CRLF fold.)
#[test]
fn sanitize_folds_crlf_to_lf() {
    assert_eq!(
        sanitize_log_text("one\r\nBearer abc123\r\nthree\r\n"),
        "one\nBearer [REDACTED]\nthree\n"
    );
    assert_eq!(sanitize_log_text("a\rb"), "a\rb\n");
}

/// Only ASCII digits count toward a PAN. Seven Arabic-Indic digits are
/// fourteen BYTES, so a filter that collected Unicode numerics would
/// pass the 13..=19 length gate on byte count and checksum the
/// unparseable digits as zeroes — a valid PAN made of nothing.
/// (Mutation survivor: is_ascii_digit widened to is_numeric in
/// is_valid_pan; the sixteen-digit Unicode fixture is refused on
/// byte length either way.)
#[test]
fn is_valid_pan_unicode_digits_do_not_pass_on_byte_length() {
    assert!(!is_valid_pan(&"\u{0660}".repeat(7)));
    assert!(!is_valid_pan(&"\u{0660}".repeat(9)));
}

/// The diagnostics bundle is packaged from log text, and log lines carry
/// more credential shapes than pin/password/session_token: an OAuth or
/// gateway payload logged as JSON names its credential `api_key`,
/// `access_token`, `client_secret` and friends (the logging crate's
/// field redactor already treats these spellings as credentials).
/// Redacting only the original four keys shipped those values verbatim
/// in the bundle a user sends to support. Lookalike metadata keys that
/// merely mention a credential (`token_type`) are not secrets and pass
/// through, because the needle is the whole quoted key.
#[test]
fn sanitize_redacts_json_credential_keys_beyond_session_and_password() {
    for key in [
        "api_key",
        "apiKey",
        "access_token",
        "accessToken",
        "refresh_token",
        "refreshToken",
        "client_secret",
        "clientSecret",
        "private_key",
        "privateKey",
        "authorization",
        "secret",
        "token",
        "passphrase",
        "psk",
        "otp",
        "cookie",
        "cvv",
    ] {
        assert_eq!(
            sanitize_log_text(&format!(
                "{{\"{key}\": \"s3cr3t-value\", \"user\": \"u1\"}}"
            )),
            format!("{{\"{key}\": \"[REDACTED]\", \"user\": \"u1\"}}\n"),
            "key {key} must redact"
        );
    }
    assert_eq!(
        sanitize_log_text(r#"{"token_type": "Bearer", "api_key_id": "key-7"}"#),
        "{\"token_type\": \"Bearer\", \"api_key_id\": \"key-7\"}\n"
    );
}

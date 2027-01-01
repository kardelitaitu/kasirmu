use super::*;
use std::sync::{Arc, Mutex};
use tracing::{Level, event};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;

/// A custom layer that intercepts events and feeds them to our MessageVisitor.
struct CaptureLayer(Arc<Mutex<String>>);

impl<S: tracing::Subscriber> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let mut buf = self.0.lock().unwrap();
        let mut visitor = MessageVisitor(&mut buf);
        event.record(&mut visitor);
    }
}

/// Run a closure with the capture layer and return the formatted string.
fn capture_event(f: impl FnOnce()) -> String {
    let buf = Arc::new(Mutex::new(String::default()));
    let layer = CaptureLayer(buf.clone());
    let subscriber = tracing_subscriber::registry().with(layer);

    tracing::subscriber::with_default(subscriber, f);

    let result = buf.lock().unwrap();
    result.clone()
}

#[test]
fn message_field_without_prefix() {
    let output = capture_event(|| {
        event!(Level::INFO, message = "hello world");
    });
    assert_eq!(output, "hello world");
}

#[test]
fn str_fields_use_name_equals_value() {
    let output = capture_event(|| {
        event!(Level::INFO, status = "ok");
    });
    assert_eq!(output, " status=\"ok\"");
}

#[test]
fn multiple_fields_are_appended() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            message = "transaction complete",
            id = 42_u64,
            success = true,
        );
    });
    assert!(output.contains("transaction complete"));
    assert!(output.contains(" id=42"));
    assert!(output.contains(" success=true"));
}

#[test]
fn record_i64() {
    let output = capture_event(|| {
        event!(Level::INFO, delta = -15_i64);
    });
    assert_eq!(output, " delta=-15");
}

#[test]
fn record_u64() {
    let output = capture_event(|| {
        event!(Level::INFO, count = 100_u64);
    });
    assert_eq!(output, " count=100");
}

#[test]
fn record_bool_true() {
    let output = capture_event(|| {
        event!(Level::INFO, verbose = true);
    });
    assert_eq!(output, " verbose=true");
}

#[test]
fn record_bool_false() {
    let output = capture_event(|| {
        event!(Level::INFO, verbose = false);
    });
    assert_eq!(output, " verbose=false");
}

#[test]
fn debug_uses_debug_repr() {
    let output = capture_event(|| {
        event!(Level::INFO, debug_info = ?("quoted"));
    });
    assert_eq!(output, " debug_info=\"quoted\"");
}

// ── Injection: field values must not forge log lines ────────────────
//
// String fields were appended unquoted/unescaped, so a value carrying
// a newline (or ANSI escapes) forged extra log lines in any plain-text
// channel using this visitor. Values are now quoted/escaped, control
// characters in the message are escaped, and credential-shaped field
// names are redacted rather than printed.

#[test]
fn str_field_with_newline_cannot_forge_a_line() {
    let output = capture_event(|| {
        event!(Level::INFO, note = "ok\n2026-01-01 INFO forged line");
    });
    assert!(
        !output.contains('\n'),
        "a field value must not inject a newline: {output:?}"
    );
    assert!(output.contains(r"note="), "{output:?}");
    assert!(
        output.contains(r"\n"),
        "newline must be escaped: {output:?}"
    );
}

#[test]
fn str_field_with_ansi_and_quotes_is_escaped() {
    let output = capture_event(|| {
        event!(Level::INFO, note = "\u{1b}[31mred\u{1b}[0m \"quoted\"");
    });
    assert!(
        !output.contains('\u{1b}'),
        "ANSI escapes must not reach the output: {output:?}"
    );
    assert!(output.contains(r"\u{1b}"), "{output:?}");
}

#[test]
fn message_with_newline_cannot_forge_a_line() {
    let output = capture_event(|| {
        event!(Level::INFO, message = "first\nsecond forged");
    });
    assert!(
        !output.contains('\n'),
        "the message must not inject a newline: {output:?}"
    );
    assert!(output.contains(r"first\nsecond forged"), "{output:?}");
}

#[test]
fn credential_shaped_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            password = "hunter2",
            api_token = "tok-123",
            user = "cashier-1"
        );
    });
    assert!(!output.contains("hunter2"), "{output:?}");
    assert!(!output.contains("tok-123"), "{output:?}");
    assert!(output.contains("password=[REDACTED]"), "{output:?}");
    assert!(output.contains("api_token=[REDACTED]"), "{output:?}");
    assert!(
        output.contains("cashier-1"),
        "ordinary fields stay: {output:?}"
    );
}

// Credential names in camelCase must redact too: `accessToken` and
// `clientSecret` are the spellings JSON APIs use, and segmenting only
// on `_` let both through in plain text. The typed record paths are
// pinned at the same time -- a numeric PIN or a Debug-formatted secret
// is the same leak as a string password.
#[test]
fn camel_case_and_typed_credential_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            accessToken = "tok-456",
            clientSecret = ?"shh-789",
            pin_code = 1234_u64,
            token = -9_i64,
            password_set = true,
            user = "cashier-2"
        );
    });
    for leaked in ["tok-456", "shh-789", "1234", "-9"] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "accessToken",
        "clientSecret",
        "pin_code",
        "token",
        "password_set",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-2"),
        "ordinary fields stay: {output:?}"
    );
}

#[test]
fn message_controls_are_escaped_not_emitted_raw() {
    let output = capture_event(|| {
        event!(Level::INFO, message = "a\rb\tc\u{1b}[31md\u{0}e");
    });
    for raw in ['\r', '\t', '\u{1b}', '\u{0}'] {
        assert!(!output.contains(raw), "raw {raw:?} emitted: {output:?}");
    }
    assert!(output.contains(r"a\rb\tc"), "{output:?}");
    assert!(output.contains(r"\u{1b}"), "{output:?}");
    assert!(output.contains(r"\u{0}"), "{output:?}");
}

// ── Mutation pins (2026-12-29, Coding Agent #3 slice C) ─────────────
// A 34-mutant manual batch over this visitor found the segment classes
// and escape arms below executing without assertions: dropping
// `passwd`/`apikey`/`authorization`/`credential`/`credentials`, the
// `api_key`/`private_key`/`privateKey` specials, the message-Debug and
// rendered-Debug escaping, exact-segment matching, and case-insensitive
// `api_key` all survived. These tests kill those survivors.

#[test]
fn every_credential_segment_class_is_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            passwd = "leak-passwd",
            apikey = "leak-apikey",
            authorization = "leak-authz",
            credential = "leak-cred",
            credentials = "leak-creds",
            api_key = "leak-api-key",
            private_key = "leak-private-key",
            privateKey = "leak-private-key-camel",
            API_KEY = "leak-api-key-upper",
            user = "cashier-3"
        );
    });
    for leaked in [
        "leak-passwd",
        "leak-apikey",
        "leak-authz",
        "leak-cred",
        "leak-creds",
        "leak-api-key",
        "leak-private-key",
        "leak-private-key-camel",
        "leak-api-key-upper",
    ] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "passwd",
        "apikey",
        "authorization",
        "credential",
        "credentials",
        "api_key",
        "private_key",
        "privateKey",
        "API_KEY",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-3"),
        "ordinary fields stay: {output:?}"
    );
}

// Segments, not substrings: `shipping` contains `pin` and `secretary`
// contains `secret`, yet neither carries a credential. A substring
// matcher would redact both and lose ordinary operational fields.
#[test]
fn credential_substrings_inside_words_do_not_redact() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            shipping_status = "in-transit",
            secretary_name = "sari",
            pint_count = 3_u64
        );
    });
    assert!(output.contains("in-transit"), "{output:?}");
    assert!(output.contains("sari"), "{output:?}");
    assert!(output.contains("pint_count=3"), "{output:?}");
    assert!(!output.contains("[REDACTED]"), "{output:?}");
}

// A formatted message reaches the visitor through `record_debug`, not
// `record_str`; that path must escape controls too, or the common
// `info!("{user_input}")` shape forges log lines.
#[test]
fn formatted_message_controls_cannot_forge_a_line() {
    let output = capture_event(|| {
        event!(Level::INFO, "first\nsecond\u{1b}[31m forged");
    });
    assert!(!output.contains('\n'), "raw newline: {output:?}");
    assert!(!output.contains('\u{1b}'), "raw ESC: {output:?}");
    assert!(output.contains(r"first\nsecond"), "{output:?}");
    assert!(output.contains(r"\u{1b}"), "{output:?}");
}

/// A `Debug` impl that emits raw control characters, as a hand-written
/// wrapper type around user input could.
struct RawControlDebug;

impl std::fmt::Debug for RawControlDebug {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "x\ny\u{1b}z")
    }
}

#[test]
fn debug_field_with_raw_controls_is_escaped() {
    let output = capture_event(|| {
        event!(Level::INFO, note = ?RawControlDebug);
    });
    assert!(!output.contains('\n'), "raw newline: {output:?}");
    assert!(!output.contains('\u{1b}'), "raw ESC: {output:?}");
    assert!(output.contains(r"note=x\ny"), "{output:?}");
    assert!(output.contains(r"\u{1b}"), "{output:?}");
}

// `record_f64` is not overridden, so credential redaction for floats
// rides on the `Visit` default forwarding to `record_debug`. Pin it:
// a future `record_f64` override must not silently open a leak.
#[test]
fn float_credential_fields_are_redacted() {
    let output = capture_event(|| {
        event!(Level::INFO, secret_score = 9.75_f64, ratio = 1.25_f64);
    });
    assert!(!output.contains("9.75"), "float secret leaked: {output:?}");
    assert!(output.contains("secret_score=[REDACTED]"), "{output:?}");
    assert!(output.contains("ratio=1.25"), "{output:?}");
}

// Red (2026-12-29): credential names that segment into an `api`/`key`
// or `private`/`key` pair anywhere in the name, acronym-led camelCase
// (`APIToken`, `PINCode`), `passphrase`, and numbered fields
// (`password1`) all printed in plain text. The exact-name specials
// (`api_key`, `private_key`, `privateKey`) covered only those three
// spellings; `api_key_enc` is a real field name in this repo.
#[test]
fn compound_and_acronym_credential_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            apiKey = "leak-api-key-camel",
            api_key_enc = "leak-api-key-enc",
            my_private_key = "leak-private-prefix",
            private_key_id = "leak-private-id",
            APIToken = "leak-api-token-acronym",
            PINCode = 9876_u64,
            passphrase = "leak-passphrase",
            password1 = "leak-password-numbered",
            v2Token = "leak-v2-token",
            user = "cashier-4"
        );
    });
    for leaked in [
        "leak-api-key-camel",
        "leak-api-key-enc",
        "leak-private-prefix",
        "leak-private-id",
        "leak-api-token-acronym",
        "9876",
        "leak-passphrase",
        "leak-password-numbered",
        "leak-v2-token",
    ] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "apiKey",
        "api_key_enc",
        "my_private_key",
        "private_key_id",
        "APIToken",
        "PINCode",
        "passphrase",
        "password1",
        "v2Token",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-4"),
        "ordinary fields stay: {output:?}"
    );
}

// A numbered credential pair is still a credential pair: `password1`
// redacts because trailing digits are not part of a segment's identity,
// and the same must hold for the FIRST segment of an `api`/`key` or
// `private`/`key` pair, not only the second. `api1_key`, `private1_key`
// and `api2Key` printed in plain text while `api_key1` redacted.
#[test]
fn numbered_credential_pair_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            api1_key = "leak-api1-key",
            private1_key = "leak-private1-key",
            api2Key = "leak-api2-key-camel",
            user = "cashier-5"
        );
    });
    for leaked in ["leak-api1-key", "leak-private1-key", "leak-api2-key-camel"] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in ["api1_key", "private1_key", "api2Key"] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-5"),
        "ordinary fields stay: {output:?}"
    );
}

// Dotted and hyphenated spellings segment like snake_case: a field
// named `user.password` or `auth-token` (spellings other callsites can
// produce even though the `event!` macro cannot spell them as idents)
// is the same credential, and `api.key` is the same pair as `api_key`.
#[test]
fn dotted_and_hyphenated_credential_fields_are_redacted() {
    for name in ["user.password", "auth-token", "api.key", "x.private-key"] {
        assert!(is_credential_field(name), "{name} must redact");
    }
    for name in ["user.name", "shipping", "tokenizer"] {
        assert!(!is_credential_field(name), "{name} must not redact");
    }
}

// ── Mutation pins + credential segments (2026-12-30, slice B) ───────
// The segment list lacked the auth/payment credential names below
// (a recorded residual), so `auth`, `otp_code`, `cvv`, `cookie`,
// `bearer`, the one-word `privatekey`, and the reversed pairs
// `key_api`/`key_private` printed in plain text. Multi-digit
// numbering, printable Unicode, and a capitalised `Message` field
// were mutation survivors in the same batch.

#[test]
fn auth_and_payment_credential_segments_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            auth = "leak-auth",
            authCode = "leak-auth-code",
            otp_code = "leak-otp",
            cvv = "leak-cvv",
            cookie = "leak-cookie",
            cookies = "leak-cookies",
            bearer = "leak-bearer",
            privatekey = "leak-privatekey",
            key_api = "leak-key-api",
            key_private = "leak-key-private",
            user = "cashier-6"
        );
    });
    for leaked in [
        "leak-auth",
        "leak-auth-code",
        "leak-otp",
        "leak-cvv",
        "leak-cookie",
        "leak-cookies",
        "leak-bearer",
        "leak-privatekey",
        "leak-key-api",
        "leak-key-private",
    ] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "auth",
        "authCode",
        "otp_code",
        "cvv",
        "cookie",
        "cookies",
        "bearer",
        "privatekey",
        "key_api",
        "key_private",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-6"),
        "ordinary fields stay: {output:?}"
    );
}

#[test]
fn multi_digit_numbered_credential_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            password12 = "leak-password-12",
            api_key12 = "leak-api-key-12",
            private_key2 = "leak-private-key-2",
            user = "cashier-7"
        );
    });
    for leaked in ["leak-password-12", "leak-api-key-12", "leak-private-key-2"] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in ["password12", "api_key12", "private_key2"] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    assert!(
        output.contains("cashier-7"),
        "ordinary fields stay: {output:?}"
    );
}

#[test]
fn printable_unicode_message_passes_through() {
    let output = capture_event(|| {
        event!(Level::INFO, message = "kopi \u{e9} \u{2615} siap");
    });
    assert_eq!(output, "kopi \u{e9} \u{2615} siap");
}

#[test]
fn capitalised_message_is_an_ordinary_field() {
    let output = capture_event(|| {
        event!(Level::INFO, Message = "hi");
    });
    assert_eq!(output, " Message=\"hi\"");
}

// ── Twin hunt (2026-12-31, Coding Agent #3 slice C) ─────────────────
// The `api`/`private` + `key` pair rule missed the other credential
// pairs this repo actually carries: `midtrans.server_key` is a real
// credential settings key, and `master_key` / `encryption_key` /
// `signing_key` are real field names. A bare `session_id` is itself a
// bearer credential, `jwt`/`totp` are credential classes like `otp`,
// and `card_number` is a bearer value (gift-card balance/top-up by
// number; a payment PAN in the same shape). All printed in plain text.
// Ordinary `*_key` names (`idempotency_key`, `primary_key`) and
// `card_type` are not credentials and must stay visible.
#[test]
fn server_and_card_credential_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            server_key = "leak-server-key",
            accessKey = "leak-access-key",
            client_key = "leak-client-key",
            master_key = "leak-master-key",
            encryption_key = "leak-encryption-key",
            signing_key = "leak-signing-key",
            session_id = "leak-session-id",
            sessionId = "leak-session-camel",
            jwt = "leak-jwt",
            totp_code = "leak-totp",
            card_number = "leak-card-number",
            cardNumber = "leak-card-camel",
            idempotency_key = "idem-visible",
            primary_key = "pk-visible",
            card_type = "gift-visible",
            user = "cashier-8"
        );
    });
    for leaked in [
        "leak-server-key",
        "leak-access-key",
        "leak-client-key",
        "leak-master-key",
        "leak-encryption-key",
        "leak-signing-key",
        "leak-session-id",
        "leak-session-camel",
        "leak-jwt",
        "leak-totp",
        "leak-card-number",
        "leak-card-camel",
    ] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "server_key",
        "accessKey",
        "client_key",
        "master_key",
        "encryption_key",
        "signing_key",
        "session_id",
        "sessionId",
        "jwt",
        "totp_code",
        "card_number",
        "cardNumber",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    // The dotted settings-key spelling segments the same way.
    assert!(is_credential_field("midtrans.server_key"));
    for visible in ["idem-visible", "pk-visible", "gift-visible", "cashier-8"] {
        assert!(output.contains(visible), "ordinary fields stay: {output:?}");
    }
}

// ── Mutation pins (2026-12-31, Coding Agent #3 slice B) ─────────────
// A 17-mutant batch found `field.name() == "message"` executing
// without an exactness assertion: widening it to a prefix match
// survived, which would print `message_id`/`message_text` as the
// bare message (name dropped, value unquoted) instead of ordinary
// fields. Only the exact `message` field is the message.
#[test]
fn message_prefixed_fields_are_ordinary_fields() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            message_id = "m-1\nforged",
            message_text = ?"plain"
        );
    });
    assert_eq!(
        output, " message_id=\"m-1\\nforged\" message_text=\"plain\"",
        "message-prefixed fields keep their name and quoting: {output:?}"
    );
}

// CamelCase segmentation splits `passWord`/`passPhrase` into
// pass+word / pass+phrase, so the one-word `password`/`passphrase`
// segments never appear and the value printed. A bare `gift_card`
// field carries the bearer number (or a whole-card Debug containing
// it), and `licence_key`/`license_key` is the paid licence
// credential -- none matched a segment or a key-owner pair. Ordinary
// neighbours (`pass_count`, `gift_type`, `licence_tier`) stay visible.
#[test]
fn split_compound_and_bearer_product_fields_are_redacted() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            passWord = "leak-pass-word-camel",
            pass_word = "leak-pass-word-snake",
            passPhrase = "leak-pass-phrase-camel",
            gift_card = "leak-gift-card",
            giftCard = "leak-gift-card-camel",
            giftcard = "leak-giftcard-oneword",
            licence_key = "leak-licence-key",
            license_key = "leak-license-key",
            licenseKey = "leak-license-key-camel",
            pass_count = 3_u64,
            gift_type = "promo-visible",
            licence_tier = "pro-visible"
        );
    });
    for leaked in [
        "leak-pass-word-camel",
        "leak-pass-word-snake",
        "leak-pass-phrase-camel",
        "leak-gift-card",
        "leak-gift-card-camel",
        "leak-giftcard-oneword",
        "leak-licence-key",
        "leak-license-key",
        "leak-license-key-camel",
    ] {
        assert!(!output.contains(leaked), "{leaked} leaked: {output:?}");
    }
    for name in [
        "passWord",
        "pass_word",
        "passPhrase",
        "gift_card",
        "giftCard",
        "giftcard",
        "licence_key",
        "license_key",
        "licenseKey",
    ] {
        assert!(
            output.contains(&format!("{name}=[REDACTED]")),
            "{name} must redact: {output:?}"
        );
    }
    for visible in ["pass_count=3", "promo-visible", "pro-visible"] {
        assert!(output.contains(visible), "ordinary fields stay: {output:?}");
    }
}

// ── Unicode separator / bidi log forging (2027-01-01, Agent #3 slice A) ──
// `push_escaped` escaped only Cc controls, so U+2028/U+2029 (rendered as
// line breaks by log viewers) and the bidi controls (embeddings/override
// U+202A..U+202E, isolates U+2066..U+2069, marks U+200E/U+200F/U+061C)
// passed through raw in a message: a customer or product name formatted
// into a message could forge a second log line or visually reorder the
// real one. This was the recorded residual on the earlier redaction
// entries; the module doc claims a value must not forge extra log lines.
#[test]
fn message_unicode_separators_and_bidi_controls_are_escaped() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            message = "a\u{2028}b\u{2029}c\u{202e}d\u{2066}e\u{200f}f\u{61c}g"
        );
    });
    for raw in [
        '\u{2028}', '\u{2029}', '\u{202e}', '\u{2066}', '\u{200f}', '\u{61c}',
    ] {
        assert!(
            !output.contains(raw),
            "raw U+{:04X} emitted: {output:?}",
            raw as u32
        );
    }
    assert_eq!(
        output,
        r"a\u{2028}b\u{2029}c\u{202e}d\u{2066}e\u{200f}f\u{61c}g"
    );
}

#[test]
fn str_and_debug_fields_escape_unicode_separators_and_bidi() {
    let output = capture_event(|| {
        event!(
            Level::INFO,
            note = "x\u{2028}y\u{202e}z",
            detail = ?"p\u{2029}q\u{2066}r"
        );
    });
    for raw in ['\u{2028}', '\u{2029}', '\u{202e}', '\u{2066}'] {
        assert!(
            !output.contains(raw),
            "raw U+{:04X} emitted: {output:?}",
            raw as u32
        );
    }
    assert!(output.contains(r"\u{2028}"), "{output:?}");
    assert!(output.contains(r"\u{202e}"), "{output:?}");
}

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
    let buf = Arc::new(Mutex::new(String::new()));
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

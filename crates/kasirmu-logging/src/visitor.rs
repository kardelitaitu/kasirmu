/*
last audited 25-07-26 by RSA-Agent (kasirmu-logging slice A: verified)
crate: kasirmu-logging | status: SAFE | lint: CLEAN
findings: clean — sibling tests per convention
next: none | perf: N/A
*/
//! Shared visitor for formatting `tracing` event fields into plain text.
//!
//! [`MessageVisitor`] collects all fields from a `tracing::Event` into
//! a plain-text string suitable for output channels that don't support
//! structured data.
//!
//! No production caller exists today: the initialisers format through
//! `tracing-subscriber`'s fmt layer, not this visitor. It stays public
//! for plain-text channels, so it is held to the same standard as a
//! log line: string values are quoted and escaped (a newline or ANSI
//! escape in a value must not forge extra log lines), control
//! characters in the message are escaped, and credential-shaped field
//! names are redacted instead of printed.

/// Collects event fields into a plain-text message string.
///
/// The `message` field is formatted without quotes, with control
/// characters escaped. Other fields are appended as `name=value`
/// pairs; string values are quoted/escaped, and credential-shaped
/// field names (see `is_credential_field`) print as `[REDACTED]`.
pub struct MessageVisitor<'a>(
    /// Output buffer — formatted event fields are appended into this string.
    pub &'a mut String,
);

/// Whether a field name looks like it carries a credential.
///
/// Matched on segments -- `_`-separated or camelCase humps -- so
/// `api_token`, `refresh_token`, `accessToken` and `clientSecret` all
/// redact while `token_count` -- a count, not a credential -- does
/// not... it does: `token` is a segment there too. That false positive
/// is accepted deliberately: redacting a count is a cosmetic loss,
/// printing a token is a leak, and the segment rule stays predictable.
/// (`shipping` does not match: segments, not substrings.)
fn is_credential_field(name: &str) -> bool {
    const SEGMENTS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "authorization",
        "credential",
        "credentials",
        "pin",
    ];
    // Split on `_` and on a lowercase/digit -> uppercase hump, so the
    // camelCase spellings JSON APIs use segment like the snake_case
    // ones: `accessToken` is `access` + `Token`, not one unknown word
    // that slips past the list above.
    let mut segment = String::new();
    let mut segments: Vec<String> = Vec::new();
    let mut previous_was_lower_or_digit = false;
    for ch in name.chars() {
        if ch == '_' {
            segments.push(std::mem::take(&mut segment));
            previous_was_lower_or_digit = false;
        } else {
            if ch.is_ascii_uppercase() && previous_was_lower_or_digit {
                segments.push(std::mem::take(&mut segment));
            }
            segment.push(ch.to_ascii_lowercase());
            previous_was_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        }
    }
    segments.push(segment);
    segments
        .iter()
        .any(|segment| SEGMENTS.contains(&segment.as_str()))
        || name.eq_ignore_ascii_case("api_key")
        || name.eq_ignore_ascii_case("private_key")
        || name.eq_ignore_ascii_case("privateKey")
}

/// Append `value` with control characters escaped (`\n`, `\r`, `\t`,
/// other controls as `\u{..}`), so it cannot forge extra log lines or
/// smuggle terminal escapes. Printable text, including non-ASCII,
/// passes through unchanged.
fn push_escaped(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{{{:x}}}", ch as u32)),
            ch => out.push(ch),
        }
    }
}

impl MessageVisitor<'_> {
    fn record_redacted(&mut self, field: &tracing::field::Field) {
        self.0.push_str(&format!(" {}=[REDACTED]", field.name()));
    }
}

impl tracing::field::Visit for MessageVisitor<'_> {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            push_escaped(self.0, value);
        } else if is_credential_field(field.name()) {
            self.record_redacted(field);
        } else {
            // Debug formatting quotes and escapes the value, so a
            // newline/quote/ESC inside it cannot break the line shape.
            self.0.push_str(&format!(" {}={value:?}", field.name()));
        }
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            // The message's Debug is its raw formatted text; escape
            // controls so it cannot forge lines either.
            push_escaped(self.0, &format!("{value:?}"));
        } else if is_credential_field(field.name()) {
            self.record_redacted(field);
        } else {
            // A custom Debug impl can emit raw newlines; escape the
            // rendered form, not just string values.
            let rendered = format!("{value:?}");
            self.0.push_str(&format!(" {}=", field.name()));
            push_escaped(self.0, &rendered);
        }
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if is_credential_field(field.name()) {
            self.record_redacted(field);
        } else {
            self.0.push_str(&format!(" {}={}", field.name(), value));
        }
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        if is_credential_field(field.name()) {
            self.record_redacted(field);
        } else {
            self.0.push_str(&format!(" {}={}", field.name(), value));
        }
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        if is_credential_field(field.name()) {
            self.record_redacted(field);
        } else {
            self.0.push_str(&format!(" {}={}", field.name(), value));
        }
    }
}

#[cfg(test)]
#[path = "visitor_tests.rs"]
mod tests;

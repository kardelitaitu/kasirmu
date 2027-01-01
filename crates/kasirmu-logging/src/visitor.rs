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
///
/// A credential-owner segment (`api`, `private`, `server`, `access`,
/// `client`, `master`, `encryption`, `signing`) next to a `key`
/// segment also redacts, in either order and wherever the pair sits:
/// `apiKey`, `api_key_enc` and `midtrans.server_key` (real names in
/// this repo), `my_private_key`, `private_key_id` and the reversed
/// `key_api`/`key_private` are the same credential as the exact
/// `api_key`/`private_key` spellings. Ordinary `*_key` names
/// (`idempotency_key`, `primary_key`) stay visible. A `card` segment
/// next to `number` redacts too: a card number is a bearer value
/// (gift-card balance/top-up by number, a payment PAN in the same
/// shape), while `card_type` stays. The auth/payment names (`auth`,
/// `otp`, `cvv`, `cookie`, `bearer`), the bearer-shaped `session`,
/// `jwt` and `totp`, and the one-word `privatekey` are segments in
/// their own right. Segmentation splits the compound credentials
/// themselves -- `passWord` is `pass` + `word`, `passPhrase` is
/// `pass` + `phrase` -- so those pairs redact too, as does
/// `gift` + `card` (a bare `gift_card` field carries the bearer
/// number, or a whole-card Debug containing it; the one-word
/// `giftcard` is a segment). `licence`/`license` join the key
/// owners: the licence key is the paid credential.
/// Acronym-led camelCase segments at the acronym's end
/// (`APIToken` is `API` + `Token`, `PINCode` is `PIN` + `Code`), and
/// a numbered field (`password1`, `api1_key`) matches its unnumbered segment.
fn is_credential_field(name: &str) -> bool {
    const SEGMENTS: &[&str] = &[
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "authorization",
        "credential",
        "credentials",
        "pin",
        "auth",
        "bearer",
        "cookie",
        "cookies",
        "cvv",
        "otp",
        "privatekey",
        "session",
        "jwt",
        "totp",
        "giftcard",
    ];
    // Split on `_`/`-`/`.` and on camelCase humps, so the camelCase
    // spellings JSON APIs use segment like the snake_case ones:
    // `accessToken` is `access` + `Token`, not one unknown word that
    // slips past the list above. An uppercase run ending in a
    // lowercase letter splits before its last uppercase letter, so
    // `APIToken` is `API` + `Token` rather than one unknown word.
    let chars: Vec<char> = name.chars().collect();
    let mut segment = String::default();
    let mut segments: Vec<String> = Vec::new();
    for (index, &ch) in chars.iter().enumerate() {
        if ch == '_' || ch == '-' || ch == '.' {
            let completed = std::mem::take(&mut segment);
            segments.push(completed);
            continue;
        }
        let previous = index.checked_sub(1).map(|prev| chars[prev]);
        let next = chars.get(index + 1).copied();
        let hump = ch.is_ascii_uppercase()
            && previous.is_some_and(|prev| prev.is_ascii_lowercase() || prev.is_ascii_digit());
        let acronym_end = ch.is_ascii_uppercase()
            && previous.is_some_and(|prev| prev.is_ascii_uppercase())
            && next.is_some_and(|next| next.is_ascii_lowercase());
        if (hump || acronym_end) && !segment.is_empty() {
            let completed = std::mem::take(&mut segment);
            segments.push(completed);
        }
        segment.push(ch.to_ascii_lowercase());
    }
    segments.push(segment);
    // A numbered credential field (`password1`) is still a credential;
    // trailing digits are not part of the segment's identity.
    fn unnumbered(segment: &str) -> &str {
        segment.trim_end_matches(|c: char| c.is_ascii_digit())
    }
    const KEY_OWNERS: &[&str] = &[
        "api",
        "private",
        "server",
        "access",
        "client",
        "master",
        "encryption",
        "signing",
        "licence",
        "license",
    ];
    segments
        .iter()
        .any(|segment| SEGMENTS.contains(&unnumbered(segment)))
        || segments.windows(2).any(|pair| {
            (KEY_OWNERS.contains(&unnumbered(&pair[0])) && unnumbered(&pair[1]) == "key")
                || (unnumbered(&pair[0]) == "key" && KEY_OWNERS.contains(&unnumbered(&pair[1])))
                || (unnumbered(&pair[0]) == "card" && unnumbered(&pair[1]) == "number")
                || (unnumbered(&pair[0]) == "pass"
                    && matches!(unnumbered(&pair[1]), "word" | "phrase"))
                || (unnumbered(&pair[0]) == "gift" && unnumbered(&pair[1]) == "card")
        })
}

/// Append `value` with control characters escaped (`\n`, `\r`, `\t`,
/// other controls as `\u{..}`), so it cannot forge extra log lines or
/// smuggle terminal escapes. The Unicode line/paragraph separators
/// (U+2028/U+2029, rendered as line breaks by log viewers) and the
/// bidi controls (embeddings/override, isolates, and the directional
/// marks) escape the same way: none of them is a Cc control, so
/// `is_control` alone let a formatted-in name forge a second line or
/// visually reorder the real one. Printable text, including
/// non-ASCII, passes through unchanged.
fn push_escaped(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            ch if ch.is_control()
                || matches!(
                    ch,
                    '\u{2028}'
                        | '\u{2029}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200e}'
                        | '\u{200f}'
                        | '\u{61c}'
                ) =>
            {
                out.push_str(&format!("\\u{{{:x}}}", ch as u32))
            }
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

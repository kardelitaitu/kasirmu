use super::*;

#[test]
fn template_parameter_text() {
    let p = TemplateParameter::text("Hello World");
    assert_eq!(p.param_type, "text");
    assert_eq!(p.text, Some("Hello World".into()));
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["type"], "text");
    assert_eq!(json["text"], "Hello World");
}

#[test]
fn template_parameter_currency() {
    let p = TemplateParameter::currency("IDR", 50000);
    assert_eq!(p.param_type, "currency");
    // N-1: code and amount are carried on the struct, not stubbed.
    assert_eq!(p.currency_code.as_deref(), Some("IDR"));
    assert_eq!(p.amount_1000, Some(50_000_000));
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["type"], "currency");
    assert_eq!(json["currency_code"], "IDR");
    assert_eq!(json["amount_1000"], 50_000_000);
}

#[test]
fn currency_fallback_uses_the_currency_minor_unit_exponent() {
    // The plain-text fallback (`fallback_value`) is the ONLY text a
    // client without the currency widget ever renders, so it must divide
    // by the currency's ISO-4217 exponent exactly as
    // `kasirmu_core::format_minor` does. IDR is exponent 0 — the minor
    // unit IS the Rupiah — so 50_000 renders "50000 IDR"; USD is exponent
    // 2 and renders "500.00 USD", not the raw "50000 USD"; KWD (exponent
    // 3) turns 12 fils into "0.012 KWD".
    let idr = TemplateParameter::currency("IDR", 50_000);
    assert_eq!(idr.text.as_deref(), Some("50000 IDR"));
    let usd = TemplateParameter::currency("USD", 50_000);
    assert_eq!(usd.text.as_deref(), Some("500.00 USD"));
    let kwd = TemplateParameter::currency("KWD", 12);
    assert_eq!(kwd.text.as_deref(), Some("0.012 KWD"));
    // amount_1000 is major units x 1000, so the multiplier from minor
    // units is 10^(3-exponent): IDR x1000, USD x10, KWD x1. Multiplying
    // every currency by 1000 rendered a $500.00 sale as $50,000 in the
    // currency widget while the fallback text said 500.00.
    assert_eq!(idr.amount_1000, Some(50_000_000));
    assert_eq!(usd.amount_1000, Some(500_000));
    assert_eq!(kwd.amount_1000, Some(12));
}

#[test]
fn currency_amount_1000_overflow_is_none_not_saturated() {
    // A saturated amount_1000 silently renders i64::MAX/1000 major units;
    // None lets the send path refuse instead of misstating the amount.
    let p = TemplateParameter::currency("IDR", i64::MAX);
    assert_eq!(p.amount_1000, None);
}

#[test]
fn template_parameter_text_has_no_currency_fields() {
    let p = TemplateParameter::text("Coffee");
    assert_eq!(p.currency_code, None);
    assert_eq!(p.amount_1000, None);
}

#[test]
fn notification_error_display() {
    let err = NotificationError::Api("invalid token".into());
    assert!(err.to_string().contains("invalid token"));

    let err = NotificationError::RateLimited {
        retry_after_seconds: 30,
        message: "too many requests".into(),
    };
    assert!(err.to_string().contains("30"));
    assert!(err.to_string().contains("too many requests"));
}

#[test]
fn notification_error_config() {
    let err = NotificationError::Config("WHATSAPP_ACCESS_TOKEN not set".into());
    assert!(err.to_string().contains("WHATSAPP_ACCESS_TOKEN"));
}

#[test]
fn notification_status_serialization() {
    let status = NotificationStatus {
        message_id: Some("wamid.abc123".into()),
        accepted: true,
        status: "accepted".into(),
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["message_id"], "wamid.abc123");
    assert_eq!(json["accepted"].as_bool(), Some(true));
}

#[test]
fn currency_unparseable_code_falls_back_to_usd_exponent() {
    // An unparseable code (wrong length, or a non-letter in an alpha-3
    // slot) falls back to USD's exponent 2 for BOTH renderings: the
    // fallback text divides by 100 and amount_1000 multiplies by 10.
    // An IDR-exponent fallback would render "50000 <code>" /
    // 50_000_000 and a KWD-exponent one "50.000 <code>" / 50_000, so
    // these values discriminate the fallback. The original code is
    // retained verbatim — construction must not silently relabel the
    // amount as USD (the send path refuses non-ISO codes outright).
    // Note: foundation's exponent table only yields 0/2/3, so the
    // exponent-1 factor arm in `currency` is defensive and cannot be
    // reached through any constructible `Currency`.
    for code in ["US", "U1D", "USDD"] {
        let p = TemplateParameter::currency(code, 50_000);
        assert_eq!(p.text.as_deref(), Some(format!("500.00 {code}").as_str()));
        assert_eq!(p.amount_1000, Some(500_000), "code {code}");
        assert_eq!(p.currency_code.as_deref(), Some(code));
    }
}

#[test]
fn notification_error_display_prefixes_are_exact() {
    // Exact strings, not `contains`: handlers log these and operators
    // grep them, so a reworded/dropped prefix is a behavior change.
    assert_eq!(
        NotificationError::Api("invalid token".into()).to_string(),
        "whatsapp API error: invalid token"
    );
    assert_eq!(
        NotificationError::InvalidPhoneNumber("too few digits".into()).to_string(),
        "invalid phone number: too few digits"
    );
    assert_eq!(
        NotificationError::TemplateNotFound("order_confirmed".into()).to_string(),
        "template not found: order_confirmed"
    );
    assert_eq!(
        NotificationError::InvalidRequest("text body must not be empty".into()).to_string(),
        "invalid request: text body must not be empty"
    );
}

#[test]
fn notification_error_network_display_wraps_the_reqwest_error() {
    // A header value with a newline fails request building locally —
    // a deterministic reqwest::Error with no network involved. The
    // `#[from]` conversion must land in `Network` and Display must
    // keep the "network error: " prefix ahead of reqwest's message.
    let req_err = reqwest::Client::new()
        .get("https://example.invalid/")
        .header("x-test", "bad\nvalue")
        .build()
        .unwrap_err();
    let inner = req_err.to_string();
    let err = NotificationError::from(req_err);
    assert!(matches!(err, NotificationError::Network(_)), "{err:?}");
    assert_eq!(err.to_string(), format!("network error: {inner}"));
}

#[test]
fn webhook_non_hex_64_char_signature_is_invalid_not_an_error() {
    // Right length, wrong alphabet: hex decoding fails and the
    // signature is simply not valid — Ok(false), never a Config or
    // other server error a webhook handler would 500 on. The mixed
    // case pins that one bad digit anywhere fails the whole decode.
    for sig in ["z".repeat(64), format!("{}z", "a".repeat(63))] {
        assert!(
            !verify_webhook_hmac(Some("test-secret"), b"payload", &format!("sha256={sig}"))
                .unwrap(),
            "signature {sig}"
        );
    }
}

#[test]
fn currency_parameter_without_amount_or_fallback_is_refused() {
    // Overflow in `currency()` yields amount_1000 == None so the send
    // path must refuse rather than render a saturated/wrong amount;
    // a hand-built currency parameter with no (or empty) fallback text
    // would render blank on clients without the currency widget.
    // Both are local InvalidRequest refusals, never sent to Meta.
    let overflow = TemplateParameter::currency("IDR", i64::MAX);
    assert_eq!(overflow.amount_1000, None);
    for param in [
        overflow,
        TemplateParameter {
            param_type: "currency".into(),
            text: None,
            currency_code: Some("IDR".into()),
            amount_1000: Some(50_000_000),
        },
        TemplateParameter {
            param_type: "currency".into(),
            text: Some(String::default()),
            currency_code: Some("IDR".into()),
            amount_1000: Some(50_000_000),
        },
    ] {
        let err = validate_template_request("order_confirmed", &[param], Some("id")).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "{err:?}"
        );
    }
    // The well-formed counterpart passes, so the refusals above are
    // about the missing fields, not the currency type itself.
    validate_template_request(
        "order_confirmed",
        &[TemplateParameter::currency("IDR", 50_000)],
        Some("id"),
    )
    .unwrap();
}

#[test]
fn malformed_language_code_is_refused() {
    // A language code with spaces, slashes, punctuation or non-ASCII
    // letters is not a BCP 47 tag Meta can resolve; sending it verbatim
    // loses the message at the provider instead of refusing locally.
    // (Empty language is already pinned in whatsapp_tests; this pins
    // the character-set arm.)
    for lang in ["en US", "en/US", "id!", "en.", "é"] {
        let err = validate_template_request("order_confirmed", &[], Some(lang)).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "lang {lang:?} -> {err:?}"
        );
    }
    for lang in ["id", "en_US", "pt-BR", "zh-Hans-CN"] {
        validate_template_request("order_confirmed", &[], Some(lang))
            .unwrap_or_else(|e| panic!("lang {lang:?} refused: {e:?}"));
    }
    validate_template_request("order_confirmed", &[], None).unwrap();
}

/// Mutation pins (2026-12-29 slice): three validation boundaries
/// survived manual mutation — a zero currency amount refused
/// (`<= 0`), uppercase template names allowed, and tab characters
/// allowed in template text parameters. Meta template names are
/// lowercase/digits/underscore only, and template parameters may
/// carry neither newlines nor tabs; a zero-total sale is still a
/// legitimate currency parameter.
#[test]
fn template_request_validation_boundaries_are_exact() {
    // Zero amount is legitimate; only negative amounts refuse.
    validate_template_request(
        "order_confirmed",
        &[TemplateParameter::currency("IDR", 0)],
        Some("id"),
    )
    .expect("zero currency amount must be accepted");

    // Uppercase (and hyphenated) template names refuse locally.
    for name in ["Order_Confirmed", "order-confirmed", "order confirmed"] {
        let err = validate_template_request(name, &[], Some("id")).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "{name:?}: {err:?}"
        );
    }
    validate_template_request("order_confirmed_2", &[], Some("id"))
        .expect("lowercase/digit/underscore name must be accepted");

    // Tab is refused exactly like newline in a text parameter.
    for text in ["a\tb", "a\nb"] {
        let err = validate_template_request(
            "order_confirmed",
            &[TemplateParameter::text(text)],
            Some("id"),
        )
        .unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "{text:?}: {err:?}"
        );
    }
    validate_template_request(
        "order_confirmed",
        &[TemplateParameter::text("a b")],
        Some("id"),
    )
    .expect("plain spaced text must be accepted");
}

/// Mutation pins (2026-12-30 slice B): six non-equivalent mutants of
/// the lib.rs validation cluster survived the 168-test suite — the
/// E.164 digit-count bounds were only pinned from inside (7 and 15
/// accepted, 3 and 23 refused), an empty template text parameter, a
/// lowercase currency code (the `Currency` parser normalises case, so
/// the uppercase check is the only guard), a currency amount of
/// exactly -1, and the 4096 limit counted in bytes instead of
/// characters. Each assertion below is the smallest input that
/// discriminates the mutant from the production rule.
#[test]
fn lib_validation_mutation_boundaries_are_exact() {
    // E.164: 6 digits is too few and 16 is too many; 7 and 15 pass.
    for bad in ["+123456", "+1234567890123456"] {
        let err = validate_phone_number(bad).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidPhoneNumber(_)),
            "{bad:?} -> {err:?}"
        );
    }
    validate_phone_number("+1234567").unwrap();
    validate_phone_number("+123456789012345").unwrap();

    // An empty template text parameter renders as a blank placeholder
    // at Meta; refuse locally like the newline/tab shapes.
    let err = validate_template_request(
        "order_confirmed",
        &[TemplateParameter::text("")],
        Some("id"),
    )
    .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );

    // Currency codes are uppercase ISO-4217 on the wire. The parser
    // would normalise "idr" to IDR, so only the uppercase check
    // refuses it — and the amount is refused at exactly -1, not
    // merely at large negatives.
    for param in [
        TemplateParameter {
            param_type: "currency".into(),
            text: Some("50000 idr".into()),
            currency_code: Some("idr".into()),
            amount_1000: Some(50_000_000),
        },
        TemplateParameter {
            param_type: "currency".into(),
            text: Some("-1 IDR".into()),
            currency_code: Some("IDR".into()),
            amount_1000: Some(-1),
        },
    ] {
        let err = validate_template_request("order_confirmed", &[param], Some("id")).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "{err:?}"
        );
    }

    // Meta's 4096 limit is characters, not bytes: 4096 two-byte
    // characters send, 4097 refuse.
    validate_text_body(&"é".repeat(4096)).unwrap();
    let err = validate_text_body(&"é".repeat(4097)).unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
}

#[test]
fn webhook_overlong_signature_with_valid_prefix_is_invalid() {
    // Mutation survivor (2026-12-30): relaxing the signature length
    // gate from `!= 64` to `< 64` changed no test outcome, because an
    // overlong hex signature still fails HMAC verification. That makes
    // the mutant equivalent today, but the invariant it relies on —
    // a correct HMAC followed by extra hex must NOT verify, i.e. no
    // truncation acceptance — was itself unpinned. Pin it directly:
    // the exact signature verifies, every lengthened or shortened
    // variant is Ok(false), never an error.
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"test-secret").unwrap();
    mac.update(b"payload");
    let valid = hex::encode(mac.finalize().into_bytes());
    assert_eq!(valid.len(), 64);
    assert!(
        verify_webhook_hmac(Some("test-secret"), b"payload", &format!("sha256={valid}")).unwrap()
    );
    for sig in [
        format!("{valid}00"),
        format!("{valid}0"),
        valid[..63].to_string(),
        valid[..62].to_string(),
    ] {
        assert!(
            !verify_webhook_hmac(Some("test-secret"), b"payload", &format!("sha256={sig}"))
                .unwrap(),
            "signature length {} must not verify",
            sig.len()
        );
    }
}

#[test]
fn currency_parameter_with_overlong_code_is_refused() {
    // Mutation survivor (2026-12-30): relaxing the currency-code
    // length gate from `!= 3` to `< 3` changed no test outcome. Pin
    // the refusal itself so an overlong code can never reach Meta
    // verbatim, whatever the ISO-4217 parser does with it.
    for code in ["IDRX", "ID", "IDR "] {
        let param = TemplateParameter {
            param_type: "currency".into(),
            text: Some("50000 IDR".into()),
            currency_code: Some(code.into()),
            amount_1000: Some(50_000_000),
        };
        let err = validate_template_request("order_confirmed", &[param], Some("id")).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "code {code:?}: {err:?}"
        );
    }
}

#[test]
fn whitespace_only_template_parameters_are_refused() {
    // A whitespace-only text parameter renders as a blank placeholder
    // at Meta, like the empty parameter already refused; the same
    // holds for a currency parameter's fallback text.
    let err = validate_template_request(
        "order_confirmed",
        &[TemplateParameter::text("   ")],
        Some("id"),
    )
    .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );

    let param = TemplateParameter {
        param_type: "currency".into(),
        text: Some("  ".into()),
        currency_code: Some("IDR".into()),
        amount_1000: Some(50_000_000),
    };
    let err = validate_template_request("order_confirmed", &[param], Some("id")).unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
}

#[test]
fn currency_constructor_canonicalises_code_spelling() {
    // `Currency`'s parser defines "idr"/"Usd" as the same currency as
    // IDR/USD (it normalises case, and the constructor already relies
    // on that for the exponent), but the constructor stored the code
    // verbatim — so its own output then failed
    // `validate_template_request`'s uppercase ISO-4217 check and the
    // receipt/order-confirmation send was refused locally before any
    // network call. The producer canonicalises; a hand-built
    // lowercase parameter is still refused at the door (pinned in
    // `lib_validation_mutation_boundaries_are_exact`).
    let idr = TemplateParameter::currency("idr", 50_000);
    assert_eq!(idr.currency_code.as_deref(), Some("IDR"));
    assert_eq!(idr.text.as_deref(), Some("50000 IDR"));
    assert_eq!(idr.amount_1000, Some(50_000_000));
    validate_template_request("order_confirmed", &[idr], Some("id")).unwrap();

    let usd = TemplateParameter::currency("Usd", 50_000);
    assert_eq!(usd.currency_code.as_deref(), Some("USD"));
    assert_eq!(usd.text.as_deref(), Some("500.00 USD"));
    assert_eq!(usd.amount_1000, Some(500_000));
    validate_template_request("order_confirmed", &[usd], Some("id")).unwrap();
}

#[test]
fn template_parameter_control_characters_are_refused_in_both_arms() {
    // Parity between the two rendered-text arms: a text parameter
    // refuses newlines/tabs locally, but a carriage return (the
    // other half of a CRLF line ending) and other control
    // characters slipped through, and a currency parameter's
    // fallback text -- rendered as parameter text on clients
    // without the currency widget -- had no control check at all.
    // Both shapes reached Meta verbatim and lost the message at
    // the provider instead of refusing locally.
    for text in ["a\rb", "a\u{b}b", "a\u{0}b"] {
        let err = validate_template_request(
            "order_confirmed",
            &[TemplateParameter::text(text)],
            Some("id"),
        )
        .unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "text {text:?} -> {err:?}"
        );
    }
    for fallback in ["50000\nIDR", "50000\rIDR", "50000\tIDR"] {
        let param = TemplateParameter {
            param_type: "currency".into(),
            text: Some(fallback.into()),
            currency_code: Some("IDR".into()),
            amount_1000: Some(50_000_000),
        };
        let err = validate_template_request("order_confirmed", &[param], Some("id")).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "fallback {fallback:?} -> {err:?}"
        );
    }
    // The well-formed counterparts still pass, so the refusals are
    // about the control characters, not the parameter types.
    validate_template_request(
        "order_confirmed",
        &[TemplateParameter::text("a b")],
        Some("id"),
    )
    .unwrap();
    validate_template_request(
        "order_confirmed",
        &[TemplateParameter::currency("IDR", 50_000)],
        Some("id"),
    )
    .unwrap();
}

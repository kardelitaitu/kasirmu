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
    assert_eq!(json["accepted"], true);
}

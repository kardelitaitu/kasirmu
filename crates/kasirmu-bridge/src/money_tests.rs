use super::*;

#[test]
fn serializes_snake_case_minor_units() {
    let dto = MoneyDto {
        minor_units: 1500,
        currency: "IDR".into(),
    };
    assert_eq!(
        serde_json::to_value(&dto).expect("serialize"),
        serde_json::json!({"minor_units": 1500, "currency": "IDR"})
    );
}

#[test]
fn deserializes_both_minor_units_spellings() {
    // Snake_case: products / variants / receivables / payables wire.
    let snake: MoneyDto =
        serde_json::from_value(serde_json::json!({"minor_units": 350, "currency": "USD"}))
            .expect("snake_case");
    assert_eq!(snake.minor_units, 350);
    // CamelCase: hardware print payloads (deserialize-only on the wire).
    let camel: MoneyDto =
        serde_json::from_value(serde_json::json!({"minorUnits": 350, "currency": "USD"}))
            .expect("camelCase alias");
    assert_eq!(camel.minor_units, 350);
    assert_eq!(camel.currency, "USD");
}

#[test]
fn to_money_validates_currency() {
    let ok = MoneyDto {
        minor_units: 100,
        currency: "IDR".into(),
    }
    .to_money()
    .expect("valid currency");
    assert_eq!(ok.minor_units, 100);
    let err = MoneyDto {
        minor_units: 100,
        currency: "XX".into(),
    }
    .to_money()
    .expect_err("unknown currency must fail");
    assert!(format!("{err:?}").contains("invalid currency code 'XX'"));
}

#[test]
fn from_money_round_trips() {
    let money = MoneyDto {
        minor_units: 42,
        currency: "USD".into(),
    }
    .to_money()
    .expect("valid currency");
    let dto = MoneyDto::from(money);
    assert_eq!(dto.minor_units, 42);
    assert_eq!(dto.currency, "USD");
}

// ── Slice 6: DTO validation sweep (blank / negative / overflow) ─────

#[test]
fn slice6_to_money_refuses_blank_and_malformed_currency_codes() {
    // Any three ASCII letters parse (XXX included — shape, not registry),
    // so the refusals pinned here are genuinely malformed shapes.
    for code in ["", " ", "ID", "IDRX", "I1R", " IDR", "IDR ", "12A"] {
        let err = MoneyDto {
            minor_units: 100,
            currency: code.into(),
        }
        .to_money()
        .expect_err("malformed currency must be refused");
        assert!(
            err.field == "currency" && err.message.contains("invalid currency code"),
            "{code:?} must refuse as a currency validation error, got {err:?}"
        );
    }
    // Lowercase normalises rather than refusing.
    let ok = MoneyDto {
        minor_units: 100,
        currency: "idr".into(),
    }
    .to_money()
    .expect("lowercase code normalises");
    assert_eq!(ok.currency.to_string(), "IDR");
}

#[test]
fn slice6_money_dto_deserialize_refuses_overflow_float_and_string_amounts() {
    // Overflow: one past i64::MAX must fail at the wire, never wrap.
    for json in [
        r#"{"minor_units":9223372036854775808,"currency":"IDR"}"#,
        r#"{"minor_units":-9223372036854775809,"currency":"IDR"}"#,
        r#"{"minor_units":1.5,"currency":"IDR"}"#,
        r#"{"minor_units":"1500","currency":"IDR"}"#,
        r#"{"minor_units":null,"currency":"IDR"}"#,
        r#"{"currency":"IDR"}"#,
        r#"{"minor_units":1500}"#,
        r#"{"minor_units":1500,"currency":""}"#,
    ] {
        // The empty-currency case deserializes (shape is to_money's job);
        // every other case must fail deserialization itself.
        let parsed: Result<MoneyDto, _> = serde_json::from_str(json);
        if json.contains(r#""currency":"""#) {
            let dto = parsed.expect("empty currency is a to_money refusal");
            assert!(dto.to_money().is_err());
        } else {
            assert!(parsed.is_err(), "{json} must not deserialize");
        }
    }
}

#[test]
fn slice6_money_dto_negative_and_extreme_amounts_round_trip() {
    // Money itself is signed (refunds/adjustments); the DTO must carry
    // negatives and the i64 extremes losslessly in both directions.
    for minor_units in [-1, i64::MIN, i64::MAX] {
        let dto = MoneyDto {
            minor_units,
            currency: "IDR".into(),
        };
        let money = dto.to_money().expect("signed money converts");
        assert_eq!(money.minor_units, minor_units);
        let back = MoneyDto::from(money);
        assert_eq!(back.minor_units, minor_units);
        let json = serde_json::to_string(&back).expect("serialize");
        let reparsed: MoneyDto = serde_json::from_str(&json).expect("reparse");
        assert_eq!(reparsed.minor_units, minor_units);
    }
}

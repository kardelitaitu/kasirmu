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

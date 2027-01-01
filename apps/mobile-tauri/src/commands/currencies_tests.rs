use super::*;

#[tokio::test]
async fn unscoped_default_currency_reads_a_fresh_install() {
    use tauri::Manager as _;
    let state = crate::state::AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    assert_eq!(get_default_currency(app.state()).await.unwrap(), None);
}

#[tokio::test]
async fn usd_has_exponent_2() {
    let info = currency_info("USD".into()).await.unwrap();
    assert_eq!(info.exponent, 2);
}

#[tokio::test]
async fn jpy_has_exponent_0() {
    let info = currency_info("JPY".into()).await.unwrap();
    assert_eq!(info.exponent, 0);
}

#[tokio::test]
async fn invalid_code_is_error() {
    assert!(currency_info("XX".into()).await.is_err());
}

#[test]
fn currency_info_debug_output() {
    let info = CurrencyInfo {
        code: "USD".into(),
        exponent: 2,
    };
    let d = format!("{info:?}");
    assert!(d.contains("USD"));
    assert!(d.contains("2"));
}

#[test]
fn currency_info_serialize() {
    let info = CurrencyInfo {
        code: "IDR".into(),
        exponent: 0,
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["code"], "IDR");
    assert_eq!(json["exponent"], 0);
}

#[test]
fn currency_dto_debug() {
    let dto = CurrencyDto {
        code: "EUR".into(),
        name: "Euro".into(),
        minor_exponent: 2,
        symbol: "€".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Euro"));
}

#[test]
fn currency_dto_serialize() {
    let dto = CurrencyDto {
        code: "JPY".into(),
        name: "Yen".into(),
        minor_exponent: 0,
        symbol: "¥".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["code"], "JPY");
    assert_eq!(json["minor_exponent"], 0);
}

#[test]
fn set_default_currency_args_deserialize() {
    let json = r#"{"code":"USD"}"#;
    let args: SetDefaultCurrencyArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.code, "USD");
}

#[test]
fn set_default_currency_args_debug() {
    let args = SetDefaultCurrencyArgs { code: "IDR".into() };
    let d = format!("{args:?}");
    assert!(d.contains("IDR"));
}

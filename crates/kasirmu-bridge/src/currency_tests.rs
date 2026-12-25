//! Unit tests for the currency command bodies (Wave-A test relocation: moved
//! out of `apps/desktop-client/src/commands/currencies_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `currency.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs and the pure lookup exactly as the desktop
//! sibling module did. The `currency_info` and DTO conformance cases need no
//! harness; the exchange-rate section appended from
//! `apps/desktop-client/src/commands/exchange_rates_tests.rs`, since renamed to desktop-tauri` drives the
//! global-database rate path through the crate's headless `TestBridge`.
//! The bridge's `currency_info` is a synchronous `&str` function (the
//! `String` + `async` form is the desktop `#[tauri::command]` wrapper), so the
//! three lookup cases dropped their `.await` and are plain `#[test]`s; the
//! asserted behaviour is unchanged.

use super::*;

#[test]
fn usd_has_exponent_2() {
    let info = currency_info("USD").unwrap();
    assert_eq!(info.exponent, 2);
}

#[test]
fn jpy_has_exponent_0() {
    let info = currency_info("JPY").unwrap();
    assert_eq!(info.exponent, 0);
}

#[test]
fn invalid_code_is_error() {
    assert!(currency_info("XX").is_err());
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

// ── exchange-rate coverage (CUR-05 / CUR-03) ────────────────────────
//
// Wave-A test relocation: the cases below moved out of
// `apps/desktop-tauri/src/commands/exchange_rates_tests.rs`. The pure
// validation cases call the bridge's `validate_create_rate_args` directly —
// the desktop shim keeps an `AppError`-returning adapter over this function,
// so its `AppError::Invalid` assertions map 1:1 onto `BridgeError::Invalid`.
// The `create_exchange_rate` cases drive the global-database path through
// the crate's headless `TestBridge` (the desktop mock app managed an
// `AppState::for_test` whose global DB is the same fully-migrated in-memory
// database).

use crate::testing::TestBridge;

fn args(from: &str, to: &str, effective_date: Option<&str>) -> CreateExchangeRateArgs {
    CreateExchangeRateArgs {
        from_currency: from.into(),
        to_currency: to.into(),
        rate_millionths: 920_000,
        source: None,
        effective_date: effective_date.map(String::from),
    }
}

// ── validate_create_rate_args pure-function coverage (CUR-05) ──

#[test]
fn validate_rejects_empty_from_currency() {
    let err = validate_create_rate_args(&args("", "IDR", None)).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("from_currency")));
}

#[test]
fn validate_rejects_empty_to_currency() {
    let err = validate_create_rate_args(&args("USD", "", None)).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("to_currency")));
}

#[test]
fn validate_rejects_zero_and_negative_rate() {
    let mut a = args("USD", "IDR", None);
    a.rate_millionths = 0;
    let err = validate_create_rate_args(&a).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("positive")));

    a.rate_millionths = -1;
    let err = validate_create_rate_args(&a).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("positive")));
}

#[test]
fn validate_rejects_non_iso_to_currency() {
    // to_currency is validated too — not just from_currency.
    let err = validate_create_rate_args(&args("USD", "US1", None)).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("to_currency")));
}

#[test]
fn validate_rejects_same_currency_pair() {
    let err = validate_create_rate_args(&args("USD", "USD", None)).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("differ")));
}

#[test]
fn validate_accepts_valid_input() {
    assert!(validate_create_rate_args(&args("USD", "IDR", Some("2026-08-11"))).is_ok());
    assert!(validate_create_rate_args(&args("USD", "IDR", None)).is_ok());
}

// ── CUR-05: field-level validation on create_exchange_rate ──

#[tokio::test]
async fn create_exchange_rate_rejects_same_currency_pair() {
    // A rate from USD to USD is semantically meaningless and must fail
    // with a field-specific error, not persist (CUR-05).
    let bridge = TestBridge::new();
    let err = create_exchange_rate(&bridge.ctx(), &args("USD", "USD", None))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        BridgeError::Invalid(msg) if msg.contains("from_currency")
    ));
}

#[tokio::test]
async fn create_exchange_rate_rejects_non_iso_currency_code() {
    // "US1" is not a valid ISO-4217 code; the DB FK would accept any
    // 3-letter code the currencies table contains, so the command must
    // validate shape up front (CUR-05).
    let bridge = TestBridge::new();
    let err = create_exchange_rate(&bridge.ctx(), &args("US1", "IDR", None))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        BridgeError::Invalid(msg) if msg.contains("from_currency")
    ));
}

#[tokio::test]
async fn create_exchange_rate_rejects_malformed_effective_date() {
    // 2026-02-30 does not exist; a strict YYYY-MM-DD parse must reject
    // it with a field-specific error instead of persisting a date the
    // "latest effective rate" selection can never match (CUR-05).
    let bridge = TestBridge::new();
    let err = create_exchange_rate(&bridge.ctx(), &args("USD", "IDR", Some("2026-02-30")))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        BridgeError::Invalid(msg) if msg.contains("effective_date")
    ));
}

#[tokio::test]
async fn create_exchange_rate_accepts_valid_input() {
    // Positive path: valid pair + ISO codes + strict date persist and
    // round-trip through the DTO.
    let bridge = TestBridge::new();
    let dto = create_exchange_rate(&bridge.ctx(), &args("USD", "IDR", Some("2026-08-11")))
        .await
        .unwrap();
    assert_eq!(dto.from_currency, "USD");
    assert_eq!(dto.to_currency, "IDR");
    assert_eq!(dto.rate_millionths, 920_000);
}

// ── Slice 6: DTO validation sweep ───────────────────────────────────

#[test]
fn slice6_currency_info_refuses_blank_and_malformed_codes() {
    for code in ["", " ", "US", "USDX", "U1D", " USD"] {
        let err = currency_info(code).expect_err("malformed code must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("invalid currency code")),
            "{code:?} must refuse as Invalid, got {err:?}"
        );
    }
    assert_eq!(currency_info("idr").unwrap().code, "IDR");
}

#[test]
fn slice6_validate_create_rate_args_refuses_blank_negative_and_overflow() {
    // Blank/whitespace pair members.
    for (from, to) in [(" ", "IDR"), ("USD", "\t"), ("", "")] {
        let err = validate_create_rate_args(&args(from, to, None))
            .expect_err("blank currency must be refused");
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }
    // Negative and extreme-negative rates.
    for rate in [-1, i64::MIN] {
        let mut a = args("USD", "IDR", None);
        a.rate_millionths = rate;
        let err = validate_create_rate_args(&a).expect_err("negative rate must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("positive")),
            "rate {rate} got {err:?}"
        );
    }
    // Malformed effective dates, including blank.
    for date in ["", "2026-13-01", "11/08/2026", "2026-02-30"] {
        let err = validate_create_rate_args(&args("USD", "IDR", Some(date)))
            .expect_err("malformed date must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("effective_date")),
            "date {date:?} got {err:?}"
        );
    }
}

#[tokio::test]
async fn slice6_set_default_currency_scoped_refuses_blank_code_before_session() {
    // CUR-03 order: code validation precedes session resolution, so even
    // a bogus token gets the Invalid refusal, never InvalidSession.
    let bridge = TestBridge::new();
    for code in ["", " ", "ID", "I1R"] {
        let err = set_default_currency_scoped(
            &bridge.ctx(),
            "bogus-token",
            &SetDefaultCurrencyArgs { code: code.into() },
        )
        .await
        .expect_err("blank/malformed code must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("invalid currency code")),
            "{code:?} got {err:?}"
        );
    }
}

// ── Slice 9: scoped + global doors ────────────────────────────────

#[tokio::test]
async fn slice9_currency_scoped_round_trip() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();

    assert_eq!(
        currency_info_scoped(&ctx, &read, "usd").await.unwrap().code,
        "USD"
    );
    assert!(matches!(
        currency_info_scoped(&ctx, "bogus", "USD").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(currency_info_scoped(&ctx, &read, "XX").await.is_err());
    assert!(
        !list_currencies_scoped(&ctx, &read)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        list_currencies_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));

    set_default_currency_scoped(&ctx, &edit, &SetDefaultCurrencyArgs { code: "IDR".into() })
        .await
        .unwrap();
    assert_eq!(
        get_default_currency_scoped(&ctx, &read)
            .await
            .unwrap()
            .as_deref(),
        Some("IDR")
    );
    // Read-only token refuses the write door; edit-only refuses reads.
    assert!(matches!(
        set_default_currency_scoped(&ctx, &read, &SetDefaultCurrencyArgs { code: "USD".into() })
            .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_default_currency_scoped(&ctx, &edit).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(
        get_default_currency_scoped(&ctx, &read)
            .await
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "refused write persists nothing"
    );

    let made = create_exchange_rate_scoped(&ctx, &edit, &args("USD", "IDR", Some("2026-08-11")))
        .await
        .unwrap();
    assert_eq!(made.rate_millionths, 920_000);
    let newer = {
        let mut a = args("USD", "IDR", Some("2026-08-12"));
        a.rate_millionths = 930_000;
        create_exchange_rate_scoped(&ctx, &edit, &a).await.unwrap()
    };
    assert_eq!(
        list_exchange_rates_scoped(&ctx, &read).await.unwrap().len(),
        2
    );
    let latest = list_latest_exchange_rates_scoped(&ctx, &read)
        .await
        .unwrap();
    assert_eq!(latest.len(), 1, "one row per pair");
    assert_eq!(latest[0].rate_millionths, 930_000);
    let as_of =
        get_latest_exchange_rate_scoped(&ctx, &read, "USD", "IDR", Some("2026-08-11".into()))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(as_of.rate_millionths, 920_000);
    assert!(
        get_latest_exchange_rate_scoped(&ctx, &read, "EUR", "IDR", None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        get_latest_exchange_rate_scoped(&ctx, &read, "", "", None)
            .await
            .unwrap()
            .is_none()
    );

    // Refusals: read token writes, invalid session, invalid args first.
    assert!(matches!(
        create_exchange_rate_scoped(&ctx, &read, &args("EUR", "IDR", None)).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_exchange_rate_scoped(&ctx, &read, &made.id).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_exchange_rates_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_exchange_rate_scoped(&ctx, "bogus", &args("USD", "USD", None)).await,
        Err(BridgeError::Invalid(_))
    ));

    delete_exchange_rate_scoped(&ctx, &edit, &newer.id)
        .await
        .unwrap();
    assert_eq!(
        list_exchange_rates_scoped(&ctx, &read).await.unwrap().len(),
        1
    );
}

#[tokio::test]
async fn slice9_currency_global_doors() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    assert!(!list_currencies(&ctx).await.unwrap().is_empty());
    set_default_currency(&ctx, "USD").await.unwrap();
    assert_eq!(
        get_default_currency(&ctx).await.unwrap().as_deref(),
        Some("USD")
    );
    // Legacy global door carries no code validation (scoped door does): pin truth.
    set_default_currency(&ctx, "XX").await.unwrap();
    set_default_currency(&ctx, "USD").await.unwrap();
    let made = create_exchange_rate(&ctx, &args("USD", "IDR", None))
        .await
        .unwrap();
    assert_eq!(list_exchange_rates(&ctx).await.unwrap().len(), 1);
    delete_exchange_rate(&ctx, &made.id).await.unwrap();
    assert!(list_exchange_rates(&ctx).await.unwrap().is_empty());
    // Deleting a ghost id: pin whichever truth the repo carries.
    let ghost = delete_exchange_rate(&ctx, "ghost-id").await;
    assert!(ghost.is_err() || list_exchange_rates(&ctx).await.unwrap().is_empty());
}

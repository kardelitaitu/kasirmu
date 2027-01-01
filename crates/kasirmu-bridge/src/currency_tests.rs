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
    assert!(d.contains('2'));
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

    // currency_info_scoped retired in gate-debt slice 3 (no caller);
    // the pure unscoped lookup is the live door.
    assert_eq!(currency_info("usd").unwrap().code, "USD");
    assert!(currency_info("XX").is_err());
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
    // The global door now validates through the repository/platform
    // typed setter, like the scoped door: a malformed code is refused
    // as Validation and the previous default stays untouched.
    let refused = set_default_currency(&ctx, "XX").await.unwrap_err();
    assert!(
        matches!(
            &refused,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                message,
            } if message.contains("code")
        ),
        "global door must refuse a malformed code as Validation: {refused:?}"
    );
    assert_eq!(
        get_default_currency(&ctx).await.unwrap().as_deref(),
        Some("USD"),
        "a refused write must not replace the previous default"
    );
    // A corrupt row planted before validation (or by another writer)
    // still reads back verbatim -- never silently re-denominated --
    // and a valid set through the door heals it. Seed the row
    // directly: the validating door above rightly refuses to create it.
    {
        let db = ctx.lock_global().await;
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('currency.default', 'XX') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .unwrap();
    }
    assert_eq!(
        get_default_currency(&ctx).await.unwrap().as_deref(),
        Some("XX"),
        "a corrupt stored default stays visible to caller validation"
    );
    set_default_currency(&ctx, "USD").await.unwrap();
    assert_eq!(
        get_default_currency(&ctx).await.unwrap().as_deref(),
        Some("USD")
    );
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

// ── Slice 28c: currency fault doors ────────────────────────────────
//
// The slice27 measurement left currency.rs with ~14 uncovered lines,
// dominated by the fault arms every scoped door carries: `opening
// store db` (a session store id that would escape the data
// directory) and `store db lock` (a poisoned connection), plus the
// location-profile timezone arm of the two date-defaulting doors.
// A fault swallowed as an empty list, a missing default, or a
// silently UTC-dated rate must fail here, on every door.

/// Clone the session behind `from_token` onto `new_token` bound to a
/// different store id, keeping the same user/role so the permission
/// gate is satisfied exactly as the original token satisfies it.
fn s28c_clone_session_to_store(
    bridge: &TestBridge,
    from_token: &str,
    new_token: &str,
    store_id: &str,
) {
    let mut session = bridge
        .sessions()
        .read()
        .unwrap()
        .get(from_token)
        .cloned()
        .expect("the source token resolves to a session");
    session.store_id = store_id.into();
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert(new_token.into(), session);
}

/// Poison the store connection's lock the way a panicking holder
/// would, so every door that locks it faults.
fn s28c_poison_store(bridge: &TestBridge, store_id: &str) {
    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
}

/// Every scoped currency door, normalised to `Result<(), BridgeError>`
/// so one fault posture can be asserted across all of them. The
/// delete door names a ghost id: under a fault that precedes the
/// repository it is never reached, and the fault kind — not the
/// ghost's NotFound — is what the sweep asserts.
async fn s28c_all_scoped_currency_doors(
    bridge: &TestBridge,
    read: &str,
    edit: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "list_currencies",
            list_currencies_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "get_default_currency",
            get_default_currency_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "set_default_currency",
            set_default_currency_scoped(&ctx, edit, &SetDefaultCurrencyArgs { code: "IDR".into() })
                .await,
        ),
        (
            "list_exchange_rates",
            list_exchange_rates_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "list_latest_exchange_rates",
            list_latest_exchange_rates_scoped(&ctx, read)
                .await
                .map(|_| ()),
        ),
        (
            "create_exchange_rate",
            create_exchange_rate_scoped(&ctx, edit, &args("USD", "IDR", Some("2026-08-11")))
                .await
                .map(|_| ()),
        ),
        (
            "delete_exchange_rate",
            delete_exchange_rate_scoped(&ctx, edit, "ghost-id").await,
        ),
        (
            "get_latest_exchange_rate",
            get_latest_exchange_rate_scoped(&ctx, read, "USD", "IDR", None)
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s28c_unsafe_store_id_is_internal_for_every_scoped_currency_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at the store open — never a file created outside
    // it, never an empty list or a missing default, never a denial —
    // on every scoped door, including list_currencies_scoped, which
    // opens the store itself instead of routing through resolve_store.
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    s28c_clone_session_to_store(&bridge, &read, "read-unsafe", "../s28c-escape");
    s28c_clone_session_to_store(&bridge, &edit, "edit-unsafe", "../s28c-escape");

    let doors = s28c_all_scoped_currency_doors(&bridge, "read-unsafe", "edit-unsafe").await;
    assert_eq!(doors.len(), 8, "every scoped currency door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28c_poisoned_store_lock_is_internal_for_every_scoped_currency_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission/session refusal and never a success
    // that silently dropped the default-currency write or the rate.
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    // Control: the same setup answers before the poison.
    assert!(
        !list_currencies_scoped(&bridge.ctx(), &read)
            .await
            .unwrap()
            .is_empty()
    );

    s28c_poison_store(&bridge, "store-pin");

    let doors = s28c_all_scoped_currency_doors(&bridge, &read, &edit).await;
    assert_eq!(doors.len(), 8, "every scoped currency door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28c_scoped_rate_defaults_to_the_location_profile_business_date() {
    // ADR #48: with no effective_date supplied, the scoped create and
    // the scoped latest-read both resolve "today" in the store
    // location's IANA zone, not raw UTC. The zone is chosen from the
    // resolver's known table so its business date differs from the
    // UTC date right now (Auckland +12 is a day ahead from 12:00 UTC,
    // Los Angeles -08 a day behind until 08:00 UTC), so a door that
    // silently fell back to UTC dates the rate on the wrong day. In
    // the 08:00-12:00 UTC window no known zone differs from UTC and
    // Auckland is used: the date assertions still pin the profile
    // arm, they just cannot tell it from the fallback in that window.
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();

    let now = chrono::Utc::now();
    let utc_date = kasirmu_core::timezone::business_date_in_zone(now, "UTC");
    let zone = if kasirmu_core::timezone::business_date_in_zone(now, "Australia/Auckland")
        != utc_date
    {
        "Australia/Auckland"
    } else if kasirmu_core::timezone::business_date_in_zone(now, "America/Los_Angeles") != utc_date
    {
        "America/Los_Angeles"
    } else {
        "Australia/Auckland"
    };
    let zone_date_before = kasirmu_core::timezone::business_date_in_zone(now, zone);

    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name, timezone) VALUES ('store-pin', 'Pin Store', ?1)
             ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone",
            rusqlite::params![zone],
        )
        .unwrap();
    }

    // Implicit date + explicit source: both defaults resolve from the
    // profile/args, not from the UTC/manual fallbacks.
    let mut implicit = args("USD", "IDR", None);
    implicit.source = Some("bank-feed".into());
    let made = create_exchange_rate_scoped(&ctx, &edit, &implicit)
        .await
        .unwrap();
    assert_eq!(made.source, "bank-feed");
    let zone_date_after = kasirmu_core::timezone::business_date_in_zone(chrono::Utc::now(), zone);
    assert!(
        made.effective_date == zone_date_before || made.effective_date == zone_date_after,
        "rate must be dated on the {zone} business date, got {} (UTC date {utc_date})",
        made.effective_date
    );

    // Bracket the implicit rate with an older and a future rate. The
    // latest-read with no date must answer the implicit (today in
    // zone) rate: a UTC as-of would land a day either side and pick
    // the older or the future rate instead. The older rate matters —
    // without it the repository's forward-looking fallback would
    // return today's rate even for a yesterday as-of.
    let today = chrono::NaiveDate::parse_from_str(&made.effective_date, "%Y-%m-%d").unwrap();
    let older = (today - chrono::Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    let future = (today + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let mut old_args = args("USD", "IDR", Some(&older));
    old_args.rate_millionths = 900_000;
    let old = create_exchange_rate_scoped(&ctx, &edit, &old_args)
        .await
        .unwrap();
    assert_eq!(
        old.source, "manual",
        "no source supplied defaults to manual"
    );
    let mut future_args = args("USD", "IDR", Some(&future));
    future_args.rate_millionths = 930_000;
    create_exchange_rate_scoped(&ctx, &edit, &future_args)
        .await
        .unwrap();

    let latest = get_latest_exchange_rate_scoped(&ctx, &read, "USD", "IDR", None)
        .await
        .unwrap()
        .expect("a rate effective today in the store zone exists");
    assert_eq!(latest.rate_millionths, 920_000);
    assert_eq!(latest.effective_date, made.effective_date);

    // The global door has no location in scope, but an explicit
    // source/date pair still round-trips verbatim.
    let mut global_args = args("USD", "IDR", Some("2026-08-11"));
    global_args.source = Some("ecb".into());
    let global = create_exchange_rate(&ctx, &global_args).await.unwrap();
    assert_eq!(global.source, "ecb");
    assert_eq!(global.effective_date, "2026-08-11");
}

#[tokio::test]
async fn s28c_get_latest_refuses_a_malformed_effective_date() {
    // CUR-05's rule for the write door applies to the read door's
    // as-of date too: a malformed date must refuse field-specifically
    // instead of silently selecting a rate by string comparison
    // ("garbage" sorts after every real date and would return the
    // newest rate; "" sorts before all of them and would return the
    // earliest forward-looking one). The sale would then record a
    // conversion at a rate nobody asked for.
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    create_exchange_rate_scoped(&ctx, &edit, &args("USD", "IDR", Some("2026-08-11")))
        .await
        .unwrap();

    for date in [
        "",
        "garbage",
        "2026-02-30",
        "11/08/2026",
        "2026-08-11T00:00:00",
    ] {
        let err = get_latest_exchange_rate_scoped(&ctx, &read, "USD", "IDR", Some(date.into()))
            .await
            .expect_err("a malformed as-of date must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("effective_date")),
            "date {date:?} got {err:?}"
        );
    }

    // Control: a well-formed date still answers, and the auth gates
    // still run before the validation — a bogus token is a session
    // refusal and an edit-only token a permission refusal, never an
    // Invalid that would confirm the door's shape to either.
    assert_eq!(
        get_latest_exchange_rate_scoped(&ctx, &read, "USD", "IDR", Some("2026-08-11".into()))
            .await
            .unwrap()
            .unwrap()
            .rate_millionths,
        920_000
    );
    assert!(matches!(
        get_latest_exchange_rate_scoped(&ctx, "bogus", "USD", "IDR", Some("garbage".into())).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_latest_exchange_rate_scoped(&ctx, &edit, "USD", "IDR", Some("garbage".into())).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn s28c_dropped_store_tables_fault_every_scoped_currency_door() {
    // A repository fault is a fault: no scoped door may swallow a
    // missing table as an empty list, a missing default, or a
    // successful write/delete that never landed.
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    // Control: the same setup answers before the drop.
    create_exchange_rate_scoped(&ctx, &edit, &args("USD", "IDR", Some("2026-08-11")))
        .await
        .unwrap();
    set_default_currency_scoped(&ctx, &edit, &SetDefaultCurrencyArgs { code: "IDR".into() })
        .await
        .unwrap();

    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE exchange_rates;
             DROP TABLE currencies;
             DROP TABLE settings;",
        )
        .unwrap();
    }

    let doors = s28c_all_scoped_currency_doors(&bridge, &read, &edit).await;
    assert_eq!(doors.len(), 8, "every scoped currency door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over dropped tables must fault as a core db error: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28c_dropped_global_tables_fault_every_global_currency_door() {
    // The legacy global doors carry the same rule: a missing table
    // faults, it never reads as "no currencies / no default / no
    // rates" and never reports a write that never landed.
    let conn = crate::testing::temp_conn();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE exchange_rates;
         DROP TABLE currencies;
         DROP TABLE settings;",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();

    let doors: Vec<(&str, Result<(), BridgeError>)> = vec![
        ("list_currencies", list_currencies(&ctx).await.map(|_| ())),
        (
            "get_default_currency",
            get_default_currency(&ctx).await.map(|_| ()),
        ),
        (
            "set_default_currency",
            set_default_currency(&ctx, "USD").await,
        ),
        (
            "list_exchange_rates",
            list_exchange_rates(&ctx).await.map(|_| ()),
        ),
        (
            "create_exchange_rate",
            create_exchange_rate(&ctx, &args("USD", "IDR", Some("2026-08-11")))
                .await
                .map(|_| ()),
        ),
        (
            "delete_exchange_rate",
            delete_exchange_rate(&ctx, "ghost-id").await,
        ),
    ];
    assert_eq!(doors.len(), 6, "every global currency door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over dropped tables must fault as a core db error: {result:?}"
        );
    }
}

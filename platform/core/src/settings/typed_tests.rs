//! Refusal/default pins for the typed settings accessors in `typed.rs`.
//!
//! These tests seed rows directly (the shape a legacy, corrupt, or
//! hand-edited database row has on disk) and pin what each typed getter
//! does with a value its setter would never write: silent defaults,
//! exact-`"1"` booleans, fail-closed credit/TLS-adjacent reads, and the
//! credential decrypt gates. Several pins document hazards as-is
//! (negative credit limits reading back unclamped) so a future fix
//! must change the pin deliberately rather than drift into it.
//! Garbage `pg_sync.require_tls` used to be such a pin; it now refuses.

use super::super::{Settings, keys, test_helpers::fresh};
use super::{decrypt_or_fail_closed, is_legacy_local_api_secret_shape, opportunistic_rewrap_with};
use crate::error::PlatformError;
use rusqlite::{Connection, params};

type BoolGetter = fn(&Connection) -> Result<bool, PlatformError>;
type BoolSetter = fn(&Connection, bool) -> Result<(), PlatformError>;
type I64Getter = fn(&Connection) -> Result<i64, PlatformError>;
type I64Setter = fn(&Connection, i64) -> Result<(), PlatformError>;
type SecretGetter = fn(&Connection) -> Result<Option<String>, PlatformError>;
type SecretSetter = fn(&Connection, &str) -> Result<(), PlatformError>;

/// Insert or replace a settings row directly, bypassing every write
/// door — exactly what a pre-existing on-disk row looks like.
fn seed(conn: &Connection, key: &str, value: &str) {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .unwrap();
}

fn raw(conn: &Connection, key: &str) -> Option<String> {
    Settings::get(conn, key).unwrap()
}

// ── Receipt margins: garbage and negatives silently read as 0 ──

const MARGINS: [(&str, I64Getter, I64Setter); 4] = [
    (
        keys::RECEIPT_MARGIN_TOP,
        Settings::get_receipt_margin_top,
        Settings::set_receipt_margin_top,
    ),
    (
        keys::RECEIPT_MARGIN_BOTTOM,
        Settings::get_receipt_margin_bottom,
        Settings::set_receipt_margin_bottom,
    ),
    (
        keys::RECEIPT_MARGIN_LEFT,
        Settings::get_receipt_margin_left,
        Settings::set_receipt_margin_left,
    ),
    (
        keys::RECEIPT_MARGIN_RIGHT,
        Settings::get_receipt_margin_right,
        Settings::set_receipt_margin_right,
    ),
];

#[test]
fn pc2_typed_margins_absent_and_unparseable_read_as_zero() {
    for (key, get, _set) in MARGINS {
        let conn = fresh();
        assert_eq!(get(&conn).unwrap(), 0, "{key}: absent margin defaults to 0");
        // No trimming and no error: anything `i64::from_str` rejects —
        // garbage, empty, padded, decimal, overflow — silently becomes
        // a 0 mm margin. Contrast `get_credit_max_limit`, which trims
        // and refuses, because its 0 means "no limit".
        for bad in [
            "",
            "abc",
            " 7",
            "7 ",
            "7.5",
            "--5",
            "0x10",
            "99999999999999999999999",
        ] {
            seed(&conn, key, bad);
            assert_eq!(
                get(&conn).unwrap(),
                0,
                "{key}: unparseable stored margin {bad:?} must read as 0, not error"
            );
        }
    }
}

#[test]
fn pc2_typed_margins_parseable_values_read_back_unclamped() {
    for (key, get, set) in MARGINS {
        let conn = fresh();
        for (stored, expected) in [("12", 12), ("+7", 7), ("007", 7), ("0", 0)] {
            seed(&conn, key, stored);
            assert_eq!(get(&conn).unwrap(), expected, "{key}: stored {stored:?}");
        }
        // A negative margin is parseable but meaningless: the scoped
        // layout write path (foundation validate_layout) refuses
        // negative margins outright, so a legacy value admitted here
        // would surface in the effective format as a layout its own
        // write path rejects — the settings card then cannot save
        // until the operator guesses the fix. Fold negatives into
        // the same 0 default as garbage.
        seed(&conn, key, "-5");
        assert_eq!(get(&conn).unwrap(), 0, "{key}: negative margin reads as 0");
        // The setter refuses a negative outright (pinned in
        // `typed_margin_setters_refuse_negative_and_keep_prior_value`);
        // the reader fold above remains the gate for a value planted
        // by any other door.
        assert!(
            matches!(
                set(&conn, -3),
                Err(PlatformError::Validation { field, .. }) if field == key
            ),
            "{key}: negative setter value refuses"
        );
        assert_eq!(
            raw(&conn, key).as_deref(),
            Some("-5"),
            "{key}: refused write leaves the planted row untouched"
        );
    }
}

#[test]
fn typed_margin_setters_refuse_negative_and_keep_prior_value() {
    // The reader folds a planted negative to 0, but the setter must not
    // plant one: a save that returns Ok yet silently never takes
    // effect (effective margin 0, stored -3) is a silent success, and
    // every other door refuses negatives — the scoped layout write
    // path (foundation validate_layout) and the settings card.
    for (key, get, set) in MARGINS {
        let conn = fresh();
        set(&conn, 9).unwrap();
        let err = set(&conn, -1).expect_err("negative margin must refuse, not store");
        assert!(
            matches!(err, PlatformError::Validation { field, .. } if field == key),
            "{key}: refusal is Validation naming the key, got {err:?}"
        );
        assert_eq!(
            raw(&conn, key).as_deref(),
            Some("9"),
            "{key}: refused write keeps the prior stored value"
        );
        assert_eq!(
            get(&conn).unwrap(),
            9,
            "{key}: prior margin still effective"
        );
        set(&conn, 0).unwrap();
        assert_eq!(
            raw(&conn, key).as_deref(),
            Some("0"),
            "{key}: zero is valid"
        );
        assert_eq!(get(&conn).unwrap(), 0, "{key}: zero reads back");
    }
}

// ── Credit: the max limit refuses, the reminder defaults ────────────

#[test]
fn pc2_typed_credit_max_limit_absent_is_zero_and_padded_parses() {
    let conn = fresh();
    assert_eq!(
        Settings::get_credit_max_limit(&conn).unwrap(),
        0,
        "absent limit is 0 (no ceiling) — the only silent-zero case"
    );
    // Unlike the margins, this getter trims before parsing.
    seed(&conn, keys::CREDIT_MAX_LIMIT, " 5000\t");
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 5000);
    seed(&conn, keys::CREDIT_MAX_LIMIT, "+5000");
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 5000);
}

#[test]
fn pc2_typed_credit_max_limit_garbage_refuses_naming_the_key() {
    let conn = fresh();
    // Present-but-unparseable must never read as 0: 0 means unlimited
    // credit. Empty and whitespace-only rows are present, not absent.
    for bad in ["", "   ", "abc", "10.5", "5_000", "99999999999999999999999"] {
        seed(&conn, keys::CREDIT_MAX_LIMIT, bad);
        let err = Settings::get_credit_max_limit(&conn)
            .expect_err("unparseable credit limit must refuse, not read as unlimited");
        assert!(
            matches!(err, PlatformError::Internal(_)),
            "refusal is Internal, got {err:?}"
        );
        let msg = err.to_string();
        assert!(
            msg.contains(keys::CREDIT_MAX_LIMIT),
            "error must name the setting key for stored {bad:?}: {msg}"
        );
    }
}

#[test]
fn pc2_typed_credit_max_limit_negative_planted_reads_back_but_setter_refuses() {
    // A planted negative still reads back unclamped (the checkout
    // `> 0` gate decides what it means), but this setter must not
    // plant one: a negative ceiling is no ceiling at checkout, so
    // admitting it silently disables the credit cap while looking
    // like a saved limit. The bridge door and `validated_value`
    // already refuse negatives; this door agrees.
    let conn = fresh();
    seed(&conn, keys::CREDIT_MAX_LIMIT, "-1");
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), -1);
    Settings::set_credit_max_limit(&conn, 5000).unwrap();
    let err = Settings::set_credit_max_limit(&conn, -250)
        .expect_err("negative credit limit must refuse, not store");
    assert!(
        matches!(
            err,
            PlatformError::Validation { field, .. } if field == keys::CREDIT_MAX_LIMIT
        ),
        "refusal is Validation naming the key, got {err:?}"
    );
    assert_eq!(
        raw(&conn, keys::CREDIT_MAX_LIMIT).as_deref(),
        Some("5000"),
        "refused write keeps the prior stored value"
    );
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 5000);
    Settings::set_credit_max_limit(&conn, 0).unwrap();
    assert_eq!(raw(&conn, keys::CREDIT_MAX_LIMIT).as_deref(), Some("0"));
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 0);
}

#[test]
fn pc2_typed_credit_reminder_interval_defaults_to_24_on_garbage() {
    let conn = fresh();
    assert_eq!(
        Settings::get_credit_reminder_interval(&conn).unwrap(),
        24,
        "absent reminder interval defaults to 24h"
    );
    // Same silent-default shape as the margins: unparseable (incl.
    // untrimmed and overflow) falls back to 24, never an error.
    for bad in ["", "abc", " 6", "6 ", "99999999999999999999999"] {
        seed(&conn, keys::CREDIT_REMINDER_INTERVAL, bad);
        assert_eq!(
            Settings::get_credit_reminder_interval(&conn).unwrap(),
            24,
            "stored {bad:?} must fall back to the 24h default"
        );
    }
    // Parseable non-negative values win over the default, including
    // 0. A negative interval is meaningless (the settings card
    // refuses to save one), so a planted negative folds into the
    // 24h default like garbage instead of surfacing as a value the
    // operator cannot re-save.
    for (stored, expected) in [("6", 6), ("0", 0), ("-2", 24)] {
        seed(&conn, keys::CREDIT_REMINDER_INTERVAL, stored);
        assert_eq!(
            Settings::get_credit_reminder_interval(&conn).unwrap(),
            expected,
            "stored {stored:?}"
        );
    }
    Settings::set_credit_reminder_interval(&conn, 12).unwrap();
    assert_eq!(
        raw(&conn, keys::CREDIT_REMINDER_INTERVAL).as_deref(),
        Some("12")
    );
}

#[test]
fn typed_credit_reminder_setter_refuses_negative_and_keeps_prior_value() {
    // Same shape as the margins: the reader folds a planted negative
    // to the 24h default, so admitting one here is a save that
    // returns Ok and silently does nothing. The settings card
    // refuses to save a negative interval; this door agrees.
    let conn = fresh();
    Settings::set_credit_reminder_interval(&conn, 12).unwrap();
    let err = Settings::set_credit_reminder_interval(&conn, -1)
        .expect_err("negative reminder interval must refuse, not store");
    assert!(
        matches!(
            err,
            PlatformError::Validation { field, .. } if field == keys::CREDIT_REMINDER_INTERVAL
        ),
        "refusal is Validation naming the key, got {err:?}"
    );
    assert_eq!(
        raw(&conn, keys::CREDIT_REMINDER_INTERVAL).as_deref(),
        Some("12"),
        "refused write keeps the prior stored value"
    );
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 12);
    Settings::set_credit_reminder_interval(&conn, 0).unwrap();
    assert_eq!(
        raw(&conn, keys::CREDIT_REMINDER_INTERVAL).as_deref(),
        Some("0"),
        "zero is valid"
    );
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 0);
}

// ── Booleans: exact wire tokens, malformed persisted values refuse ───

const BOOLS: [(&str, BoolGetter, BoolSetter, bool); 8] = [
    (
        keys::RECEIPT_SHOW_CURRENCY,
        Settings::get_receipt_show_currency,
        Settings::set_receipt_show_currency,
        false,
    ),
    (
        keys::RECEIPT_SHOW_TAX,
        Settings::get_receipt_show_tax,
        Settings::set_receipt_show_tax,
        true,
    ),
    (
        keys::RECEIPT_SHOW_TABLE_NUMBER,
        Settings::get_receipt_show_table_number,
        Settings::set_receipt_show_table_number,
        false,
    ),
    (
        keys::CREDIT_ENABLED,
        Settings::is_credit_enabled,
        Settings::set_credit_enabled,
        false,
    ),
    (
        keys::SYNC_ENABLED,
        Settings::is_sync_enabled,
        Settings::set_sync_enabled,
        false,
    ),
    (
        keys::PG_SYNC_ENABLED,
        Settings::is_pg_sync_enabled,
        Settings::set_pg_sync_enabled,
        false,
    ),
    (
        keys::PG_SYNC_REQUIRE_TLS,
        Settings::get_pg_sync_require_tls,
        Settings::set_pg_sync_require_tls,
        false,
    ),
    (
        keys::RATE_SYNC_ENABLED,
        Settings::is_rate_sync_enabled,
        Settings::set_rate_sync_enabled,
        false,
    ),
];

#[test]
fn pc2_typed_booleans_only_exact_one_is_true() {
    for (key, get, _set, absent_default) in BOOLS {
        let conn = fresh();
        assert_eq!(
            get(&conn).unwrap(),
            absent_default,
            "{key}: absent-row default"
        );
        seed(&conn, key, "1");
        assert!(get(&conn).unwrap(), "{key}: exact \"1\" is true");
        seed(&conn, key, "0");
        assert!(!get(&conn).unwrap(), "{key}: exact \"0\" is false");
    }
}

#[test]
fn pc2_typed_boolean_setters_store_exact_one_and_zero() {
    for (key, get, set, _default) in BOOLS {
        let conn = fresh();
        set(&conn, true).unwrap();
        assert_eq!(
            raw(&conn, key).as_deref(),
            Some("1"),
            "{key}: true encoding"
        );
        assert!(get(&conn).unwrap(), "{key}: true roundtrip");
        set(&conn, false).unwrap();
        assert_eq!(
            raw(&conn, key).as_deref(),
            Some("0"),
            "{key}: false encoding"
        );
        assert!(!get(&conn).unwrap(), "{key}: false roundtrip");
    }
}

#[test]
fn pc2_typed_pg_sync_require_tls_garbage_refuses() {
    // `pg_sync.require_tls` is the one boolean whose false direction is
    // unsafe, so it does NOT share the family's exact-"1" read: absent
    // keeps the current default (false), "1"/"0" are explicit, and any
    // other stored value is an error the PG cycle refuses on instead of
    // silently dropping TLS (fail-closed).
    let conn = fresh();
    assert!(!Settings::get_pg_sync_require_tls(&conn).unwrap());
    seed(&conn, keys::PG_SYNC_REQUIRE_TLS, "1");
    assert!(Settings::get_pg_sync_require_tls(&conn).unwrap());
    seed(&conn, keys::PG_SYNC_REQUIRE_TLS, "0");
    assert!(!Settings::get_pg_sync_require_tls(&conn).unwrap());
    for garbage in ["true", "yes", " 1", "1 ", "", "2", "garbage"] {
        seed(&conn, keys::PG_SYNC_REQUIRE_TLS, garbage);
        assert!(
            Settings::get_pg_sync_require_tls(&conn).is_err(),
            "stored {garbage:?} must refuse, not drop the TLS requirement"
        );
    }
    // Every closed boolean rejects persisted values outside its two wire tokens.
    // In particular, malformed receipt tax data must not silently suppress tax.
    for (key, get, _set, _) in BOOLS {
        let conn = fresh();
        seed(&conn, key, "garbage");
        assert!(
            get(&conn).is_err(),
            "{key}: malformed stored boolean must refuse, not silently become false"
        );
    }
}

// ── Redis TTL: parse failure is an error, classified by value ───────

#[test]
fn pc2_typed_redis_ttl_unparseable_values_error_with_the_value() {
    let conn = fresh();
    assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), 300);
    // u64 parse, no trimming: negative, padded, decimal, empty and
    // overflow all refuse (contrast margins/reminder silent defaults).
    for bad in ["", "-1", " 60", "60 ", "1.5", "abc", "18446744073709551616"] {
        seed(&conn, keys::REDIS_CACHE_TTL, bad);
        let err = Settings::get_redis_cache_ttl(&conn)
            .expect_err("unparseable TTL must error, not default to 300");
        assert!(
            matches!(err, PlatformError::Internal(_)),
            "refusal is Internal, got {err:?}"
        );
        let msg = err.to_string();
        assert!(
            msg.contains("invalid redis cache TTL"),
            "error must classify the failure for stored {bad:?}: {msg}"
        );
        if !bad.is_empty() {
            assert!(
                msg.contains(bad),
                "error must carry the offending value {bad:?}: {msg}"
            );
        }
    }
    // Parseable edge values are honoured, 0 included.
    for (stored, expected) in [("0", 0), ("+60", 60), ("86400", 86400)] {
        seed(&conn, keys::REDIS_CACHE_TTL, stored);
        assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), expected);
    }
    Settings::set_redis_cache_ttl(&conn, 0).unwrap();
    assert_eq!(raw(&conn, keys::REDIS_CACHE_TTL).as_deref(), Some("0"));
    assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), 0);
}

#[test]
fn pc2_typed_redis_ttl_absurd_values_refuse_instead_of_caching_forever() {
    // The TTL bounds stale product-price/inventory cache entries, so
    // values beyond a day are invalid both when read from legacy rows
    // and at the typed setter.
    let conn = fresh();
    Settings::set_redis_cache_ttl(&conn, 300).unwrap();
    for absurd in [86401, u64::MAX] {
        let err = Settings::set_redis_cache_ttl(&conn, absurd)
            .expect_err("absurd TTL must be refused before storage");
        assert!(
            matches!(err, PlatformError::Validation { field, .. } if field == keys::REDIS_CACHE_TTL),
            "refusal names the setting key, got {err:?}"
        );
        assert_eq!(raw(&conn, keys::REDIS_CACHE_TTL).as_deref(), Some("300"));
        assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), 300);
    }
    for absurd in ["86401", "18446744073709551615"] {
        seed(&conn, keys::REDIS_CACHE_TTL, absurd);
        let err = Settings::get_redis_cache_ttl(&conn)
            .expect_err("absurd TTL must refuse, not cache forever");
        assert!(
            matches!(err, PlatformError::Internal(_)),
            "refusal is Internal, got {err:?}"
        );
        assert!(
            err.to_string().contains(keys::REDIS_CACHE_TTL),
            "error must name the setting key: {err}"
        );
    }
}

// ── Local API secret: legacy hex shape or ciphertext, nothing else ──

/// Exactly the pre-encryption shape: 64 lowercase hex characters.
const LEGACY_LOCAL_SECRET: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn pc2_typed_local_api_secret_absent_empty_and_blank_are_none() {
    let conn = fresh();
    assert_eq!(Settings::get_local_api_secret(&conn).unwrap(), None);
    for blank in ["", "   ", "\t\n"] {
        seed(&conn, keys::LOCAL_API_SECRET, blank);
        assert_eq!(
            Settings::get_local_api_secret(&conn).unwrap(),
            None,
            "blank stored secret {blank:?} means the API was never enabled"
        );
    }
}

#[test]
fn pc2_typed_local_api_secret_legacy_hex_shape_passes_through() {
    assert_eq!(LEGACY_LOCAL_SECRET.len(), 64);
    assert!(is_legacy_local_api_secret_shape(LEGACY_LOCAL_SECRET));
    let conn = fresh();
    seed(&conn, keys::LOCAL_API_SECRET, LEGACY_LOCAL_SECRET);
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap().as_deref(),
        Some(LEGACY_LOCAL_SECRET),
        "a pre-encryption secret must read back byte for byte"
    );
}

#[test]
fn pc2_typed_local_api_secret_non_legacy_shapes_refuse() {
    // Everything that is neither decryptable ciphertext nor exactly
    // the legacy shape is refused — including near-miss hex (wrong
    // length, uppercase, one non-hex char), a padded legacy value,
    // short plaintext, and ciphertext-shaped bytes that do not open.
    let refusals: Vec<String> = vec![
        LEGACY_LOCAL_SECRET[..63].to_string(),
        format!("{LEGACY_LOCAL_SECRET}0"),
        LEGACY_LOCAL_SECRET.to_uppercase(),
        format!("{}g", &LEGACY_LOCAL_SECRET[..63]),
        format!(" {LEGACY_LOCAL_SECRET} "),
        "hunter2".to_string(),
        "A".repeat(64),
    ];
    for bad in refusals {
        assert!(
            !is_legacy_local_api_secret_shape(&bad),
            "fixture {bad:?} must not be the legacy shape"
        );
        let conn = fresh();
        seed(&conn, keys::LOCAL_API_SECRET, &bad);
        let err = Settings::get_local_api_secret(&conn)
            .expect_err("a non-legacy, undecryptable secret must refuse");
        let msg = err.to_string();
        assert!(
            msg.contains(keys::LOCAL_API_SECRET),
            "error must name the setting key: {msg}"
        );
        assert!(
            !msg.contains(&bad),
            "error must never carry the stored value: {msg}"
        );
    }
}

#[test]
fn pc2_typed_local_api_secret_setter_encrypts_at_rest() {
    let conn = fresh();
    let plaintext = "local-api-fixture-secret-0001";
    Settings::set_local_api_secret(&conn, plaintext).unwrap();
    let stored = raw(&conn, keys::LOCAL_API_SECRET).expect("row written");
    assert_ne!(stored, plaintext, "stored value must not be the plaintext");
    assert!(
        !stored.contains(plaintext),
        "stored value must not embed the plaintext"
    );
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap().as_deref(),
        Some(plaintext)
    );
    // Even a legacy-shaped plaintext is encrypted by the setter, so
    // the legacy passthrough never has to fire for new writes.
    Settings::set_local_api_secret(&conn, LEGACY_LOCAL_SECRET).unwrap();
    let stored = raw(&conn, keys::LOCAL_API_SECRET).expect("row written");
    assert_ne!(stored, LEGACY_LOCAL_SECRET);
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap().as_deref(),
        Some(LEGACY_LOCAL_SECRET)
    );
}

#[test]
fn pc2_typed_migrate_local_api_secret_absent_and_garbage_are_noops() {
    let conn = fresh();
    assert!(
        !Settings::migrate_local_api_secret(&conn).unwrap(),
        "absent row: nothing to migrate"
    );
    assert_eq!(raw(&conn, keys::LOCAL_API_SECRET), None);

    // Neither legacy shape nor ciphertext: left untouched for the
    // getter to refuse, not silently re-encrypted into legitimacy.
    seed(&conn, keys::LOCAL_API_SECRET, "hunter2");
    assert!(!Settings::migrate_local_api_secret(&conn).unwrap());
    assert_eq!(
        raw(&conn, keys::LOCAL_API_SECRET).as_deref(),
        Some("hunter2")
    );
    assert!(Settings::get_local_api_secret(&conn).is_err());
}

#[test]
fn pc2_typed_migrate_local_api_secret_reencrypts_legacy_once() {
    let conn = fresh();
    seed(&conn, keys::LOCAL_API_SECRET, LEGACY_LOCAL_SECRET);
    assert!(
        Settings::migrate_local_api_secret(&conn).unwrap(),
        "legacy plaintext row must migrate"
    );
    let stored = raw(&conn, keys::LOCAL_API_SECRET).expect("row still present");
    assert_ne!(
        stored, LEGACY_LOCAL_SECRET,
        "cleartext must be gone at rest"
    );
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap().as_deref(),
        Some(LEGACY_LOCAL_SECRET),
        "the secret itself must survive migration"
    );
    // Idempotent: a second boot-time call changes nothing.
    assert!(!Settings::migrate_local_api_secret(&conn).unwrap());
    assert_eq!(
        raw(&conn, keys::LOCAL_API_SECRET).as_deref(),
        Some(stored.as_str())
    );
}

#[test]
fn typed_hardware_and_currency_closed_sets_reject_unknown_and_preserve() {
    let conn = fresh();
    Settings::set_printer_paper_size(&conn, "80").unwrap();
    let err = Settings::set_printer_paper_size(&conn, "legal")
        .expect_err("unknown paper size must reject");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::PRINTER_PAPER_SIZE)
    );
    assert_eq!(Settings::get_printer_paper_size(&conn).unwrap(), "80");

    Settings::set_scanner_input_mode(&conn, "auto").unwrap();
    let err = Settings::set_scanner_input_mode(&conn, "camera")
        .expect_err("unknown scanner mode must reject");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::SCANNER_INPUT_MODE)
    );
    assert_eq!(Settings::get_scanner_input_mode(&conn).unwrap(), "auto");

    Settings::set_currency_decimal_separator(&conn, "dot").unwrap();
    let err = Settings::set_currency_decimal_separator(&conn, "semicolon")
        .expect_err("unknown decimal separator must reject");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::CURRENCY_DECIMAL_SEPARATOR)
    );
    assert_eq!(
        Settings::get_currency_decimal_separator(&conn).unwrap(),
        "dot"
    );

    Settings::set_currency_thousands_separator(&conn, "comma").unwrap();
    let err = Settings::set_currency_thousands_separator(&conn, "semicolon")
        .expect_err("unknown thousands separator must reject");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::CURRENCY_THOUSANDS_SEPARATOR)
    );
    assert_eq!(
        Settings::get_currency_thousands_separator(&conn).unwrap(),
        "comma"
    );
}

#[test]
fn typed_currency_format_rejects_unknown_value_and_preserves_existing() {
    let conn = fresh();
    Settings::set_currency_format(&conn, "symbol").unwrap();
    let err = Settings::set_currency_format(&conn, "bogus")
        .expect_err("unknown currency format must be rejected");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::CURRENCY_FORMAT)
    );
    assert_eq!(Settings::get_currency_format(&conn).unwrap(), "symbol");
}

#[test]
fn typed_printer_connection_rejects_unknown_value_and_preserves_existing() {
    let conn = fresh();
    Settings::set_printer_connection(&conn, "usb").unwrap();
    let err = Settings::set_printer_connection(&conn, "bogus")
        .expect_err("unknown printer connection must be rejected");
    assert!(
        matches!(err, PlatformError::Validation { field, .. } if field == keys::PRINTER_CONNECTION)
    );
    assert_eq!(Settings::get_printer_connection(&conn).unwrap(), "usb");
}

#[test]
fn set_default_currency_rolls_back_new_key_when_legacy_cleanup_fails() {
    let conn = fresh();
    seed(&conn, keys::OLD_DEFAULT_CURRENCY, "USD");
    conn.execute_batch(
        "CREATE TRIGGER reject_legacy_currency_delete
         BEFORE DELETE ON settings WHEN OLD.key = 'store.default_currency'
         BEGIN SELECT RAISE(ABORT, 'legacy cleanup blocked'); END;",
    )
    .unwrap();

    let err = Settings::set_default_currency(&conn, " IDR ")
        .expect_err("legacy cleanup failure must fail the canonical migration");
    assert!(err.to_string().contains("legacy cleanup blocked"));
    assert_eq!(raw(&conn, keys::DEFAULT_CURRENCY), None);
    assert_eq!(
        raw(&conn, keys::OLD_DEFAULT_CURRENCY).as_deref(),
        Some("USD")
    );
}

#[test]
fn persisted_rate_sync_interval_is_validated_on_read() {
    let conn = fresh();
    seed(&conn, keys::RATE_SYNC_INTERVAL, "0");
    assert!(Settings::get_rate_sync_interval(&conn).is_err());
    seed(&conn, keys::RATE_SYNC_INTERVAL, "not-a-number");
    assert!(Settings::get_rate_sync_interval(&conn).is_err());
}

#[test]
fn persisted_rate_sync_base_currency_is_validated_on_read() {
    let conn = fresh();
    seed(&conn, keys::RATE_SYNC_BASE_CURRENCY, "not-a-currency");
    assert!(Settings::get_rate_sync_base_currency(&conn).is_err());
    seed(&conn, keys::RATE_SYNC_BASE_CURRENCY, " idr ");
    assert_eq!(Settings::get_rate_sync_base_currency(&conn).unwrap(), "IDR");
}

#[test]
fn rate_sync_interval_canonicalizes_and_rejects_out_of_bounds_values() {
    let conn = fresh();
    Settings::set_rate_sync_interval(&conn, " 60  people").unwrap_err();
    Settings::set_rate_sync_interval(&conn, "60").unwrap();
    assert_eq!(Settings::get_rate_sync_interval(&conn).unwrap(), "60");

    for invalid in ["0", "1441", "-1", "not-a-number"] {
        let err = Settings::set_rate_sync_interval(&conn, invalid)
            .expect_err("invalid interval must be rejected");
        assert!(
            matches!(err, PlatformError::Validation { field, .. } if field == keys::RATE_SYNC_INTERVAL)
        );
        assert_eq!(Settings::get_rate_sync_interval(&conn).unwrap(), "60");
    }
}

#[test]
fn pc2_typed_migrate_local_api_secret_leaves_ciphertext_untouched() {
    let conn = fresh();
    Settings::set_local_api_secret(&conn, "already-encrypted-fixture").unwrap();
    let before = raw(&conn, keys::LOCAL_API_SECRET).expect("row written");
    assert!(!Settings::migrate_local_api_secret(&conn).unwrap());
    assert_eq!(
        raw(&conn, keys::LOCAL_API_SECRET).as_deref(),
        Some(before.as_str()),
        "ciphertext row must not be rewritten"
    );
}

// ── Portable secret getters: decrypt-or-fail-closed variants ────────

const SECRETS: [(&str, SecretGetter, SecretSetter); 5] = [
    (
        keys::SYNC_API_KEY,
        Settings::get_sync_api_key,
        Settings::set_sync_api_key,
    ),
    (
        keys::SYNC_TERMINAL_SECRET,
        Settings::get_sync_terminal_secret,
        Settings::set_sync_terminal_secret,
    ),
    (
        keys::PG_SYNC_PASSWORD,
        Settings::get_pg_sync_password,
        Settings::set_pg_sync_password,
    ),
    (
        keys::RATE_SYNC_API_KEY,
        Settings::get_rate_sync_api_key,
        Settings::set_rate_sync_api_key,
    ),
    (
        keys::LAN_SERVER_PSK,
        Settings::get_lan_server_psk,
        Settings::set_lan_server_psk,
    ),
];

#[test]
fn pc2_typed_secret_setters_encrypt_at_rest_and_getters_decrypt() {
    for (key, get, set) in SECRETS {
        let conn = fresh();
        let plaintext = format!("fixture-secret-for-{key}");
        set(&conn, &plaintext).unwrap();
        let stored = raw(&conn, key).expect("row written");
        assert_ne!(stored, plaintext, "{key}: stored must not be plaintext");
        assert!(
            !stored.contains(&plaintext),
            "{key}: stored must not embed the plaintext"
        );
        assert_eq!(
            get(&conn).unwrap().as_deref(),
            Some(plaintext.as_str()),
            "{key}: getter must decrypt what the setter wrote"
        );
    }
}

#[test]
fn pc2_typed_secret_getters_empty_and_whitespace_asymmetry() {
    // Blank (empty or whitespace-only) reads absent at four of the
    // five secret getters — a blank credential is no credential, the
    // `get_local_api_secret` reading. The LAN PSK raw getter is the
    // deliberate exception: it is the tolerant form, and its readers
    // classify through `lan_psk_state`, which already calls blank
    // Unset, so the raw value passes through byte for byte here.
    for (key, get, _set) in SECRETS {
        let conn = fresh();
        seed(&conn, key, "");
        let expected = if key == keys::LAN_SERVER_PSK {
            Some(String::default())
        } else {
            None
        };
        assert_eq!(get(&conn).unwrap(), expected, "{key}: empty stored value");
        seed(&conn, key, "   ");
        let expected = if key == keys::LAN_SERVER_PSK {
            Some("   ")
        } else {
            None
        };
        assert_eq!(
            get(&conn).unwrap().as_deref(),
            expected,
            "{key}: whitespace stored value"
        );
    }
}

#[test]
fn pc2_typed_decrypt_or_fail_closed_three_arms() {
    // Arm 1: decrypt succeeds — the plaintext is returned.
    let conn = fresh();
    Settings::set_sync_api_key(&conn, "fixture-sync-key-0001").unwrap();
    let stored = raw(&conn, keys::SYNC_API_KEY).expect("row written");
    assert_eq!(
        decrypt_or_fail_closed(
            keys::SYNC_API_KEY,
            &stored,
            kasirmu_crypto::decrypt_sync_api_key,
        )
        .unwrap(),
        "fixture-sync-key-0001"
    );
    // Arm 2: decrypt fails but the value has no ciphertext shape —
    // legacy plaintext passes through unchanged.
    assert_eq!(
        decrypt_or_fail_closed(
            keys::SYNC_API_KEY,
            "sk-sync-legacy:0001",
            kasirmu_crypto::decrypt_sync_api_key,
        )
        .unwrap(),
        "sk-sync-legacy:0001"
    );
    // Arm 3: decrypt fails and the value IS ciphertext-shaped —
    // refuse, naming the key and never the value.
    let shaped = "A".repeat(64);
    let err = decrypt_or_fail_closed(
        keys::SYNC_API_KEY,
        &shaped,
        kasirmu_crypto::decrypt_sync_api_key,
    )
    .expect_err("ciphertext-shaped undecryptable value must refuse");
    let msg = err.to_string();
    assert!(
        msg.contains(keys::SYNC_API_KEY),
        "error names the key: {msg}"
    );
    assert!(
        !msg.contains(&shaped),
        "error never carries the value: {msg}"
    );
}

#[test]
fn opportunistic_rewrap_migrates_legacy_row_only_when_install_key_active() {
    let conn = fresh();
    seed(&conn, keys::SYNC_API_KEY, "sk-sync-legacy:0001");
    assert!(!opportunistic_rewrap_with(
        &conn,
        keys::SYNC_API_KEY,
        kasirmu_crypto::AtRestFamily::SyncApiKey,
        "sk-sync-legacy:0001",
        false
    ));
    assert_eq!(
        raw(&conn, keys::SYNC_API_KEY).unwrap(),
        "sk-sync-legacy:0001"
    );
    assert!(opportunistic_rewrap_with(
        &conn,
        keys::SYNC_API_KEY,
        kasirmu_crypto::AtRestFamily::SyncApiKey,
        "sk-sync-legacy:0001",
        true
    ));
    let stored = raw(&conn, keys::SYNC_API_KEY).unwrap();
    assert!(stored.starts_with("kasirmu.v2."), "rewrapped: {stored}");
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().unwrap(),
        "sk-sync-legacy:0001"
    );
    assert!(!opportunistic_rewrap_with(
        &conn,
        keys::SYNC_API_KEY,
        kasirmu_crypto::AtRestFamily::SyncApiKey,
        &stored,
        true
    ));
}

// ── LAN passphrase strength at the typed set door ───────────────────
//
// The passphrase is offline-guessable from a captured noise-psk-v2
// handshake plus the non-secret salt, so the setter refuses weak
// values with a validation error and writes nothing. Clearing stays
// allowed (empty/whitespace means unauthenticated LAN, exactly what
// `lan_psk_state` already calls Unset), and a weak value already on
// disk keeps reading back: strength gates set/change, never startup.

#[test]
fn pc2_typed_set_lan_server_psk_refuses_weak_passphrases() {
    for weak in [
        "hunter2",
        "password1234",
        "kasir1234567",
        "aaaaaaaaaaaa",
        "xabcdY9!mQ2$v",
        "Xk9#qwerQ2$vL",
        "ababababababab",
    ] {
        let conn = fresh();
        let err = Settings::set_lan_server_psk(&conn, weak)
            .expect_err(&format!("{weak:?} must be refused at the set door"));
        assert!(
            matches!(
                err,
                PlatformError::Validation {
                    field: "lan_server.psk",
                    ..
                }
            ),
            "{weak:?}: refusal must be a validation error naming the field, got {err:?}"
        );
        assert_eq!(
            raw(&conn, keys::LAN_SERVER_PSK),
            None,
            "{weak:?}: a refused passphrase must not be stored"
        );
    }
}

#[test]
fn pc2_typed_set_lan_server_psk_refusal_keeps_existing_value() {
    let conn = fresh();
    Settings::set_lan_server_psk(&conn, "kucing oranye tidur di atas meja kayu").unwrap();
    assert!(Settings::set_lan_server_psk(&conn, "password1234").is_err());
    assert_eq!(
        Settings::get_lan_server_psk(&conn).unwrap().as_deref(),
        Some("kucing oranye tidur di atas meja kayu"),
        "a refused rotation must leave the working passphrase in place"
    );
}

#[test]
fn pc2_typed_set_lan_server_psk_accepts_strong_passphrase() {
    let conn = fresh();
    Settings::set_lan_server_psk(&conn, "kucing oranye tidur di atas meja kayu").unwrap();
    assert_eq!(
        Settings::get_lan_server_psk(&conn).unwrap().as_deref(),
        Some("kucing oranye tidur di atas meja kayu")
    );
    let stored = raw(&conn, keys::LAN_SERVER_PSK).expect("row written");
    assert!(
        !stored.contains("kucing"),
        "stored form must stay encrypted at rest"
    );
}

#[test]
fn pc2_typed_set_lan_server_psk_empty_clears() {
    let conn = fresh();
    Settings::set_lan_server_psk(&conn, "kucing oranye tidur di atas meja kayu").unwrap();
    // Empty is the clear door: unauthenticated LAN is a legitimate
    // operator choice (loopback bind), so it must not be refused as
    // a too-short passphrase.
    Settings::set_lan_server_psk(&conn, "").unwrap();
    assert_eq!(Settings::get_lan_server_psk(&conn).unwrap(), None);
    assert_eq!(
        Settings::lan_psk_state(&conn),
        super::LanPskState::Unset,
        "cleared key must classify Unset for both LAN readers"
    );
    // Whitespace-only clears too: `lan_psk_state` already treats a
    // blank stored value as Unset, so the setter agrees instead of
    // storing a blank credential.
    Settings::set_lan_server_psk(&conn, "kucing oranye tidur di atas meja kayu").unwrap();
    Settings::set_lan_server_psk(&conn, "   ").unwrap();
    assert_eq!(Settings::get_lan_server_psk(&conn).unwrap(), None);
    // Clearing an already-unset key is a no-op, not an error.
    Settings::set_lan_server_psk(&conn, "").unwrap();
}

#[test]
fn pc2_typed_stored_weak_lan_passphrase_still_reads_back() {
    // A weak passphrase written before the strength gate (or by hand)
    // must not brick startup: reads and the state classifier return
    // it exactly as stored; only set/change doors refuse.
    let conn = fresh();
    seed(&conn, keys::LAN_SERVER_PSK, "hunter2");
    assert_eq!(
        Settings::get_lan_server_psk(&conn).unwrap().as_deref(),
        Some("hunter2")
    );
    assert_eq!(
        Settings::lan_psk_state(&conn),
        super::LanPskState::Set("hunter2".to_string())
    );
}

#[test]
fn typed_currency_choice_readers_refuse_malformed_persisted_values() {
    let cases: [(&str, fn(&Connection) -> Result<String, PlatformError>); 4] = [
        (keys::CURRENCY_FORMAT, Settings::get_currency_format),
        (
            keys::CURRENCY_SYMBOL_POSITION,
            Settings::get_currency_symbol_position,
        ),
        (
            keys::CURRENCY_DECIMAL_SEPARATOR,
            Settings::get_currency_decimal_separator,
        ),
        (
            keys::CURRENCY_THOUSANDS_SEPARATOR,
            Settings::get_currency_thousands_separator,
        ),
    ];

    for (key, get) in cases {
        let conn = fresh();
        seed(&conn, key, "bogus");
        let result = get(&conn);
        assert!(
            matches!(result, Err(PlatformError::Validation { field, .. }) if field == key),
            "{key}: malformed persisted choice must be refused, got {result:?}"
        );
    }
}

#[test]
fn typed_closed_choice_readers_refuse_malformed_persisted_values() {
    let cases: [(&str, fn(&Connection) -> Result<String, PlatformError>); 7] = [
        (
            keys::RECEIPT_DECIMAL_SEP,
            Settings::get_receipt_decimal_separator,
        ),
        (keys::RECEIPT_PAPER_WIDTH, Settings::get_receipt_paper_width),
        (keys::TAX_ROUNDING_MODE, Settings::get_tax_rounding_mode),
        (keys::PRINTER_CONNECTION, Settings::get_printer_connection),
        (keys::PRINTER_PAPER_SIZE, Settings::get_printer_paper_size),
        (keys::SCANNER_INPUT_MODE, Settings::get_scanner_input_mode),
        (keys::CURRENCY_FORMAT, Settings::get_currency_format),
    ];
    for (key, get) in cases {
        let conn = fresh();
        seed(&conn, key, "bogus");
        let result = get(&conn);
        assert!(
            matches!(result, Err(PlatformError::Validation { field, .. }) if field == key),
            "{key}: got {result:?}"
        );
    }
}

#[test]
fn blank_secret_getters_read_absent_padded_preserved() {
    // Twin of the blank-credential doors (bridge sync, SMTP, local API
    // secret): a whitespace-only stored secret is no credential. The
    // four getters below feed unguarded consumers — a blank terminal
    // secret is presented to the client-credentials mint instead of
    // re-pairing/falling back, a blank PG password is presented to
    // PostgreSQL — so blank must read absent here, at the source,
    // whether it arrived as legacy plaintext or as ciphertext of
    // blanks through the encrypting setter. Padded real values read
    // verbatim. `get_lan_server_psk` is deliberately excluded: its
    // readers go through `lan_psk_state`, which already classifies
    // blank as Unset, and the raw getter is the documented tolerant
    // form.
    const BLANK_ABSENT: [(&str, SecretGetter, SecretSetter); 4] = [
        (
            keys::SYNC_API_KEY,
            Settings::get_sync_api_key,
            Settings::set_sync_api_key,
        ),
        (
            keys::SYNC_TERMINAL_SECRET,
            Settings::get_sync_terminal_secret,
            Settings::set_sync_terminal_secret,
        ),
        (
            keys::PG_SYNC_PASSWORD,
            Settings::get_pg_sync_password,
            Settings::set_pg_sync_password,
        ),
        (
            keys::RATE_SYNC_API_KEY,
            Settings::get_rate_sync_api_key,
            Settings::set_rate_sync_api_key,
        ),
    ];
    for (key, get, set) in BLANK_ABSENT {
        let conn = fresh();
        seed(&conn, key, "   ");
        assert_eq!(
            get(&conn).unwrap(),
            None,
            "{key}: whitespace legacy plaintext reads absent"
        );
        seed(&conn, key, "");
        assert_eq!(get(&conn).unwrap(), None, "{key}: empty reads absent");
        set(&conn, " \t ").unwrap();
        assert_eq!(
            get(&conn).unwrap(),
            None,
            "{key}: ciphertext of blanks reads absent"
        );
        set(&conn, " real-secret ").unwrap();
        assert_eq!(
            get(&conn).unwrap().as_deref(),
            Some(" real-secret "),
            "{key}: padded real secret reads verbatim"
        );
    }
}

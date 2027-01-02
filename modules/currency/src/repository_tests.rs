//! Sibling unit tests for `repository.rs` (AGENTS.md: no tests in
//! production files).

use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_currency(
    conn: &Connection,
    code: &str,
    numeric_code: &str,
    name: &str,
    exp: i32,
    sym: &str,
) {
    conn.execute(
            "INSERT OR IGNORE INTO currencies (code, numeric_code, name, minor_exponent, symbol) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![code, numeric_code, name, exp, sym],
        )
        .unwrap();
}

#[test]
fn list_exchange_rates_empty() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates, []);
}

#[test]
fn create_exchange_rate_and_find_in_list() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-06-28")
        .unwrap();

    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 2);
    assert!(rates.iter().any(|r| r.to_currency == "EUR"));
    assert!(rates.iter().any(|r| r.to_currency == "JPY"));
}

#[test]
fn create_exchange_rate_rejects_zero_rate() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let result = repo.create_exchange_rate("USD", "EUR", 0, "manual", "2026-01-01");
    assert!(result.is_err(), "zero rate must be rejected");
}

#[test]
fn create_exchange_rate_rejects_negative_rate() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let result = repo.create_exchange_rate("USD", "EUR", -500_000, "manual", "2026-01-01");
    assert!(result.is_err(), "negative rate must be rejected");
}

#[test]
fn upsert_exchange_rate_replaces_existing() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let first = repo
        .create_exchange_rate("USD", "EUR", 900_000, "manual", "2026-07-01")
        .unwrap();
    let second = repo
        .upsert_exchange_rate("USD", "EUR", 920_000, "auto-sync", "2026-07-01")
        .unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(second.rate_millionths, 920_000);
    assert_eq!(second.source, "auto-sync");
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 1);
}

#[test]
fn delete_exchange_rate_removes() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "CAD", "124", "Canadian Dollar", 2, "CA$");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("USD", "CAD", 1_360_000, "manual", "2026-06-28")
        .unwrap();
    repo.delete_exchange_rate(&row.id).unwrap();
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates, []);
}

#[test]
fn delete_exchange_rate_not_found() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let result = repo.delete_exchange_rate("bad-id");
    assert!(matches!(result, Err(CurrencyError::NotFound { .. })));
}

#[test]
fn upsert_exchange_rate_rejects_zero_rate() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let result = repo.upsert_exchange_rate("USD", "EUR", 0, "manual", "2026-01-01");
    assert!(result.is_err(), "upsert zero rate must be rejected");
}

#[test]
fn upsert_exchange_rate_rejects_negative_rate() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let result = repo.upsert_exchange_rate("USD", "EUR", -1, "manual", "2026-01-01");
    assert!(result.is_err(), "upsert negative rate must be rejected");
}

#[test]
fn list_exchange_rates_orders_by_from_then_to_currency() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    let repo = CurrencyRepository::new(&conn);

    // Insert out of alphabetical order.
    repo.create_exchange_rate("USD", "GBP", 790_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("EUR", "USD", 1_080_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("GBP", "USD", 1_260_000, "ecb", "2026-06-28")
        .unwrap();

    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 4);
    assert_eq!(rates[0].from_currency, "EUR");
    assert_eq!(rates[1].from_currency, "GBP");
    assert_eq!(rates[2].from_currency, "USD");
    assert_eq!(rates[3].from_currency, "USD");
    assert_eq!(rates[2].to_currency, "EUR");
    assert_eq!(rates[3].to_currency, "GBP");
}

// ── CUR-04: latest-effective-rate selection ─────────────────────────

#[test]
fn get_latest_exchange_rate_prefers_most_recent_on_or_before() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "IDR", "360", "Rupiah", 0, "Rp");
    let repo = CurrencyRepository::new(&conn);

    // Two historical rates plus one future rate.
    repo.create_exchange_rate("USD", "IDR", 15_000_000_000, "manual", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("USD", "IDR", 16_000_000_000, "manual", "2026-07-01")
        .unwrap();
    repo.create_exchange_rate("USD", "IDR", 17_000_000_000, "manual", "2026-08-01")
        .unwrap();

    // As of 2026-07-15 → the 2026-07-01 rate wins.
    let r = repo
        .get_latest_exchange_rate("USD", "IDR", "2026-07-15")
        .unwrap()
        .expect("rate must exist");
    assert_eq!(r.rate_millionths, 16_000_000_000);
    assert_eq!(r.effective_date, "2026-07-01");

    // Exactly on the rate's date → that rate wins (inclusive bound).
    let r = repo
        .get_latest_exchange_rate("USD", "IDR", "2026-07-01")
        .unwrap()
        .expect("rate must exist");
    assert_eq!(r.rate_millionths, 16_000_000_000);

    // Before the oldest rate → forward-looking fallback to the earliest.
    let r = repo
        .get_latest_exchange_rate("USD", "IDR", "2026-05-01")
        .unwrap()
        .expect("forward fallback must exist");
    assert_eq!(r.rate_millionths, 15_000_000_000);

    // No rate for the pair → None.
    assert!(
        repo.get_latest_exchange_rate("USD", "EUR", "2026-07-15")
            .unwrap()
            .is_none()
    );
}

#[test]
fn list_exchange_rates_for_pair_bounds_to_pair_and_orders_recent_first() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "IDR", "360", "Rupiah", 0, "Rp");
    seed_currency(&conn, "JPY", "392", "Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);

    repo.create_exchange_rate("USD", "IDR", 15_000_000_000, "manual", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("USD", "IDR", 16_000_000_000, "manual", "2026-07-01")
        .unwrap();
    repo.create_exchange_rate("USD", "JPY", 149_000_000, "manual", "2026-07-01")
        .unwrap();

    let usd_idr = repo.list_exchange_rates_for_pair("USD", "IDR").unwrap();
    assert_eq!(usd_idr.len(), 2, "only the USD→IDR pair rows");
    assert_eq!(usd_idr[0].effective_date, "2026-07-01", "most recent first");
    assert_eq!(usd_idr[1].effective_date, "2026-06-01", "older second");
    assert!(
        usd_idr.iter().all(|r| r.to_currency == "IDR"),
        "pair-bounded query must not leak other pairs"
    );
}

#[test]
fn list_exchange_rates_bounded_respects_limit() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);

    for day in 1..=10 {
        repo.create_exchange_rate(
            "USD",
            "EUR",
            900_000 + day * 1000,
            "manual",
            &format!("2026-06-{:02}", day),
        )
        .unwrap();
    }

    let rates_3 = repo.list_exchange_rates_bounded(3).unwrap();
    assert_eq!(rates_3.len(), 3);
    assert_eq!(rates_3[0].effective_date, "2026-06-10");
    assert_eq!(rates_3[2].effective_date, "2026-06-08");
}

#[test]
fn upsert_creates_separate_rows_for_different_dates() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);

    let first = repo
        .upsert_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-01-15")
        .unwrap();
    let second = repo
        .upsert_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();

    assert_ne!(first.id, second.id);
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 2);
}

#[test]
fn create_and_repository_return_equivalent_rows() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "IDR", "360", "Indonesian Rupiah", 0, "Rp");
    let repo = CurrencyRepository::new(&conn);

    // Use a large but realistic cross-rate value (USD→IDR) to confirm
    // i64 fixed-point rates round-trip unchanged.
    let created = repo
        .create_exchange_rate("USD", "IDR", 15_600_000_000i64, "manual", "2026-07-25")
        .unwrap();
    let listed = repo.list_exchange_rates().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0], created);
    assert_eq!(created.from_currency, "USD");
    assert_eq!(created.to_currency, "IDR");
    assert_eq!(created.rate_millionths, 15_600_000_000i64);
}

#[test]
fn list_currencies_empty_db() {
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    let repo = CurrencyRepository::new(&conn);
    let currencies = repo.list_currencies().unwrap();
    assert!(currencies.is_empty());
}

#[test]
fn list_currencies_returns_all_fields() {
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let currencies = repo.list_currencies().unwrap();
    assert_eq!(currencies.len(), 1);
    assert_eq!(currencies[0].code, "EUR");
    assert_eq!(currencies[0].name, "Euro");
    assert_eq!(currencies[0].minor_exponent, 2);
    assert_eq!(currencies[0].symbol, "\u{20ac}");
}

// ── Input validation ────────────────────────────────────────────────

#[test]
fn create_exchange_rate_rejects_empty_from_currency() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("", "USD", 100_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "from_currency",
            ..
        }
    ));
}

#[test]
fn create_exchange_rate_rejects_empty_to_currency() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("USD", "", 100_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "to_currency",
            ..
        }
    ));
}

#[test]
fn create_exchange_rate_rejects_empty_source() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("USD", "EUR", 100_000, "", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "source",
            ..
        }
    ));
}

#[test]
fn create_exchange_rate_rejects_empty_effective_date() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("USD", "EUR", 100_000, "manual", "")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
}

#[test]
fn upsert_exchange_rate_rejects_empty_from_currency() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .upsert_exchange_rate("", "USD", 100_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "from_currency",
            ..
        }
    ));
}

#[test]
fn upsert_exchange_rate_rejects_empty_to_currency() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .upsert_exchange_rate("USD", "", 100_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "to_currency",
            ..
        }
    ));
}

#[test]
fn upsert_exchange_rate_rejects_empty_source() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .upsert_exchange_rate("USD", "EUR", 100_000, "", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "source",
            ..
        }
    ));
}

#[test]
fn upsert_exchange_rate_rejects_empty_effective_date() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .upsert_exchange_rate("USD", "EUR", 100_000, "manual", "")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
}

#[test]
fn list_currencies_ordered_by_code() {
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "CAD", "124", "Canadian Dollar", 2, "CA$");
    let repo = CurrencyRepository::new(&conn);
    let currencies = repo.list_currencies().unwrap();
    assert_eq!(currencies.len(), 3);
    assert_eq!(currencies[0].code, "CAD");
    assert_eq!(currencies[1].code, "EUR");
    assert_eq!(currencies[2].code, "USD");
}

// ── Input normalization: whitespace handling ─────────────────────

#[test]
fn create_exchange_rate_normalizes_currency_whitespace() {
    // "USD " (trailing space) passes the trim().is_empty() validation
    // but must be stored normalized so a "USD" lookup finds it.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("USD ", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    assert_eq!(row.from_currency, "USD", "from_currency must be trimmed");
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-07-01")
        .unwrap()
        .expect("rate must be findable by normalized code");
    assert_eq!(found.id, row.id);
}

#[test]
fn create_exchange_rate_rejects_whitespace_only_currency() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("   ", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "from_currency",
            ..
        }
    ));
}

#[test]
fn upsert_exchange_rate_normalizes_currency_whitespace() {
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .upsert_exchange_rate("USD ", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    assert_eq!(row.from_currency, "USD", "from_currency must be trimmed");
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-07-01")
        .unwrap()
        .expect("rate must be findable by normalized code");
    assert_eq!(found.id, row.id);
}

// ── Currency-format settings delegation (R2 Phase 5) ─────────────

#[test]
fn default_currency_defaults_to_none() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_default_currency().unwrap(), None);
}

#[test]
fn default_currency_roundtrip() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_default_currency("IDR").unwrap();
    assert_eq!(repo.get_default_currency().unwrap(), Some("IDR".into()));
    // Overwrite to a different code.
    repo.set_default_currency("USD").unwrap();
    assert_eq!(repo.get_default_currency().unwrap(), Some("USD".into()));
}

#[test]
fn set_default_currency_canonicalizes_case_and_whitespace() {
    // The scoped bridge door validates with Currency::from_str, which
    // accepts "idr" and normalises it to IDR -- but the repository used
    // to store the argument verbatim. Exact-match consumers (the
    // receivables summary totals map, EOD currency slices) then miss
    // the store's own bucket and report another currency's money.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_default_currency(" idr ").unwrap();
    assert_eq!(repo.get_default_currency().unwrap(), Some("IDR".into()));
}

#[test]
fn set_default_currency_refuses_malformed_code_and_keeps_previous() {
    // A malformed stored default breaks checkout later ("invalid
    // default currency code") far from the write that caused it.
    // Refuse at the write, naming the field, and leave the previous
    // value untouched -- no partial write.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_default_currency("IDR").unwrap();
    for bad in ["", "  ", "ID", "IDRX", "ID1"] {
        let err = repo.set_default_currency(bad).unwrap_err();
        assert!(
            matches!(err, CurrencyError::Validation { field: "code", .. }),
            "expected Validation naming code for {bad:?}, got {err:?}"
        );
        assert_eq!(
            repo.get_default_currency().unwrap(),
            Some("IDR".into()),
            "refused write {bad:?} must not replace the previous default"
        );
    }
}

#[test]
fn get_default_currency_canonicalizes_legacy_stored_value() {
    // Rows written before canonicalisation (or by another writer) can
    // hold " idr "; reading must hand consumers the canonical code so
    // exact-match money buckets line up without a migration.
    let conn = fresh();
    // Seed the legacy row directly: the typed setter now
    // canonicalises on write, which would bypass the read-side
    // canonicalisation under test.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', ' idr ') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_default_currency().unwrap(), Some("IDR".into()));
}

#[test]
fn currency_format_defaults_to_symbol() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_currency_format().unwrap(), "symbol");
}

#[test]
fn currency_format_roundtrip() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_format("code").unwrap();
    assert_eq!(repo.get_currency_format().unwrap(), "code");
}

#[test]
fn currency_symbol_position_defaults_to_prefix() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_currency_symbol_position().unwrap(), "prefix");
}

#[test]
fn currency_symbol_position_roundtrip() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_symbol_position("suffix").unwrap();
    assert_eq!(repo.get_currency_symbol_position().unwrap(), "suffix");
}

#[test]
fn currency_decimal_separator_defaults_to_dot() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_currency_decimal_separator().unwrap(), "dot");
}

#[test]
fn currency_decimal_separator_roundtrip() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_decimal_separator("comma").unwrap();
    assert_eq!(repo.get_currency_decimal_separator().unwrap(), "comma");
}

#[test]
fn currency_thousands_separator_defaults_to_comma() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "comma");
}

#[test]
fn currency_thousands_separator_roundtrip() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_thousands_separator("space").unwrap();
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "space");
}

#[test]
fn all_currency_format_settings_are_independent() {
    // Each setting writes its own key: setting one must not disturb
    // the others (regression guard against key collisions).
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_format("code").unwrap();
    repo.set_currency_symbol_position("suffix").unwrap();
    repo.set_currency_decimal_separator("comma").unwrap();
    repo.set_currency_thousands_separator("dot").unwrap();
    repo.set_default_currency("EUR").unwrap();

    assert_eq!(repo.get_currency_format().unwrap(), "code");
    assert_eq!(repo.get_currency_symbol_position().unwrap(), "suffix");
    assert_eq!(repo.get_currency_decimal_separator().unwrap(), "comma");
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "dot");
    assert_eq!(repo.get_default_currency().unwrap(), Some("EUR".into()));
}

// ── get_latest_exchange_rate edge cases ──────────────────────────

#[test]
fn get_latest_unique_pair_date_constraint_prevents_duplicate_rows() {
    // The schema has UNIQUE (from_currency, to_currency, effective_date),
    // so creating a second rate for the same pair+date must be refused —
    // the created_at tie-break in the query is defensive, not reachable
    // through the repository API. The refusal is a caller error, not a
    // storage fault: like the unknown-currency check (MSL-49) and the
    // PG twin (unique violation -> 409), it must surface as Validation
    // naming effective_date, never a raw Db constraint error that the
    // IPC layer reports as an internal failure. A non-padded spelling
    // of the same date collides with its canonical twin, and the
    // original rate survives both refused writes untouched.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let original = repo
        .create_exchange_rate("USD", "EUR", 900_000, "manual", "2026-07-01")
        .unwrap();
    for duplicate_date in ["2026-07-01", "2026-7-1"] {
        let err = repo
            .create_exchange_rate("USD", "EUR", 920_000, "manual", duplicate_date)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "effective_date",
                    ..
                }
            ),
            "duplicate (from,to,effective_date) via {duplicate_date:?} must be \
             Validation naming effective_date, got {err:?}"
        );
    }
    let rows = repo.list_exchange_rates_for_pair("USD", "EUR").unwrap();
    assert_eq!(rows.len(), 1, "refused duplicates must write no row");
    assert_eq!(rows[0].id, original.id);
    assert_eq!(
        rows[0].rate_millionths, 900_000,
        "a refused duplicate must not replace the original rate"
    );
}

#[test]
fn get_latest_forward_fallback_picks_earliest_future_rate() {
    // No rate on/before the date: the earliest future rate wins.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "GBP", 780_000, "ecb", "2026-08-01")
        .unwrap();
    repo.create_exchange_rate("USD", "GBP", 790_000, "ecb", "2026-09-01")
        .unwrap();
    let got = repo
        .get_latest_exchange_rate("USD", "GBP", "2026-07-01")
        .unwrap()
        .expect("forward fallback must exist");
    assert_eq!(got.rate_millionths, 780_000, "earliest future rate");
    assert_eq!(got.effective_date, "2026-08-01");
}

#[test]
fn get_latest_exact_date_inclusive() {
    // The on-or-before bound is inclusive: a rate effective ON the
    // requested date must be selected.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "JPY", "392", "Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "JPY", 150_000_000, "ecb", "2026-07-15")
        .unwrap();
    let got = repo
        .get_latest_exchange_rate("USD", "JPY", "2026-07-15")
        .unwrap()
        .expect("rate effective on the date must be found");
    assert_eq!(got.rate_millionths, 150_000_000);
}

#[test]
fn get_latest_ignores_other_pairs() {
    // Only rates for the requested pair participate; an unrelated
    // pair's future/historical rates must not leak in.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("EUR", "GBP", 850_000, "ecb", "2026-01-01")
        .unwrap();
    assert!(
        repo.get_latest_exchange_rate("USD", "EUR", "2026-07-01")
            .unwrap()
            .is_none(),
        "an unrelated pair's rate must not satisfy a USD/EUR lookup"
    );
}

// ── FK enforcement + list-for-pair empty ─────────────────────────

#[test]
fn create_exchange_rate_rejects_unknown_currency() {
    // exchange_rates.from_currency/to_currency have FK references to
    // currencies(code); a code not in the table must be rejected.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("XXX", "EUR", 920_000, "manual", "2026-01-01")
        .expect_err("a rate for an unknown currency must be rejected");
    // MSL-49: the KIND matters, not just that something failed. A bare FK
    // failure reads as a storage fault; the caller needs the field to fix.
    match err {
        CurrencyError::Validation { field, message } => {
            assert_eq!(field, "from_currency", "the error names the off field");
            assert!(
                message.contains("XXX"),
                "and echoes the rejected code: {message}"
            );
        }
        other => panic!("expected a Validation naming the currency, got {other:?}"),
    }
}

#[test]
fn upsert_exchange_rate_rejects_unknown_currency() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .upsert_exchange_rate("USD", "ZZZ", 920_000, "manual", "2026-01-01")
        .expect_err("an upsert for an unknown currency must be rejected");
    match err {
        CurrencyError::Validation { field, message } => {
            assert_eq!(field, "to_currency");
            assert!(message.contains("ZZZ"), "echoes the code: {message}");
        }
        other => panic!("expected a Validation naming the currency, got {other:?}"),
    }
}

#[test]
fn list_exchange_rates_for_pair_empty_returns_empty() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    let rates = repo.list_exchange_rates_for_pair("USD", "EUR").unwrap();
    assert!(rates.is_empty(), "no rates for the pair → empty vec");
}

#[test]
fn list_exchange_rates_orders_recent_first_within_pair() {
    // CUR-04 residual: the PaymentModal no-session fallback picks the
    // FIRST row of a pair from this list. Ordered only by
    // (from, to), SQLite returns insertion order — so a pair whose
    // older rate was entered first surfaced the stale rate. Within a
    // pair the newest effective date must come first, matching
    // list_exchange_rates_for_pair.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "IDR", "360", "Rupiah", 0, "Rp");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "IDR", 15_000_000_000, "manual", "2026-01-05")
        .unwrap();
    repo.create_exchange_rate("USD", "IDR", 16_300_000_000, "manual", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("IDR", "USD", 61_000, "manual", "2026-06-01")
        .unwrap();

    let rates = repo.list_exchange_rates().unwrap();
    let usd_idr: Vec<_> = rates
        .iter()
        .filter(|r| r.from_currency == "USD" && r.to_currency == "IDR")
        .collect();
    assert_eq!(usd_idr.len(), 2);
    assert_eq!(
        usd_idr[0].effective_date, "2026-06-01",
        "newest effective rate must lead its pair"
    );
    assert_eq!(usd_idr[1].effective_date, "2026-01-05");
}

// ── CUR-11: bounded latest-per-pair listing ──────────────────────────

#[test]
fn list_latest_exchange_rates_returns_one_row_per_pair() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-06-28")
        .unwrap();
    let rows = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(rows.len(), 2, "one row per pair, not the full history");
    let eur = rows.iter().find(|r| r.to_currency == "EUR").unwrap();
    assert_eq!(eur.rate_millionths, 920_000, "newest effective_date wins");
    assert_eq!(eur.effective_date, "2026-06-28");
}

#[test]
fn list_latest_exchange_rates_is_pair_independent() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    // Same dates, opposite direction — each pair resolves independently.
    repo.create_exchange_rate("EUR", "USD", 1_100_000, "ecb", "2026-06-10")
        .unwrap();
    let rows = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(rows.len(), 2);
    let fwd = rows.iter().find(|r| r.to_currency == "EUR").unwrap();
    assert_eq!(fwd.rate_millionths, 920_000);
    let rev = rows.iter().find(|r| r.to_currency == "USD").unwrap();
    assert_eq!(rev.rate_millionths, 1_100_000);
}

#[test]
fn list_latest_exchange_rates_empty_table() {
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    assert_eq!(repo.list_latest_exchange_rates().unwrap(), []);
}

// ── Mutation-strength pins (manual mutant survivors) ────────────────

#[test]
fn bounded_list_clamps_limit_and_default_list_caps_at_500() {
    // Survivors: clamp(1,1000) lower/upper bounds and the 500 default
    // cap were all unpinned — no test ever exceeded them.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    for i in 0..1005_i64 {
        let date = format!(
            "{:04}-{:02}-{:02}",
            2000 + i / 360,
            (i / 30) % 12 + 1,
            i % 30 + 1
        );
        conn.execute(
            "INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
             VALUES (?1, 'USD', 'EUR', 900000, 'manual', ?2)",
            rusqlite::params![format!("bulk-{i}"), date],
        )
        .unwrap();
    }
    let repo = CurrencyRepository::new(&conn);
    let one = repo.list_exchange_rates_bounded(0).unwrap();
    assert_eq!(one.len(), 1, "limit 0 clamps up to 1, not an empty page");
    assert_eq!(
        repo.list_exchange_rates_bounded(5000).unwrap().len(),
        1000,
        "limit above the ceiling clamps down to 1000"
    );
    assert_eq!(
        repo.list_exchange_rates().unwrap().len(),
        500,
        "default listing caps at DEFAULT_MAX_EXCHANGE_RATES"
    );
}

#[test]
fn create_and_upsert_normalize_lowercase_codes() {
    // Survivor: removing to_uppercase() passed every test, because the
    // whitespace tests only ever fed already-uppercase codes. A stored
    // lowercase row is invisible to the canonical uppercase lookup.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("usd", "eur", 920_000, "ecb", "2026-06-28")
        .unwrap();
    assert_eq!(row.from_currency, "USD");
    assert_eq!(row.to_currency, "EUR");
    let row = repo
        .upsert_exchange_rate("usd", "eur", 930_000, "ecb", "2026-06-29")
        .unwrap();
    assert_eq!(row.from_currency, "USD");
    assert_eq!(row.to_currency, "EUR");
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-07-01")
        .unwrap()
        .expect("normalized row must be findable by canonical code");
    assert_eq!(found.id, row.id);
}

#[test]
fn delete_removes_only_the_named_row_and_notfound_names_it() {
    // Survivors: a delete-all mutant and a renamed NotFound entity both
    // passed — the old tests deleted the only row and matched only the
    // error variant.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    let eur = repo
        .create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    let jpy = repo
        .create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-06-28")
        .unwrap();
    repo.delete_exchange_rate(&eur.id).unwrap();
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 1, "only the named row is deleted");
    assert_eq!(rates[0].id, jpy.id, "the sibling row survives");
    let err = repo.delete_exchange_rate("missing-id").unwrap_err();
    match err {
        CurrencyError::NotFound { entity, id } => {
            assert_eq!(entity, "exchange_rate");
            assert_eq!(id, "missing-id");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(
        repo.list_exchange_rates().unwrap().len(),
        1,
        "a refused delete removes nothing"
    );
}

#[test]
fn list_latest_exchange_rates_ordered_by_pair() {
    // Survivor: reversing the outer ORDER BY passed, because the old
    // tests located rows with find() instead of pinning the sequence
    // consumers render.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    repo.create_exchange_rate("EUR", "USD", 1_080_000, "ecb", "2026-06-28")
        .unwrap();
    let rows = repo.list_latest_exchange_rates().unwrap();
    let pairs: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.from_currency.as_str(), r.to_currency.as_str()))
        .collect();
    assert_eq!(pairs, [("EUR", "USD"), ("USD", "EUR"), ("USD", "JPY")]);
}

#[test]
fn unknown_currency_twins_name_the_offending_field() {
    // Survivor: create checking the from-code twice passed, because only
    // create-unknown-from and upsert-unknown-to were pinned. Pin the
    // other two corners: the error kind must be Validation naming the
    // field, not a raw FK storage failure.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("USD", "ZZZ", 920_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "to_currency",
            ..
        }
    ));
    let err = repo
        .upsert_exchange_rate("XXX", "USD", 920_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "from_currency",
            ..
        }
    ));
}

#[test]
fn non_positive_rate_validation_names_the_rate_field() {
    // Survivor: renaming the validation field passed, because the zero /
    // negative tests asserted only is_err().
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    for err in [
        repo.create_exchange_rate("USD", "EUR", 0, "manual", "2026-01-01")
            .unwrap_err(),
        repo.upsert_exchange_rate("USD", "EUR", -1, "manual", "2026-01-01")
            .unwrap_err(),
    ] {
        assert!(matches!(
            err,
            CurrencyError::Validation {
                field: "rate_millionths",
                ..
            }
        ));
    }
}

// ── Normalization twins: write/read must agree ──────────────────────

#[test]
fn same_currency_pair_after_normalization_is_refused() {
    // The bridge refuses USD->USD by exact string compare, but the
    // repository normalizes case, so USD->usd used to persist a
    // same-currency rate that latest-rate selection could then apply
    // instead of the identity rate.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    let repo = CurrencyRepository::new(&conn);
    for err in [
        repo.create_exchange_rate("USD", "usd", 920_000, "manual", "2026-01-01")
            .unwrap_err(),
        repo.upsert_exchange_rate("usd", " USD ", 920_000, "manual", "2026-01-01")
            .unwrap_err(),
    ] {
        assert!(matches!(
            err,
            CurrencyError::Validation {
                field: "to_currency",
                ..
            }
        ));
    }
    assert!(repo.list_exchange_rates().unwrap().is_empty());
}

#[test]
fn source_and_effective_date_are_stored_trimmed() {
    // Currency codes were trimmed before storage but source and
    // effective_date were stored verbatim: a padded date evades the
    // (from,to,effective_date) uniqueness rule and sorts before every
    // clean date, so latest-rate selection can pick the wrong row.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("USD", "EUR", 920_000, " ecb ", " 2026-06-28 ")
        .unwrap();
    assert_eq!(row.source, "ecb");
    assert_eq!(row.effective_date, "2026-06-28");
    assert!(
        repo.create_exchange_rate("USD", "EUR", 930_000, "ecb", "2026-06-28")
            .is_err(),
        "padded and clean spellings of one date are the same row"
    );
    let row = repo
        .upsert_exchange_rate("USD", "EUR", 940_000, " ecb ", " 2026-06-29 ")
        .unwrap();
    assert_eq!(row.source, "ecb");
    assert_eq!(row.effective_date, "2026-06-29");
}

#[test]
fn pair_lookups_normalize_currency_codes() {
    // Writes accept and normalize lowercase/padded codes, but the pair
    // lookups compared verbatim, so the same spelling that created a
    // rate could not read it back.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    let found = repo
        .get_latest_exchange_rate(" usd ", "eur", "2026-07-01")
        .unwrap()
        .expect("lookup must normalize like the write path");
    assert_eq!(found.id, row.id);
    let pair = repo.list_exchange_rates_for_pair("usd", " eur ").unwrap();
    assert_eq!(pair.len(), 1);
    assert_eq!(pair[0].id, row.id);
}

#[test]
fn smallest_positive_rate_is_accepted_by_create_and_upsert() {
    // Survivor: tightening either write path to `rate_millionths <= 1`
    // passed every test, because no fixture used the smallest valid
    // rate. 1 millionth (0.000001) is strictly positive and is the
    // resolution floor rate-sync can legitimately persist (5e-7 rounds
    // to it), so both twins must accept and store it verbatim.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let row = repo
        .create_exchange_rate("USD", "EUR", 1, "manual", "2026-06-28")
        .unwrap();
    assert_eq!(row.rate_millionths, 1);
    assert_eq!(row.display_rate(), "0.000001");
    let row = repo
        .upsert_exchange_rate("USD", "EUR", 1, "manual", "2026-06-29")
        .unwrap();
    assert_eq!(row.rate_millionths, 1);
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-07-01")
        .unwrap()
        .expect("the 1-millionth rate must be selectable");
    assert_eq!(found.id, row.id);
    assert_eq!(found.rate_millionths, 1);
}

#[test]
fn get_latest_trims_a_padded_as_of_date() {
    // Survivor: dropping the as-of trim passed every test. Untrimmed,
    // " 2026-07-01 " sorts before every clean date, so the
    // on-or-before arm matches nothing and the forward fallback
    // returns the EARLIEST rate instead of the current one -- a stale
    // rate silently applied at checkout.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    let current = repo
        .create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    for as_of in [" 2026-07-01 ", " 2026-06-28 "] {
        let found = repo
            .get_latest_exchange_rate("USD", "EUR", as_of)
            .unwrap()
            .expect("padded as-of must still select a rate");
        assert_eq!(
            found.id, current.id,
            "as_of {as_of:?} picks the current rate"
        );
        assert_eq!(found.rate_millionths, 920_000);
    }
}

#[test]
fn list_latest_same_to_currency_pairs_do_not_shadow_each_other() {
    // Survivor: dropping the inner subquery's from_currency condition
    // passed every test, because no fixture had two pairs sharing a
    // to_currency. Without it, the newest row for the shared target
    // wins for BOTH pairs and the other pair vanishes from the
    // latest-rates list consumers convert with.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-06-28")
        .unwrap();
    // Same to_currency, different from_currency, newest date overall.
    repo.create_exchange_rate("GBP", "EUR", 1_170_000, "ecb", "2026-07-15")
        .unwrap();
    let rows = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(rows.len(), 2, "one row per pair, shared target or not");
    let usd = rows.iter().find(|r| r.from_currency == "USD").unwrap();
    assert_eq!(
        usd.rate_millionths, 920_000,
        "USD pair keeps its own latest"
    );
    assert_eq!(usd.effective_date, "2026-06-28");
    let gbp = rows.iter().find(|r| r.from_currency == "GBP").unwrap();
    assert_eq!(gbp.rate_millionths, 1_170_000);
}

#[test]
fn non_padded_effective_date_is_canonicalized_and_cannot_shadow_newer_rate() {
    // The command/API layers validate with chrono "%Y-%m-%d", which
    // accepts non-zero-padded forms like "2026-8-1". Stored verbatim,
    // that string sorts AFTER "2026-12-01" lexicographically, so
    // latest-rate selection resurrects the stale August rate in
    // January; it also evades the (pair, effective_date) uniqueness
    // rule against its padded twin. The repository must store one
    // canonical spelling per date.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let row = repo
        .create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-8-1")
        .unwrap();
    assert_eq!(row.effective_date, "2026-08-01", "stored canonically");
    assert!(
        repo.create_exchange_rate("USD", "EUR", 910_000, "ecb", "2026-08-01")
            .is_err(),
        "padded and non-padded spellings of one date are the same row"
    );
    let replaced = repo
        .upsert_exchange_rate("USD", "EUR", 910_000, "ecb", "2026-8-1")
        .unwrap();
    assert_eq!(replaced.effective_date, "2026-08-01");
    assert_eq!(repo.list_exchange_rates().unwrap().len(), 1);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-12-01")
        .unwrap();
    let latest = repo
        .get_latest_exchange_rate("USD", "EUR", "2027-01-01")
        .unwrap()
        .expect("a rate must be selectable");
    assert_eq!(latest.rate_millionths, 920_000, "December rate is current");
    assert_eq!(latest.effective_date, "2026-12-01");
}

#[test]
fn invalid_effective_date_is_refused_by_create_and_upsert() {
    // Only non-emptiness was checked here; a nonsense date that slips
    // past a caller (rate-sync feeds an external date straight into
    // upsert) sorts arbitrarily and can shadow or hide real rates.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    for bad in [
        "2026-02-30",
        "2026-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-01-00",
        "2026-01-32",
        "not-a-date",
        "2026/01/01",
        "2026-01-01T00:00:00",
    ] {
        let err = repo
            .create_exchange_rate("USD", "EUR", 920_000, "ecb", bad)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "effective_date",
                    ..
                }
            ),
            "create must refuse {bad:?} naming effective_date, got {err:?}"
        );
    }
    let err = repo
        .upsert_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-02-30")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
    assert!(
        repo.list_exchange_rates().unwrap().is_empty(),
        "refused dates store nothing"
    );
    // Real leap days still pass, including the 400-year rule.
    let row = repo
        .create_exchange_rate("USD", "EUR", 920_000, "ecb", "2024-2-29")
        .unwrap();
    assert_eq!(row.effective_date, "2024-02-29");
    let row = repo
        .create_exchange_rate("USD", "GBP", 790_000, "ecb", "2000-02-29")
        .unwrap();
    assert_eq!(row.effective_date, "2000-02-29");
}

#[test]
fn get_latest_non_padded_as_of_does_not_select_a_future_rate() {
    // Twin of the write path: a non-padded as-of compares greater
    // than every padded date in its year, so the December rate
    // counted as already effective in August.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-08-02")
        .unwrap();
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-12-01")
        .unwrap();
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-8-15")
        .unwrap()
        .expect("August rate must be selectable");
    assert_eq!(found.rate_millionths, 900_000);
    assert_eq!(found.effective_date, "2026-08-02");
    let err = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-02-30")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
}

#[test]
fn month_length_table_accepts_31st_only_in_31_day_months() {
    // Mutation survivors: shrinking the 31-day arm to 30 (refusing
    // legitimate month-end rates) and stretching the 30-day arm to 31
    // (storing a nonexistent Apr 31 that sorts after Apr 30 and can
    // shadow the real month-end rate) both passed every test — no
    // case ever used a 31st. February is pinned by the leap tests.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    for month in [1, 3, 5, 7, 8, 10, 12] {
        let date = format!("2026-{month:02}-31");
        let row = repo
            .create_exchange_rate("USD", "EUR", 920_000, "ecb", &date)
            .unwrap_or_else(|e| panic!("{date} is a real date and must be accepted: {e:?}"));
        assert_eq!(row.effective_date, date);
    }
    for month in [4, 6, 9, 11] {
        let date = format!("2026-{month:02}-31");
        let err = repo
            .create_exchange_rate("USD", "EUR", 920_000, "ecb", &date)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "effective_date",
                    ..
                }
            ),
            "{date} does not exist and must be refused naming effective_date, got {err:?}"
        );
    }
    let err = repo
        .upsert_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-04-31")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
    assert_eq!(
        repo.list_exchange_rates().unwrap().len(),
        7,
        "only the seven real month-end rates were stored"
    );
}

#[test]
fn effective_date_digit_widths_are_exact() {
    // Mutation survivors: widening the year to 2-4 digits or the day
    // to 3 digits passed every test. The stored form is canonical
    // either way, so this pins the documented contract — a real
    // YYYY-MM-DD date, with only the month/day zero-padding optional
    // (the spelling the command layers accept) — rather than letting
    // the accepted grammar drift by accident.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    for bad in ["26-01-01", "02026-01-01", "2026-001-01", "2026-01-001"] {
        let err = repo
            .create_exchange_rate("USD", "EUR", 920_000, "ecb", bad)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "effective_date",
                    ..
                }
            ),
            "{bad:?} is not YYYY-MM-DD and must be refused, got {err:?}"
        );
    }
    let err = repo
        .get_latest_exchange_rate("USD", "EUR", "26-01-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
    assert!(repo.list_exchange_rates().unwrap().is_empty());
}

#[test]
fn pre_1000_effective_year_stays_zero_padded_and_cannot_shadow_current_rate() {
    // Mutation survivor: dropping the `:04` year padding in the
    // canonical stored form passed every test, because no case used a
    // year below 1000. Stored as "999-01-01" the ancient rate sorts
    // after every 2xxx date lexicographically ('9' > '2'), so
    // latest-rate selection would apply it over the current rate —
    // the same stale-rate resurrection the zero-padded canonical
    // form exists to prevent, one digit to the left.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let ancient = repo
        .create_exchange_rate("USD", "EUR", 500_000, "ecb", "0999-01-01")
        .unwrap();
    assert_eq!(
        ancient.effective_date, "0999-01-01",
        "stored form must keep the zero-padded year"
    );
    let upserted = repo
        .upsert_exchange_rate("USD", "EUR", 510_000, "ecb", "0999-1-2")
        .unwrap();
    assert_eq!(upserted.effective_date, "0999-01-02");
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();

    let latest = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(
        latest[0].rate_millionths, 920_000,
        "the current rate must win over the pre-1000 rate"
    );
    let as_of_now = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-06-01")
        .unwrap()
        .expect("a rate is effective by 2026");
    assert_eq!(as_of_now.rate_millionths, 920_000);
    let as_of_1500 = repo
        .get_latest_exchange_rate("USD", "EUR", "1500-01-01")
        .unwrap()
        .expect("the pre-1000 rate is effective by 1500");
    assert_eq!(
        as_of_1500.rate_millionths, 510_000,
        "as-of between the two rates must select the ancient one,          not fall forward to the future rate"
    );
    let as_of_0999 = repo
        .get_latest_exchange_rate("USD", "EUR", "0999-06-01")
        .unwrap()
        .expect("a rate is effective in 0999");
    assert_eq!(as_of_0999.rate_millionths, 510_000);
}

#[test]
fn pair_lookups_do_not_leak_same_to_currency_pairs() {
    // Mutation survivors (2026-12-31): dropping the from_currency
    // condition from get_latest (both arms) and from
    // list_exchange_rates_for_pair passed every test, because no
    // fixture had another pair sharing the target currency. Without
    // it, a GBP->EUR rate is selected as the USD->EUR checkout rate
    // and leaks into the USD->EUR pair listing.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    let repo = CurrencyRepository::new(&conn);
    let target = repo
        .create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    // Same to_currency, different from_currency, newer date.
    repo.create_exchange_rate("GBP", "EUR", 1_170_000, "ecb", "2026-06-20")
        .unwrap();
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-07-01")
        .unwrap()
        .expect("USD->EUR rate must be selectable");
    assert_eq!(found.id, target.id, "on-or-before arm stays in its pair");
    assert_eq!(found.rate_millionths, 900_000);
    let pair = repo.list_exchange_rates_for_pair("USD", "EUR").unwrap();
    assert_eq!(pair.len(), 1, "pair listing must not leak GBP->EUR");
    assert_eq!(pair[0].id, target.id);
    // Forward-looking arm: the earliest future rate must also be the
    // requested pair's, not an earlier future rate into the same
    // target currency from another source currency.
    let future = repo
        .create_exchange_rate("USD", "GBP", 790_000, "ecb", "2026-08-10")
        .unwrap();
    repo.create_exchange_rate("EUR", "GBP", 850_000, "ecb", "2026-08-01")
        .unwrap();
    let found = repo
        .get_latest_exchange_rate("USD", "GBP", "2026-07-01")
        .unwrap()
        .expect("forward fallback must exist");
    assert_eq!(found.id, future.id, "forward arm stays in its pair");
    assert_eq!(found.effective_date, "2026-08-10");
}

#[test]
fn whitespace_only_source_is_refused_by_create_and_upsert() {
    // Mutation survivors (2026-12-31): checking source.is_empty()
    // instead of source.trim().is_empty() in either write twin passed
    // every test, because only the empty string was pinned. A
    // whitespace-only source trims to "" on storage, persisting a
    // rate with no provenance.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let original = repo
        .create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-06-01")
        .unwrap();
    for err in [
        repo.create_exchange_rate("USD", "EUR", 920_000, "   ", "2026-06-28")
            .unwrap_err(),
        repo.upsert_exchange_rate("USD", "EUR", 920_000, " \t ", "2026-06-01")
            .unwrap_err(),
    ] {
        assert!(matches!(
            err,
            CurrencyError::Validation {
                field: "source",
                ..
            }
        ));
    }
    let rates = repo.list_exchange_rates().unwrap();
    assert_eq!(rates.len(), 1, "refused writes store nothing");
    assert_eq!(rates[0].id, original.id, "upsert refusal keeps the row");
    assert_eq!(rates[0].source, "ecb");
    assert_eq!(rates[0].rate_millionths, 900_000);
}

#[test]
fn get_default_currency_returns_malformed_stored_value_verbatim() {
    // Mutation survivors (2026-12-31): weakening the canonical-form
    // guard to `||`, or returning the canonical form unconditionally,
    // passed every test, because only a well-formed legacy value was
    // pinned. A stored value that is not a three-letter code must
    // come back verbatim so the caller's validation sees the real
    // stored bytes instead of a silently re-denominated store.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    for stored in [" id1 ", "idrx", "  "] {
        // Plant the legacy row directly: every current write door
        // refuses malformed codes, so only a pre-canonicalisation or
        // foreign writer can leave one behind.
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('currency.default', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![stored],
        )
        .unwrap();
        assert_eq!(
            repo.get_default_currency().unwrap(),
            Some(stored.to_owned()),
            "malformed stored default {stored:?} must be returned verbatim"
        );
    }
}

#[test]
fn sign_prefixed_effective_date_parts_are_refused() {
    // Mutation survivor (2026-12-31): dropping the ascii-digit check
    // in canonical_effective_date passed every test, because Rust's
    // u32 parser accepts a leading '+': "+202-01-01" stored as year
    // 0202 and "2026-+1-01" as January, drifting the accepted
    // grammar away from a real YYYY-MM-DD date.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    for bad in ["+202-01-01", "2026-+1-01", "2026-01-+1"] {
        let err = repo
            .create_exchange_rate("USD", "EUR", 920_000, "ecb", bad)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "effective_date",
                    ..
                }
            ),
            "create must refuse {bad:?} naming effective_date, got {err:?}"
        );
    }
    let err = repo
        .upsert_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-+1-01")
        .unwrap_err();
    assert!(matches!(
        err,
        CurrencyError::Validation {
            field: "effective_date",
            ..
        }
    ));
    assert!(
        repo.list_exchange_rates().unwrap().is_empty(),
        "refused dates store nothing"
    );
}

#[test]
fn latest_rate_selection_matches_brute_force_oracle_over_generated_history() {
    // Property pin: point cases pin on-or-before, exact-date, and the
    // forward fallback separately, but selection must agree with a
    // brute-force oracle over a whole shuffled history -- newest
    // effective date on or before as-of, else the earliest future
    // rate, never another pair's row. list_latest must likewise
    // return exactly the oracle's per-pair maximum.
    use std::collections::BTreeMap;

    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);

    // Deterministic generated history: unique dates (day <= 28 keeps
    // every month valid), distinct rates, inserted in shuffled order.
    let mut eur_by_date: BTreeMap<String, i64> = BTreeMap::new();
    let mut jpy_by_date: BTreeMap<String, i64> = BTreeMap::new();
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state >> 33
    };
    while eur_by_date.len() < 40 {
        let year = 2024 + next() % 4;
        let month = 1 + next() % 12;
        let day = 1 + next() % 28;
        let date = format!("{year:04}-{month:02}-{day:02}");
        let rate = 500_000 + (next() % 900_000) as i64;
        eur_by_date.entry(date).or_insert(rate);
    }
    while jpy_by_date.len() < 15 {
        let year = 2024 + next() % 4;
        let month = 1 + next() % 12;
        let day = 1 + next() % 28;
        let date = format!("{year:04}-{month:02}-{day:02}");
        let rate = 100_000_000 + (next() % 80_000_000) as i64;
        jpy_by_date.entry(date).or_insert(rate);
    }
    let mut inserts: Vec<(&str, &String, i64)> = eur_by_date
        .iter()
        .map(|(date, rate)| ("EUR", date, *rate))
        .chain(jpy_by_date.iter().map(|(date, rate)| ("JPY", date, *rate)))
        .collect();
    // Fisher-Yates with the same deterministic generator.
    for i in (1..inserts.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        inserts.swap(i, j);
    }
    for (to, date, rate) in &inserts {
        repo.create_exchange_rate("USD", to, *rate, "oracle", date)
            .unwrap();
    }

    // Probe before the first rate, on every stored date, between
    // stored dates, and after the last rate.
    let mut probes: Vec<String> = vec!["2020-01-01".into(), "2030-12-31".into()];
    for date in eur_by_date.keys() {
        probes.push(date.clone());
        // A mid-month probe in the same month as a stored date.
        probes.push(format!("{}-15", &date[..7]));
    }
    for as_of in &probes {
        let expected = eur_by_date
            .range(..=as_of.clone())
            .next_back()
            .or_else(|| eur_by_date.range(as_of.clone()..).next())
            .expect("history is non-empty");
        let got = repo
            .get_latest_exchange_rate("USD", "EUR", as_of)
            .unwrap()
            .expect("a rate must be selected");
        assert_eq!(
            (&got.effective_date, got.rate_millionths),
            (expected.0, *expected.1),
            "as-of {as_of} must select the oracle rate"
        );
        assert_eq!(got.to_currency, "EUR", "selection must stay in-pair");
    }

    let latest = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(latest.len(), 2, "exactly one row per pair");
    for (to, history) in [("EUR", &eur_by_date), ("JPY", &jpy_by_date)] {
        let expected = history.iter().next_back().unwrap();
        let got = latest.iter().find(|r| r.to_currency == to).unwrap();
        assert_eq!(
            (&got.effective_date, got.rate_millionths),
            (expected.0, *expected.1),
            "list_latest {to} must be the pair maximum"
        );
    }
}

#[test]
fn unicode_expansion_never_invents_a_default_currency_code() {
    // Canonicalisation must never invent a code the caller did not
    // name. Unicode uppercase expands some characters: "ß" -> "SS"
    // and the ligature "ﬀ" -> "FF", so the two-character non-codes
    // "ßp" and "ﬀa" used to canonicalise into the well-formed
    // three-letter codes "SSP" and "FFA" and pass the shape check --
    // silently re-denominating the store to a currency nobody
    // selected. The typed Currency door (foundation) is ASCII-only
    // and refuses both spellings; this repository must agree.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_default_currency("IDR").unwrap();
    for bad in ["\u{df}p", "\u{fb00}a"] {
        let err = repo.set_default_currency(bad).unwrap_err();
        assert!(
            matches!(err, CurrencyError::Validation { field: "code", .. }),
            "expected Validation naming code for {bad:?}, got {err:?}"
        );
        assert_eq!(
            repo.get_default_currency().unwrap(),
            Some("IDR".into()),
            "refused write {bad:?} must not replace the previous default"
        );
    }
    // A legacy/foreign stored expansion spelling is malformed, so it
    // comes back verbatim for the caller's validation instead of
    // being read as the invented code.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params!["\u{df}p"],
    )
    .unwrap();
    assert_eq!(
        repo.get_default_currency().unwrap(),
        Some("\u{df}p".into()),
        "stored expansion spelling must not be read as SSP"
    );
}

#[test]
fn unicode_expansion_never_aliases_an_exchange_rate_pair() {
    // Same invention at the pair doors: with SSP present in the
    // currencies table, "ßp" used to write and read the SSP pair --
    // a rate recorded or selected under a currency the caller never
    // named. Create/upsert must refuse naming the field, and pair
    // lookups must not alias onto the real SSP rows.
    let conn = fresh();
    seed_currency(&conn, "SSP", "728", "South Sudanese Pound", 2, "SSP");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    let repo = CurrencyRepository::new(&conn);
    let err = repo
        .create_exchange_rate("\u{df}p", "EUR", 500_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "from_currency",
                ..
            }
        ),
        "expected Validation naming from_currency, got {err:?}"
    );
    let err = repo
        .upsert_exchange_rate("EUR", "\u{df}p", 500_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "to_currency",
                ..
            }
        ),
        "expected Validation naming to_currency, got {err:?}"
    );
    assert!(
        repo.list_exchange_rates().unwrap().is_empty(),
        "refused expansion spellings must write no row"
    );
    repo.create_exchange_rate("SSP", "EUR", 500_000, "manual", "2026-01-01")
        .unwrap();
    assert!(
        repo.get_latest_exchange_rate("\u{df}p", "EUR", "2026-01-01")
            .unwrap()
            .is_none(),
        "lookup by expansion spelling must not alias the SSP pair"
    );
    assert!(
        repo.list_exchange_rates_for_pair("\u{df}p", "EUR")
            .unwrap()
            .is_empty(),
        "pair listing by expansion spelling must not alias the SSP pair"
    );
}

#[test]
fn legacy_non_positive_stored_rates_are_never_returned_as_usable() {
    // Write paths refuse rate_millionths <= 0, but the schema column is
    // `INTEGER NOT NULL DEFAULT 0` with no CHECK, so a legacy/foreign
    // writer can leave a zero or negative row behind. Every read path
    // used to return such a row verbatim: get_latest would hand a
    // converter a zero rate (money converts to nothing) or a negative
    // one, and the list paths disagreed with nothing -- they all
    // surfaced it. A non-positive stored row must be treated as
    // absent everywhere, falling back to the newest valid rate.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 900_000, "ecb", "2026-01-01")
        .unwrap();
    // Legacy rows seeded directly, bypassing create validation: a
    // zero rate newer than the valid USD->EUR rate, a pair whose only
    // row is negative, and a future zero ahead of a valid future rate.
    for (id, from, to, rate, date) in [
        ("legacy-zero", "USD", "EUR", 0_i64, "2026-02-01"),
        ("legacy-negative", "EUR", "JPY", -500_000, "2026-01-15"),
        ("legacy-future-zero", "USD", "JPY", 0, "2026-03-01"),
    ] {
        conn.execute(
            "INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
             VALUES (?1, ?2, ?3, ?4, 'legacy', ?5)",
            rusqlite::params![id, from, to, rate, date],
        )
        .unwrap();
    }
    repo.create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-04-01")
        .unwrap();

    // get_latest: newest stored row is the zero, but the valid older
    // rate is the current usable one.
    let got = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-02-15")
        .unwrap()
        .expect("valid older rate must still be selected");
    assert_eq!(
        (got.effective_date.as_str(), got.rate_millionths),
        ("2026-01-01", 900_000),
        "zero stored rate must not shadow the valid rate"
    );
    // A pair with only a negative row has no usable rate at all.
    assert!(
        repo.get_latest_exchange_rate("EUR", "JPY", "2026-02-15")
            .unwrap()
            .is_none(),
        "negative-only pair must read as absent, not as a usable rate"
    );
    // Forward-looking fallback skips the future zero too.
    let fwd = repo
        .get_latest_exchange_rate("USD", "JPY", "2026-02-15")
        .unwrap()
        .expect("valid future rate must be selected");
    assert_eq!(
        (fwd.effective_date.as_str(), fwd.rate_millionths),
        ("2026-04-01", 149_500_000),
        "forward fallback must skip the zero stored rate"
    );

    // Twin agreement: no list path surfaces a non-positive row, and
    // list_latest still reports the pair's newest *valid* rate.
    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
        repo.list_exchange_rates_for_pair("USD", "EUR").unwrap(),
    ] {
        assert!(
            rows.iter().all(|r| r.rate_millionths > 0),
            "list paths must never return a non-positive rate: {rows:?}"
        );
    }
    let latest = repo.list_latest_exchange_rates().unwrap();
    let eur = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "EUR")
        .expect("USD->EUR pair must remain listed via its valid rate");
    assert_eq!(eur.rate_millionths, 900_000);
    assert!(
        !latest
            .iter()
            .any(|r| r.from_currency == "EUR" && r.to_currency == "JPY"),
        "negative-only pair must not appear in latest rates"
    );
    assert_eq!(
        repo.list_exchange_rates_for_pair("EUR", "JPY")
            .unwrap()
            .len(),
        0,
        "pair listing must treat the negative row as absent"
    );
}

#[test]
fn legacy_same_currency_and_noncanonical_date_rates_are_never_returned_as_usable() {
    // Write paths refuse a same-currency pair and any effective_date
    // that is not a real zero-padded YYYY-MM-DD date, but the schema
    // has no CHECK on either, so a legacy/foreign writer can leave
    // such rows behind -- the same class as the non-positive stored
    // rates above. Every read path ordered lexicographically on the
    // stored string and returned them verbatim: a USD->USD row at 2.0
    // hands a converter a doubling rate where the identity rate
    // belongs, and a non-padded or garbage date sorts after every
    // real date in its year, so the stale row shadows the current
    // rate as "latest" forever. Such rows must read as absent,
    // falling back to the newest usable rate.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-12-01")
        .unwrap();
    repo.create_exchange_rate("EUR", "JPY", 160_000_000, "ecb", "2026-12-01")
        .unwrap();
    repo.create_exchange_rate("GBP", "JPY", 190_000_000, "ecb", "2027-01-01")
        .unwrap();
    // Legacy rows seeded directly, bypassing create validation.
    for (id, from, to, rate, date) in [
        // Non-padded August date: sorts after the December rate.
        ("legacy-nonpadded", "USD", "EUR", 500_000_i64, "2026-8-1"),
        // Garbage date: sorts after every digit-led date.
        ("legacy-garbage-date", "USD", "EUR", 400_000, "not-a-date"),
        // Slash-separated date: month/day substrings look canonical,
        // but '/' sorts after '-', so it shadows its padded twin.
        ("legacy-slash-date", "USD", "EUR", 300_000, "2026/12/01"),
        // Same-currency pair at a non-identity rate.
        (
            "legacy-same-currency",
            "USD",
            "USD",
            2_000_000,
            "2026-12-15",
        ),
        // Month 13: sorts after December 2026, before January 2027.
        ("legacy-month-13", "EUR", "JPY", 999_000_000, "2026-13-01"),
        // Day 99: sorts after the real December rate.
        ("legacy-day-99", "EUR", "JPY", 888_000_000, "2026-12-99"),
        // Non-padded June date ahead of the valid future rate.
        (
            "legacy-nonpadded-future",
            "GBP",
            "JPY",
            100_000_000,
            "2026-6-1",
        ),
    ] {
        conn.execute(
            "INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
             VALUES (?1, ?2, ?3, ?4, 'legacy', ?5)",
            rusqlite::params![id, from, to, rate, date],
        )
        .unwrap();
    }

    // get_latest: the December rate is current, not the stale
    // non-padded or garbage-dated rows that sort after it.
    let got = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-12-15")
        .unwrap()
        .expect("valid December rate must still be selected");
    assert_eq!(
        (got.effective_date.as_str(), got.rate_millionths),
        ("2026-12-01", 920_000),
        "non-canonical stored dates must not shadow the valid rate"
    );
    // A same-currency pair has no usable rate: identity is the
    // caller's, never a stored doubling rate.
    assert!(
        repo.get_latest_exchange_rate("USD", "USD", "2026-12-15")
            .unwrap()
            .is_none(),
        "same-currency stored rate must read as absent"
    );
    // Month-13 must not become the current EUR->JPY rate in 2027.
    let got = repo
        .get_latest_exchange_rate("EUR", "JPY", "2027-06-01")
        .unwrap()
        .expect("valid December rate must still be selected");
    assert_eq!(got.rate_millionths, 160_000_000);
    // Forward fallback skips the non-padded legacy row and lands on
    // the valid future rate.
    let fwd = repo
        .get_latest_exchange_rate("GBP", "JPY", "2026-06-15")
        .unwrap()
        .expect("valid future rate must be selected");
    assert_eq!(
        (fwd.effective_date.as_str(), fwd.rate_millionths),
        ("2027-01-01", 190_000_000),
        "forward fallback must skip the non-canonical stored date"
    );

    // Twin agreement: no list path surfaces a same-currency row or a
    // non-canonical date, and list_latest still reports each pair's
    // newest usable rate.
    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
        repo.list_exchange_rates_for_pair("USD", "EUR").unwrap(),
    ] {
        assert!(
            rows.iter().all(|r| r.from_currency != r.to_currency
                && r.effective_date.len() == 10
                && r.effective_date.as_bytes()[4] == b'-'
                && r.effective_date.as_bytes()[7] == b'-'),
            "list paths must never return an unusable stored rate: {rows:?}"
        );
    }
    let latest = repo.list_latest_exchange_rates().unwrap();
    let eur = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "EUR")
        .expect("USD->EUR pair must remain listed via its valid rate");
    assert_eq!(eur.rate_millionths, 920_000);
    assert!(
        !latest.iter().any(|r| r.from_currency == r.to_currency),
        "same-currency pair must not appear in latest rates"
    );
    assert_eq!(
        repo.list_exchange_rates_for_pair("USD", "USD")
            .unwrap()
            .len(),
        0,
        "pair listing must treat the same-currency row as absent"
    );
}

#[test]
fn legacy_type_corrupt_and_noncanonical_code_rates_are_never_returned_as_usable() {
    // The usable-row predicate compared values, not storage types:
    // `rate_millionths > 0` is TRUE for a REAL 1.5, for TEXT 'abc'
    // and for a BLOB (SQLite type ordering puts TEXT/BLOB above
    // INTEGER), so a legacy/foreign writer's type-corrupt row passed
    // the filter and then failed projection as an i64 -- one such
    // row turned every read path (get_latest, both lists, the pair
    // listing) into a Db error instead of falling back to the
    // newest valid rate, taking checkout conversion down with it.
    // The same class: a BLOB `source` fails String projection, and
    // the same-currency guard compared raw strings, so a stored
    // 'usd' -> 'USD' doubling row (and a space-padded ' USD ' row
    // no pair lookup can ever match) surfaced on the list paths
    // while get_latest could not see it -- twins disagreeing on
    // which rates exist. Unusable stored rows read as absent.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();
    repo.create_exchange_rate("GBP", "JPY", 190_000_000, "ecb", "2026-01-01")
        .unwrap();
    // Legacy rows seeded directly, bypassing create validation. FK
    // enforcement is per-connection and off by default in SQLite, so
    // a foreign writer can leave non-canonical codes behind despite
    // the REFERENCES clause.
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-real-rate', 'USD', 'EUR', 1.5, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-text-rate', 'USD', 'EUR', 'abc', 'legacy', '2026-03-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-blob-rate', 'EUR', 'JPY', x'0001', 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-lowercase-same', 'usd', 'USD', 2000000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-padded-code', ' USD ', 'EUR', 500000, 'legacy', '2026-04-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-blob-source', 'GBP', 'JPY', 1, x'6c6567616379', '2026-02-01');",
    )
    .unwrap();

    // get_latest falls back to the valid rate instead of erroring
    // on the newest type-corrupt row.
    let got = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-12-15")
        .unwrap()
        .expect("valid January rate must still be selected");
    assert_eq!(
        (got.effective_date.as_str(), got.rate_millionths),
        ("2026-01-01", 920_000),
        "type-corrupt stored rates must not shadow or break the valid rate"
    );
    // A pair whose only row has a BLOB rate has no usable rate.
    assert!(
        repo.get_latest_exchange_rate("EUR", "JPY", "2026-12-15")
            .unwrap()
            .is_none(),
        "blob-rate-only pair must read as absent"
    );
    // A BLOB source must not break projection of the pair either.
    let got = repo
        .get_latest_exchange_rate("GBP", "JPY", "2026-12-15")
        .unwrap()
        .expect("valid January rate must still be selected");
    assert_eq!(got.rate_millionths, 190_000_000);

    // Twin agreement: no list path errors, surfaces a non-canonical
    // code, or reports the lowercase same-currency doubling row.
    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
        repo.list_exchange_rates_for_pair("USD", "EUR").unwrap(),
    ] {
        assert!(
            rows.iter().all(|r| r.rate_millionths > 0
                && r.from_currency == r.from_currency.trim().to_ascii_uppercase()
                && r.to_currency == r.to_currency.trim().to_ascii_uppercase()
                && r.from_currency != r.to_currency),
            "list paths must never return an unusable stored rate: {rows:?}"
        );
    }
    let latest = repo.list_latest_exchange_rates().unwrap();
    let eur = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "EUR")
        .expect("USD->EUR pair must remain listed via its valid rate");
    assert_eq!(eur.rate_millionths, 920_000);
    assert!(
        !latest
            .iter()
            .any(|r| r.from_currency == "EUR" && r.to_currency == "JPY"),
        "blob-rate-only pair must not appear in latest rates"
    );
}

#[test]
fn legacy_corrupt_currency_rows_are_never_listed_as_usable() {
    // Twin of the usable_stored_rate rule for the currencies table:
    // minor_exponent scales every amount in that currency, so a
    // legacy/foreign row with a negative, oversized, or type-corrupt
    // exponent must read as absent -- never mis-scale money, and
    // never turn the whole list into a Db projection error that
    // hides the valid currencies beside it. ISO-4217 exponents run
    // 0..=3 (foundation::money::Currency::minor_unit_exponent).
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "KWD", "414", "Kuwaiti Dinar", 3, "KD");
    conn.execute_batch(
        "INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZA', '901', 'Negative exponent', -1, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZB', '902', 'Oversized exponent', 9, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZC', '903', 'Text exponent', 'two', 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZD', '904', 'Real exponent', 2.5, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('usd', '905', 'Lowercase twin', 2, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZ', '906', 'Short code', 2, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZE', '907', x'6c6567616379', 2, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZF', '908', 'Blob symbol', 2, x'6c6567616379');",
    )
    .unwrap();

    let repo = CurrencyRepository::new(&conn);
    let listed = repo
        .list_currencies()
        .expect("one corrupt currency row must not break the whole list");
    let codes: Vec<(&str, u32)> = listed
        .iter()
        .map(|c| (c.code.as_str(), c.minor_exponent))
        .collect();
    assert_eq!(
        codes,
        [("EUR", 2), ("KWD", 3), ("USD", 2)],
        "only canonical currencies with a real ISO exponent may be listed"
    );
}

#[test]
fn rate_write_doors_refuse_a_currency_list_currencies_deems_unusable() {
    // Invariant: the write doors and the currency list must agree on
    // what a usable currency is. list_currencies hides a stored row
    // whose minor_exponent is outside 0..=3 or type-corrupt, because
    // that exponent scales every amount in the currency -- but the
    // membership check behind create/upsert counted ANY row, so a
    // rate could be persisted for a currency no picker can offer and
    // whose exponent would mis-scale a conversion by orders of
    // magnitude. Refuse it naming the field, like an unknown code.
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    seed_currency(&conn, "KWD", "414", "Kuwaiti Dinar", 3, "KD");
    conn.execute_batch(
        "INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZB', '902', 'Oversized exponent', 9, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZC', '903', 'Text exponent', 'two', 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZE', '907', x'6c6567616379', 2, 'Z');",
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);

    let err = repo
        .create_exchange_rate("USD", "ZZB", 920_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "to_currency",
                ..
            }
        ),
        "create into an exponent-9 currency must refuse naming to_currency, got {err:?}"
    );
    let err = repo
        .upsert_exchange_rate("ZZC", "USD", 920_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "from_currency",
                ..
            }
        ),
        "upsert from a text-exponent currency must refuse naming from_currency, got {err:?}"
    );
    let err = repo
        .create_exchange_rate("ZZE", "USD", 920_000, "manual", "2026-01-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "from_currency",
                ..
            }
        ),
        "create from a blob-name currency must refuse naming from_currency, got {err:?}"
    );
    assert!(
        repo.list_exchange_rates().unwrap().is_empty(),
        "refused rates store nothing"
    );

    // Boundary exponents stay usable: 0 (JPY) and 3 (KWD) are real
    // ISO-4217 exponents, so both doors must still accept them.
    repo.create_exchange_rate("USD", "JPY", 149_500_000, "ecb", "2026-01-01")
        .unwrap();
    repo.upsert_exchange_rate("USD", "KWD", 310_000, "ecb", "2026-01-01")
        .unwrap();
    assert_eq!(repo.list_exchange_rates().unwrap().len(), 2);
}

#[test]
fn legacy_malformed_code_stored_rates_are_never_returned_as_usable() {
    // The usable-row predicate checked that stored codes are
    // canonical (trimmed, uppercased) but never that they are
    // currency codes at all: a legacy/foreign row denominated in
    // 'ZZ', 'USDD', 'U1D', or '' passed every read path, while
    // usable_stored_currency requires '[A-Z][A-Z][A-Z]' and the
    // write doors refuse to create such a rate. The list paths
    // therefore offered conversions in currencies that do not
    // exist -- list_latest presented each bogus pair as a current
    // rate -- and a pair lookup for the bogus code returned it.
    // Unusable stored rows read as absent, like the non-positive,
    // same-currency, and type-corrupt rows above.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();
    repo.create_exchange_rate("GBP", "JPY", 190_000_000, "ecb", "2026-01-01")
        .unwrap();
    // Legacy rows seeded directly, bypassing create validation. FK
    // enforcement is per-connection and off by default in SQLite, so
    // a foreign writer can leave malformed codes behind despite
    // the REFERENCES clause.
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-short-code', 'ZZ', 'EUR', 500000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-long-code', 'USDD', 'EUR', 500000, 'legacy', '2026-03-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-digit-code', 'U1D', 'EUR', 500000, 'legacy', '2026-04-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-empty-code', '', 'EUR', 500000, 'legacy', '2026-05-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-short-to', 'USD', 'EU', 500000, 'legacy', '2026-02-01');",
    )
    .unwrap();

    // A pair lookup for a malformed code has no usable rate.
    for (from, to) in [
        ("ZZ", "EUR"),
        ("USDD", "EUR"),
        ("U1D", "EUR"),
        ("USD", "EU"),
    ] {
        assert!(
            repo.get_latest_exchange_rate(from, to, "2026-12-15")
                .unwrap()
                .is_none(),
            "malformed-code pair {from}->{to} must read as absent"
        );
        assert!(
            repo.list_exchange_rates_for_pair(from, to)
                .unwrap()
                .is_empty(),
            "pair listing must treat the malformed-code row {from}->{to} as absent"
        );
    }

    // Twin agreement: no list path surfaces a malformed code, and
    // list_latest reports exactly the two real pairs' current rates.
    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
    ] {
        assert!(
            rows.iter()
                .all(|r| [r.from_currency.as_str(), r.to_currency.as_str()]
                    .iter()
                    .all(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))),
            "list paths must never return a malformed-code rate: {rows:?}"
        );
        assert_eq!(rows.len(), 2, "only the two valid rates may be listed");
    }
    let got = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-12-15")
        .unwrap()
        .expect("valid rate must still be selected");
    assert_eq!(got.rate_millionths, 920_000);
}

#[test]
fn legacy_rates_denominated_in_unusable_or_absent_currencies_are_never_returned() {
    // Invariant: the read paths, the currency list, and the write
    // doors must agree on what a usable currency is. The write
    // doors refuse a rate denominated in a stored currency row
    // list_currencies hides (exponent outside 0..=3, type-corrupt
    // fields) or in no currency row at all, because that exponent
    // scales every converted amount. But usable_stored_rate only
    // checked the code SHAPE, so a legacy/foreign rate row already
    // denominated in such a currency was still offered by every
    // read path as a current conversion -- in a currency whose
    // exponent would mis-scale the money, or that does not exist.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "GBP", "826", "Pound", 2, "\u{a3}");
    conn.execute_batch(
        "INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZB', '902', 'Oversized exponent', 9, 'Z');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('ZZE', '907', x'6c6567616379', 2, 'Z');",
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();
    repo.create_exchange_rate("EUR", "GBP", 850_000, "ecb", "2026-01-01")
        .unwrap();
    // Legacy rows seeded directly, bypassing create validation
    // (FK enforcement is per-connection and off by default).
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-to-oversized-exp', 'USD', 'ZZB', 500000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-from-oversized-exp', 'ZZB', 'EUR', 500000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-to-blob-name', 'USD', 'ZZE', 500000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-to-absent', 'USD', 'QQQ', 500000, 'legacy', '2026-02-01');",
    )
    .unwrap();

    for (from, to) in [
        ("USD", "ZZB"),
        ("ZZB", "EUR"),
        ("USD", "ZZE"),
        ("USD", "QQQ"),
    ] {
        assert!(
            repo.get_latest_exchange_rate(from, to, "2026-12-15")
                .unwrap()
                .is_none(),
            "rate denominated in an unusable/absent currency {from}->{to} must read as absent"
        );
        assert!(
            repo.list_exchange_rates_for_pair(from, to)
                .unwrap()
                .is_empty(),
            "pair listing must treat {from}->{to} as absent"
        );
    }

    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
    ] {
        assert_eq!(
            rows.len(),
            2,
            "only rates denominated in usable currencies may be listed: {rows:?}"
        );
        assert!(
            rows.iter().all(|r| {
                !["ZZB", "ZZE", "QQQ"].contains(&r.from_currency.as_str())
                    && !["ZZB", "ZZE", "QQQ"].contains(&r.to_currency.as_str())
            }),
            "list paths must never return an unusable-denominated rate: {rows:?}"
        );
    }
    let got = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-12-15")
        .unwrap()
        .expect("valid rate must still be selected");
    assert_eq!(got.rate_millionths, 920_000);
}

#[test]
fn legacy_wrong_exponent_currency_rows_are_never_usable() {
    // Invariant: a stored currency is usable only at the exponent
    // every converter derives from its code
    // (foundation::money::Currency::minor_unit_exponent, mirrored by
    // the UI's minorUnitExponent): 0 for IDR/JPY/KRW/VND/CLP/ISK/HUF,
    // 3 for KWD/OMR/BHD/JOD/TND, 2 otherwise. The usable predicate
    // only checked the exponent was an integer in 0..=3, so a legacy
    // row storing IDR at 2, KRW at 3, OMR at 2, or GBP at 0 was
    // listed as usable and could denominate rates -- while every
    // converter scales those codes at 0, 0, 3, and 2, so any amount
    // read through the listed exponent is mis-scaled by 10x-1000x.
    let conn = fresh();
    conn.execute("DELETE FROM currencies", []).unwrap();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    seed_currency(&conn, "KWD", "414", "Kuwaiti Dinar", 3, "KD");
    conn.execute_batch(
        "INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('IDR', '360', 'Indonesian Rupiah', 2, 'Rp');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('KRW', '410', 'South Korean Won', 3, 'W');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('OMR', '512', 'Omani Rial', 2, 'OMR');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('GBP', '826', 'Pound', 0, 'P');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('CHF', '756', 'Swiss Franc', 1, 'Fr');
         INSERT INTO currencies (code, numeric_code, name, minor_exponent, symbol)
         VALUES ('AUD', '036', 'Australian Dollar', 3, 'A$');",
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);
    repo.create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();
    // Legacy rates denominated in wrong-exponent currencies, seeded
    // directly (FK enforcement is per-connection and off by default).
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-to-idr-exp2', 'USD', 'IDR', 16250000000, 'legacy', '2026-02-01');
         INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('legacy-from-gbp-exp0', 'GBP', 'USD', 1270000, 'legacy', '2026-02-01');",
    )
    .unwrap();

    // The list offers only currencies at their canonical exponent.
    let currencies = repo.list_currencies().unwrap();
    let listed: Vec<(&str, u32)> = currencies
        .iter()
        .map(|c| (c.code.as_str(), c.minor_exponent))
        .collect();
    assert_eq!(
        listed,
        [("EUR", 2), ("JPY", 0), ("KWD", 3), ("USD", 2)],
        "wrong-exponent currencies must read as absent"
    );

    // Write doors refuse to denominate a rate in one, naming the field.
    let err = repo
        .create_exchange_rate("USD", "IDR", 16_250_000_000, "manual", "2026-03-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "to_currency",
                ..
            }
        ),
        "create into a wrong-exponent currency must refuse naming to_currency, got {err:?}"
    );
    let err = repo
        .upsert_exchange_rate("GBP", "USD", 1_270_000, "manual", "2026-03-01")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CurrencyError::Validation {
                field: "from_currency",
                ..
            }
        ),
        "upsert from a wrong-exponent currency must refuse naming from_currency, got {err:?}"
    );

    // Read doors never return a rate denominated in one.
    for (from, to) in [("USD", "IDR"), ("GBP", "USD")] {
        assert!(
            repo.get_latest_exchange_rate(from, to, "2026-12-15")
                .unwrap()
                .is_none(),
            "rate denominated in a wrong-exponent currency {from}->{to} must read as absent"
        );
        assert!(
            repo.list_exchange_rates_for_pair(from, to)
                .unwrap()
                .is_empty(),
            "pair listing must treat {from}->{to} as absent"
        );
    }
    for rows in [
        repo.list_exchange_rates().unwrap(),
        repo.list_latest_exchange_rates().unwrap(),
    ] {
        assert_eq!(
            rows.len(),
            1,
            "only the canonically denominated rate may be listed: {rows:?}"
        );
        assert_eq!(rows[0].rate_millionths, 920_000);
    }
}

#[test]
fn currency_format_setters_refuse_out_of_vocabulary_values_and_keep_previous() {
    // The getters promise a closed vocabulary ("symbol"/"code",
    // "prefix"/"suffix", "dot"/"comma",
    // "comma"/"dot"/"space"/"none"), and downstream parsers match it
    // exactly: the receipt grouping parser treats anything
    // unrecognised as no grouping, so a stored garbage thousands
    // separator silently ungroups large receipt amounts instead of
    // being refused at the write. Like set_default_currency, the
    // setters must refuse a value outside the vocabulary naming the
    // field and leave the previous value untouched; a padded or
    // upper-case spelling of a real value canonicalises instead of
    // storing a spelling no exact-match reader recognises.
    let conn = fresh();
    let repo = CurrencyRepository::new(&conn);
    repo.set_currency_format("code").unwrap();
    repo.set_currency_symbol_position("suffix").unwrap();
    repo.set_currency_decimal_separator("comma").unwrap();
    repo.set_currency_thousands_separator("dot").unwrap();

    for bad in ["", "  ", "banana", "codes"] {
        let err = repo.set_currency_format(bad).unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "currency_format",
                    ..
                }
            ),
            "format {bad:?} must refuse naming currency_format, got {err:?}"
        );
        assert_eq!(repo.get_currency_format().unwrap(), "code");
    }
    for bad in ["", "before", "prefixes"] {
        let err = repo.set_currency_symbol_position(bad).unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "currency_symbol_position",
                    ..
                }
            ),
            "position {bad:?} must refuse naming the field, got {err:?}"
        );
        assert_eq!(repo.get_currency_symbol_position().unwrap(), "suffix");
    }
    // "none" is a thousands-separator value, not a decimal one: the
    // vocabularies differ per setting and must not be shared.
    for bad in ["", "none", "space", "period"] {
        let err = repo.set_currency_decimal_separator(bad).unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "currency_decimal_separator",
                    ..
                }
            ),
            "decimal separator {bad:?} must refuse naming the field, got {err:?}"
        );
        assert_eq!(repo.get_currency_decimal_separator().unwrap(), "comma");
    }
    for bad in ["", "underscore", "dots"] {
        let err = repo.set_currency_thousands_separator(bad).unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "currency_thousands_separator",
                    ..
                }
            ),
            "thousands separator {bad:?} must refuse naming the field, got {err:?}"
        );
        assert_eq!(repo.get_currency_thousands_separator().unwrap(), "dot");
    }

    // Every documented value still round-trips, and a padded
    // upper-case spelling stores the canonical form readers match.
    repo.set_currency_format(" SYMBOL ").unwrap();
    assert_eq!(repo.get_currency_format().unwrap(), "symbol");
    repo.set_currency_symbol_position("Prefix").unwrap();
    assert_eq!(repo.get_currency_symbol_position().unwrap(), "prefix");
    repo.set_currency_decimal_separator("DOT").unwrap();
    assert_eq!(repo.get_currency_decimal_separator().unwrap(), "dot");
    repo.set_currency_thousands_separator(" none ").unwrap();
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "none");
    repo.set_currency_thousands_separator("space").unwrap();
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "space");
}

#[test]
fn currency_format_getters_refuse_legacy_noncanonical_stored_values() {
    // Twin drift: this door used to canonicalise a legacy padded or
    // upper-case stored spelling on read, but the platform typed
    // getters beneath it now refuse any stored value outside the
    // exact vocabulary, naming the key -- so the canonicalisation
    // could never run and this pin went red at the platform setter.
    // The refusal is the live semantics and it is fail-closed: a
    // stored "COMMA" decimal separator handed to exact-match readers
    // matches neither "dot" nor "comma" and amounts render with the
    // wrong separator (a 1000x misread in comma-decimal locales), so
    // the read must refuse naming the key rather than guess, and
    // re-saving through this repository's setters -- which still
    // canonicalise a padded spelling -- repairs the row.
    let conn = fresh();
    // Plant the legacy rows directly: every current write door
    // refuses or canonicalises these spellings, so only a
    // pre-validation or foreign writer can leave them behind.
    for (key, stored) in [
        ("currency.format", " CODE "),
        ("currency.symbol_position", "Suffix"),
        ("currency.decimal_separator", "COMMA"),
        ("currency.thousands_separator", " Dot "),
    ] {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![key, stored],
        )
        .unwrap();
    }
    let repo = CurrencyRepository::new(&conn);
    for (key, result) in [
        ("currency.format", repo.get_currency_format()),
        (
            "currency.symbol_position",
            repo.get_currency_symbol_position(),
        ),
        (
            "currency.decimal_separator",
            repo.get_currency_decimal_separator(),
        ),
        (
            "currency.thousands_separator",
            repo.get_currency_thousands_separator(),
        ),
    ] {
        let err = result.unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Platform(platform_core::PlatformError::Validation {
                    field,
                    ..
                }) if field == key
            ),
            "legacy stored {key} must refuse naming the key, got {err:?}"
        );
    }

    // An out-of-vocabulary stored value refuses the same way instead
    // of silently reading as the default.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.decimal_separator', 'banana')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    assert!(matches!(
        repo.get_currency_decimal_separator().unwrap_err(),
        CurrencyError::Platform(platform_core::PlatformError::Validation {
            field: "currency.decimal_separator",
            ..
        })
    ));

    // Re-saving through the setters repairs every row: a padded or
    // upper-case spelling of a real value canonicalises at the write,
    // and the getters then hand back the exact vocabulary.
    repo.set_currency_format(" CODE ").unwrap();
    repo.set_currency_symbol_position("Suffix").unwrap();
    repo.set_currency_decimal_separator("COMMA").unwrap();
    repo.set_currency_thousands_separator(" Dot ").unwrap();
    assert_eq!(repo.get_currency_format().unwrap(), "code");
    assert_eq!(repo.get_currency_symbol_position().unwrap(), "suffix");
    assert_eq!(repo.get_currency_decimal_separator().unwrap(), "comma");
    assert_eq!(repo.get_currency_thousands_separator().unwrap(), "dot");

    // Bogus stored values refuse the same way on every getter, and
    // "none" is a thousands-separator value, not a decimal one: the
    // per-setting vocabularies must not be shared on the read side
    // either, or a stored decimal " NONE " would read as a value no
    // decimal reader recognises.
    for (key, stored) in [
        ("currency.format", "banana"),
        ("currency.decimal_separator", "banana"),
    ] {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![key, stored],
        )
        .unwrap();
        let result = if key == "currency.format" {
            repo.get_currency_format()
        } else {
            repo.get_currency_decimal_separator()
        };
        let err = result.unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Platform(platform_core::PlatformError::Validation {
                    field,
                    ..
                }) if field == key
            ),
            "bogus stored {key} must refuse naming the key, got {err:?}"
        );
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.decimal_separator', ' NONE ')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    assert!(
        repo.get_currency_decimal_separator().is_err(),
        "stored decimal \" NONE \" must refuse, not canonicalise"
    );
}

#[test]
fn list_latest_exchange_rates_duplicate_id_twins_do_not_leak() {
    // CUR-11 promises one row per pair: the newest usable rate. The
    // selection matched the winning row by `id`, so in a table
    // rebuilt without the PRIMARY KEY (legacy/foreign writer) every
    // row sharing the winner's id also matched -- an older usable
    // rate and even a corrupt negative-rate twin were offered beside
    // the current rate, and a first-match consumer could convert at
    // the stale or negative rate. Row identity, not the id string,
    // must decide which single row is the pair's latest.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    conn.execute_batch(
        "CREATE TABLE exchange_rates_rebuilt (
             id TEXT, from_currency TEXT, to_currency TEXT,
             source TEXT, effective_date TEXT, created_at TEXT,
             rate_millionths INTEGER
         );
         INSERT INTO exchange_rates_rebuilt
             (id, from_currency, to_currency, source, effective_date, created_at, rate_millionths)
         VALUES
             ('dup-id', 'USD', 'EUR', 'manual', '2026-01-01', '2026-01-01T00:00:00Z', 900000),
             ('dup-id', 'USD', 'EUR', 'manual', '2026-02-01', '2026-02-01T00:00:00Z', 920000),
             ('dup-id', 'USD', 'EUR', 'manual', '2026-03-01', '2026-03-01T00:00:00Z', -5);
         DROP TABLE exchange_rates;
         ALTER TABLE exchange_rates_rebuilt RENAME TO exchange_rates;",
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);
    let rows = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "exactly one latest row per pair, duplicate-id twins excluded: {rows:?}"
    );
    assert_eq!(rows[0].rate_millionths, 920_000);
    assert_eq!(rows[0].effective_date, "2026-02-01");
}

#[test]
fn exchange_rate_doors_agree_on_tied_latest_row() {
    // Twin of the duplicate-id fix in list_latest_exchange_rates:
    // that door breaks an (effective_date, created_at) tie by
    // rowid DESC (last writer wins, mirroring upsert-replace), but
    // get_latest_exchange_rate, the pair list, and the bounded
    // list ordered only by (effective_date, created_at). In a
    // table rebuilt without UNIQUE(from, to, effective_date)
    // (legacy/foreign writer) two usable rows can share that
    // pair of keys with different rates; SQLite then returns
    // them in scan (rowid) order, so a first-match checkout
    // consumer converts at the earlier 0.90 while the dashboard
    // latest list shows 0.92 -- same pair, same instant, two
    // money answers. Every door must name the same winner.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    conn.execute_batch(
        "CREATE TABLE exchange_rates_rebuilt (
             id TEXT, from_currency TEXT, to_currency TEXT,
             source TEXT, effective_date TEXT, created_at TEXT,
             rate_millionths INTEGER
         );
         INSERT INTO exchange_rates_rebuilt
             (id, from_currency, to_currency, source, effective_date, created_at, rate_millionths)
         VALUES
             ('earlier', 'USD', 'EUR', 'manual', '2026-02-01', '2026-02-01T00:00:00Z', 900000),
             ('later', 'USD', 'EUR', 'manual', '2026-02-01', '2026-02-01T00:00:00Z', 920000);
         DROP TABLE exchange_rates;
         ALTER TABLE exchange_rates_rebuilt RENAME TO exchange_rates;",
    )
    .unwrap();
    let repo = CurrencyRepository::new(&conn);
    let latest = repo.list_latest_exchange_rates().unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].id, "later");
    let on_or_before = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-02-02")
        .unwrap()
        .unwrap();
    assert_eq!(
        on_or_before.id, "later",
        "get_latest must agree with list_latest"
    );
    assert_eq!(on_or_before.rate_millionths, 920_000);
    // Forward-looking fallback: earliest effective date, but among
    // rows tied on that date the last writer is still the winner.
    let forward = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(forward.id, "later", "forward fallback must agree on ties");
    let pair = repo.list_exchange_rates_for_pair("USD", "EUR").unwrap();
    assert_eq!(
        pair[0].id, "later",
        "pair list first row must be the winner"
    );
    let bounded = repo.list_exchange_rates().unwrap();
    assert_eq!(
        bounded[0].id, "later",
        "bounded list first row must be the winner"
    );
}

#[test]
fn garbage_magnitude_rates_are_refused_and_never_returned_as_usable() {
    // Rate-sync refuses magnitudes at or above 1e10 outright: such a
    // value "must never reach the repository" because it persists a
    // garbage rate (platform/startup/src/rate_sync.rs rate_to_millionths,
    // scaled bound 1e16 millionths). The repository write doors only
    // checked `> 0`, so the manual/API doors accepted i64::MAX
    // millionths (a ~9.2e12 rate, past the JS safe-integer range the
    // IPC DTO crosses) and every read door offered it as the current
    // conversion. The bound belongs at this layer, on both write
    // twins and on stored rows, falling back to the newest usable
    // rate instead of converting at garbage magnitude.
    let conn = fresh();
    seed_currency(&conn, "USD", "840", "US Dollar", 2, "$");
    seed_currency(&conn, "EUR", "978", "Euro", 2, "\u{20ac}");
    seed_currency(&conn, "JPY", "392", "Japanese Yen", 0, "\u{a5}");
    let repo = CurrencyRepository::new(&conn);
    let legit = repo
        .create_exchange_rate("USD", "EUR", 920_000, "ecb", "2026-01-01")
        .unwrap();
    for huge in [10_000_000_000_000_000_i64, i64::MAX] {
        let err = repo
            .create_exchange_rate("USD", "EUR", huge, "manual", "2026-02-01")
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "rate_millionths",
                    ..
                }
            ),
            "create must refuse {huge} naming rate_millionths, got {err:?}"
        );
        let err = repo
            .upsert_exchange_rate("USD", "EUR", huge, "manual", "2026-01-01")
            .unwrap_err();
        assert!(
            matches!(
                err,
                CurrencyError::Validation {
                    field: "rate_millionths",
                    ..
                }
            ),
            "upsert must refuse {huge} naming rate_millionths, got {err:?}"
        );
    }
    // The refused upserts must not replace the legit row.
    let kept = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-03-01")
        .unwrap()
        .unwrap();
    assert_eq!(kept.id, legit.id);
    assert_eq!(kept.rate_millionths, 920_000);
    // A stored garbage-magnitude row (legacy/foreign writer) reads as
    // absent on every door, never shadowing the legit rate.
    conn.execute(
        "INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date)
         VALUES ('stored-huge', 'USD', 'EUR', ?1, 'manual', '2026-02-01')",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    let found = repo
        .get_latest_exchange_rate("USD", "EUR", "2026-03-01")
        .unwrap()
        .unwrap();
    assert_eq!(found.id, legit.id, "stored huge rate must not shadow");
    assert_eq!(repo.list_latest_exchange_rates().unwrap().len(), 1);
    assert_eq!(
        repo.list_exchange_rates_for_pair("USD", "EUR")
            .unwrap()
            .len(),
        1
    );
    // Just inside the rate-sync bound still stores verbatim: the cap
    // refuses garbage magnitude, not merely large legitimate rates.
    let boundary = repo
        .create_exchange_rate("USD", "JPY", 9_999_999_999_999_999, "manual", "2026-01-01")
        .unwrap();
    assert_eq!(boundary.rate_millionths, 9_999_999_999_999_999);
}

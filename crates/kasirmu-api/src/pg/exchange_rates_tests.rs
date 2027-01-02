use super::*;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions (same idiom as `pg_tests`).
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Twin of the modules-currency legacy-rate fix (89ff9e510): write
/// paths refuse `rate_millionths <= 0`, but the PG schema column is
/// `BIGINT NOT NULL DEFAULT 0` with no CHECK, so a legacy/foreign
/// writer can leave a zero or negative row behind. Every PG read
/// path must treat such a row as absent -- never hand a converter a
/// zero rate (money converts to nothing) or a negative one, and
/// never let a newer zero shadow the pair's valid rate.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_legacy_non_positive_rates_are_never_returned() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_exchlegacy").await
    else {
        eprintln!("pg_legacy_non_positive_rates skipped: no throwaway DB ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // A valid USD->IDR rate, then legacy rows seeded directly,
    // bypassing create validation: a zero newer than the valid rate,
    // and a reverse pair whose only row is negative.
    let valid = create_exchange_rate_pg(&pool, "USD", "IDR", 16_000_000, "pgtest", "2026-01-01")
        .await
        .expect("create valid rate");
    {
        let client = pool.get().await.expect("pool client");
        for (id, from, to, rate, date) in [
            ("legacy-zero", "USD", "IDR", 0_i64, "2026-02-01"),
            ("legacy-negative", "IDR", "USD", -500_000, "2026-01-15"),
        ] {
            client
                .execute(
                    "INSERT INTO exchange_rates \
                     (id, from_currency, to_currency, rate_millionths, source, effective_date, created_at) \
                     VALUES ($1, $2, $3, $4, 'legacy', $5, '2026-02-01T00:00:00.000Z')",
                    &[&id, &from, &to, &rate, &date],
                )
                .await
                .expect("seed legacy row");
        }
    }

    // Full history: no non-positive row surfaces, the valid row does.
    let history = list_exchange_rates_pg(&pool).await.expect("history");
    assert!(
        history.iter().all(|r| r.rate_millionths > 0),
        "history must never return a non-positive rate: {history:?}"
    );
    assert!(
        history.iter().any(|r| r.id == valid.id),
        "valid rate must remain in history: {history:?}"
    );

    // Latest-per-pair: USD->IDR resolves to the valid rate (the newer
    // zero does not shadow it) and the negative-only pair is absent.
    let latest = list_latest_exchange_rates_pg(&pool).await.expect("latest");
    let usd_idr = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "IDR")
        .expect("USD->IDR pair must remain listed via its valid rate");
    assert_eq!(usd_idr.id, valid.id, "zero must not shadow the valid rate");
    assert!(
        !latest
            .iter()
            .any(|r| r.from_currency == "IDR" && r.to_currency == "USD"),
        "negative-only pair must not appear in latest rates: {latest:?}"
    );

    // Pair lookup agrees: valid rate for USD->IDR, NotFound for the
    // negative-only reverse pair.
    let got = get_latest_exchange_rate_pg(&pool, "USD", "IDR")
        .await
        .expect("pair lookup");
    assert_eq!(got.id, valid.id);
    assert_eq!(got.rate_millionths, 16_000_000);
    assert!(
        matches!(
            get_latest_exchange_rate_pg(&pool, "IDR", "USD").await,
            Err(PgError::NotFound)
        ),
        "negative-only pair must read as absent, not as a usable rate"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Twin of the modules-currency legacy-rate fix (02f6e08ed): write
/// paths refuse a same-currency pair and any effective date that is
/// not a real zero-padded `YYYY-MM-DD` date, but the PG schema has no
/// CHECK on either, so a legacy/foreign writer can leave such rows
/// behind. Every ordering here is lexicographic on the stored date
/// string, so a non-padded, month-13, or garbage date sorts after
/// the real current rate and shadows it as "latest" forever, and a
/// USD->USD row at 2.0 hands a converter a doubling rate where the
/// identity rate belongs. Such rows must read as absent on every PG
/// read path, falling back to the newest usable rate. The
/// same-currency check is case-insensitive: a legacy lowercase
/// currency row (`usd` seeded as its own code) must not smuggle a
/// same-currency pair past the filter into list results a converter
/// normalises.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_legacy_same_currency_and_noncanonical_date_rates_are_never_returned() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_exchsamecur").await
    else {
        eprintln!("pg_legacy_same_currency skipped: no throwaway DB ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // Only USD/IDR are seeded by the schema; add the other codes
    // this test uses, including the legacy lowercase one.
    {
        let client = pool.get().await.expect("pool client");
        for (code, numeric, name) in [
            ("EUR", "978", "Euro"),
            ("JPY", "392", "Japanese Yen"),
            ("usd", "840", "Legacy lowercase dollar"),
        ] {
            client
                .execute(
                    "INSERT INTO currencies (code, numeric_code, name) \
                     VALUES ($1, $2, $3) ON CONFLICT (code) DO NOTHING",
                    &[&code, &numeric, &name],
                )
                .await
                .expect("seed currency");
        }
    }

    // Valid rates, then legacy rows seeded directly, bypassing
    // create validation.
    let valid = create_exchange_rate_pg(&pool, "USD", "EUR", 920_000, "pgtest", "2026-12-01")
        .await
        .expect("create valid USD->EUR rate");
    let valid_eur_jpy =
        create_exchange_rate_pg(&pool, "EUR", "JPY", 160_000_000, "pgtest", "2026-12-01")
            .await
            .expect("create valid EUR->JPY rate");
    {
        let client = pool.get().await.expect("pool client");
        for (id, from, to, rate, date) in [
            // Non-padded August date: sorts after the December rate.
            ("legacy-nonpadded", "USD", "EUR", 500_000_i64, "2026-8-1"),
            // Garbage date: sorts after every digit-led date.
            ("legacy-garbage-date", "USD", "EUR", 400_000, "not-a-date"),
            // Slash-separated date: '/' sorts after '-'.
            ("legacy-slash-date", "USD", "EUR", 300_000, "2026/12/01"),
            // Same-currency pair at a non-identity rate.
            (
                "legacy-same-currency",
                "USD",
                "USD",
                2_000_000,
                "2026-12-15",
            ),
            // Case-variant same-currency pair.
            ("legacy-case-same", "usd", "USD", 3_000_000, "2026-12-15"),
            // Month 13: sorts after December 2026.
            ("legacy-month-13", "EUR", "JPY", 999_000_000, "2026-13-01"),
            // Day 99: sorts after the real December rate.
            ("legacy-day-99", "EUR", "JPY", 888_000_000, "2026-12-99"),
        ] {
            client
                .execute(
                    "INSERT INTO exchange_rates \
                     (id, from_currency, to_currency, rate_millionths, source, effective_date, created_at) \
                     VALUES ($1, $2, $3, $4, 'legacy', $5, '2026-12-15T00:00:00.000Z')",
                    &[&id, &from, &to, &rate, &date],
                )
                .await
                .expect("seed legacy row");
        }
    }

    // Full history: no same-currency or non-canonical-date row
    // surfaces; both valid rows do.
    let history = list_exchange_rates_pg(&pool).await.expect("history");
    assert!(
        history.iter().all(|r| {
            !r.from_currency.eq_ignore_ascii_case(&r.to_currency)
                && r.effective_date.len() == 10
                && r.effective_date.as_bytes()[4] == b'-'
                && r.effective_date.as_bytes()[7] == b'-'
        }),
        "history must never return an unusable stored rate: {history:?}"
    );
    assert!(history.iter().any(|r| r.id == valid.id));
    assert!(history.iter().any(|r| r.id == valid_eur_jpy.id));

    // Latest-per-pair: each pair resolves to its valid rate, and no
    // same-currency pair appears.
    let latest = list_latest_exchange_rates_pg(&pool).await.expect("latest");
    let usd_eur = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "EUR")
        .expect("USD->EUR pair must remain listed via its valid rate");
    assert_eq!(
        usd_eur.id, valid.id,
        "non-canonical stored dates must not shadow the valid rate"
    );
    let eur_jpy = latest
        .iter()
        .find(|r| r.from_currency == "EUR" && r.to_currency == "JPY")
        .expect("EUR->JPY pair must remain listed via its valid rate");
    assert_eq!(eur_jpy.id, valid_eur_jpy.id, "month-13/day-99 must not win");
    assert!(
        latest
            .iter()
            .all(|r| !r.from_currency.eq_ignore_ascii_case(&r.to_currency)),
        "same-currency pair must not appear in latest rates: {latest:?}"
    );

    // Pair lookup agrees: valid rate for USD->EUR and EUR->JPY,
    // NotFound for the same-currency pair.
    let got = get_latest_exchange_rate_pg(&pool, "USD", "EUR")
        .await
        .expect("pair lookup");
    assert_eq!(got.id, valid.id);
    assert_eq!(got.rate_millionths, 920_000);
    let got = get_latest_exchange_rate_pg(&pool, "EUR", "JPY")
        .await
        .expect("pair lookup");
    assert_eq!(got.id, valid_eur_jpy.id);
    assert!(
        matches!(
            get_latest_exchange_rate_pg(&pool, "USD", "USD").await,
            Err(PgError::NotFound)
        ),
        "same-currency stored rate must read as absent, not a doubling rate"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Twin of the modules-currency garbage-magnitude fix (9a8df0098):
/// rate-sync refuses a real rate at or above 1e10 (1e16 millionths)
/// before it reaches the local repository, and that repository now
/// refuses the same magnitude at its write doors and stored-row
/// predicate. The PG/REST door still checked only `> 0`, so a REST
/// create could persist up to `i64::MAX` millionths (a ~9.2e12 rate,
/// past the JS safe-integer range) and every PG read then offered it
/// as the current conversion.
#[test]
fn garbage_magnitude_rates_are_refused_by_the_pg_validator() {
    for huge in [10_000_000_000_000_000_i64, i64::MAX] {
        let err = validate_exchange_rate_request("USD", "IDR", huge, None).unwrap_err();
        assert!(
            matches!(&err, PgError::Validation(msg) if msg.contains("rate_millionths")),
            "validator must refuse {huge} naming rate_millionths, got {err:?}"
        );
    }
    // Just inside the rate-sync bound still validates: the cap
    // refuses garbage magnitude, not merely large legitimate rates.
    assert!(
        validate_exchange_rate_request("USD", "IDR", 9_999_999_999_999_999, None).is_ok(),
        "rate just below the ceiling must stay valid"
    );
}

#[test]
fn usable_stored_rate_predicate_excludes_garbage_magnitude() {
    // The stored-row predicate is the seam every PG read path shares;
    // pin the ceiling in both alias forms the read paths use.
    assert!(
        usable_stored_rate("").contains("rate_millionths < 10000000000000000"),
        "unaliased predicate must cap stored magnitude: {}",
        usable_stored_rate("")
    );
    assert!(
        usable_stored_rate("e2.").contains("e2.rate_millionths < 10000000000000000"),
        "aliased predicate must cap stored magnitude: {}",
        usable_stored_rate("e2.")
    );
}

/// Stored garbage-magnitude rows (legacy/foreign writer, or a REST
/// create from before the ceiling) must read as absent on every PG
/// read path, never shadowing the newest usable rate; and the create
/// door itself must refuse the magnitude even if a caller skipped
/// the request validator.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_garbage_magnitude_rates_are_refused_and_never_returned() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_exchhuge").await
    else {
        eprintln!("pg_garbage_magnitude_rates skipped: no throwaway DB ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let valid = create_exchange_rate_pg(&pool, "USD", "IDR", 16_000_000, "pgtest", "2026-01-01")
        .await
        .expect("create valid rate");

    // The create door refuses garbage magnitude directly.
    for huge in [10_000_000_000_000_000_i64, i64::MAX] {
        let err = create_exchange_rate_pg(&pool, "USD", "IDR", huge, "pgtest", "2026-02-01")
            .await
            .unwrap_err();
        assert!(
            matches!(&err, PgError::Validation(msg) if msg.contains("rate_millionths")),
            "create must refuse {huge} naming rate_millionths, got {err:?}"
        );
    }

    // A stored garbage-magnitude row newer than the valid rate, plus
    // a reverse pair whose only row is garbage magnitude.
    {
        let client = pool.get().await.expect("pool client");
        for (id, from, to, rate, date) in [
            ("stored-huge", "USD", "IDR", i64::MAX, "2026-02-01"),
            (
                "stored-huge-reverse",
                "IDR",
                "USD",
                10_000_000_000_000_000_i64,
                "2026-02-01",
            ),
        ] {
            client
                .execute(
                    "INSERT INTO exchange_rates \
                     (id, from_currency, to_currency, rate_millionths, source, effective_date, created_at) \
                     VALUES ($1, $2, $3, $4, 'legacy', $5, '2026-02-01T00:00:00.000Z')",
                    &[&id, &from, &to, &rate, &date],
                )
                .await
                .expect("seed stored huge row");
        }
    }

    let history = list_exchange_rates_pg(&pool).await.expect("history");
    assert!(
        history
            .iter()
            .all(|r| r.rate_millionths < 10_000_000_000_000_000),
        "history must never return a garbage-magnitude rate: {history:?}"
    );
    assert!(history.iter().any(|r| r.id == valid.id));

    let latest = list_latest_exchange_rates_pg(&pool).await.expect("latest");
    let usd_idr = latest
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "IDR")
        .expect("USD->IDR pair must remain listed via its valid rate");
    assert_eq!(usd_idr.id, valid.id, "stored huge rate must not shadow");
    assert!(
        !latest
            .iter()
            .any(|r| r.from_currency == "IDR" && r.to_currency == "USD"),
        "huge-only pair must not appear in latest rates: {latest:?}"
    );

    let got = get_latest_exchange_rate_pg(&pool, "USD", "IDR")
        .await
        .expect("pair lookup");
    assert_eq!(got.id, valid.id);
    assert_eq!(got.rate_millionths, 16_000_000);
    assert!(
        matches!(
            get_latest_exchange_rate_pg(&pool, "IDR", "USD").await,
            Err(PgError::NotFound)
        ),
        "huge-only pair must read as absent, not as a usable rate"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

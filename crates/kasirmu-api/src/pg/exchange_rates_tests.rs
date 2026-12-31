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

//! Tests for the settings read/write shapes on a throwaway database
//! (full PG_INIT schema), via the pg suite's harness. Ignored unless
//! pg-tests is on; a hard panic under that feature when no throwaway
//! database can be created, so an enabled run cannot skip-pass.

use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn throwaway_or_skip(
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let pool = crate::pg::tests::throwaway_test_pool(&url, prefix).await;
    if pool.is_none() {
        eprintln!("PG settings test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    pool
}

#[test]
fn scoped_setting_key_is_the_suffix_form() {
    assert_eq!(
        scoped_setting_key("smtp_config", "tenant-a"),
        "smtp_config:tenant-a"
    );
    assert_ne!(
        scoped_setting_key("smtp_config", "tenant-a"),
        scoped_setting_key("smtp_config", "tenant-b"),
        "tenants must not share a scoped key"
    );
}

/// Set/get round-trips, an overwrite replaces (one row, new value), an
/// absent key reads as None, and scoped keys isolate tenants from each
/// other and from the bare key.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_setting_round_trip_overwrite_and_scoped_isolation() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_settings_pg").await else {
        return;
    };
    assert_eq!(get_setting_pg(&pool, "absent-key").await.unwrap(), None);

    set_setting_pg(&pool, "store.name", "First").await.unwrap();
    assert_eq!(
        get_setting_pg(&pool, "store.name")
            .await
            .unwrap()
            .as_deref(),
        Some("First")
    );
    set_setting_pg(&pool, "store.name", "Second").await.unwrap();
    assert_eq!(
        get_setting_pg(&pool, "store.name")
            .await
            .unwrap()
            .as_deref(),
        Some("Second"),
        "overwrite must replace, not append or keep the first value"
    );
    {
        let client = pool.get().await.unwrap();
        let rows: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM settings WHERE key = 'store.name'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(rows, 1, "upsert keeps exactly one row per key");
    }

    let key_a = scoped_setting_key("smtp_config", "tenant-a");
    set_setting_pg(&pool, &key_a, "a-secret").await.unwrap();
    assert_eq!(
        get_setting_pg(&pool, &key_a).await.unwrap().as_deref(),
        Some("a-secret")
    );
    assert_eq!(
        get_setting_pg(&pool, &scoped_setting_key("smtp_config", "tenant-b"))
            .await
            .unwrap(),
        None,
        "tenant-b must not read tenant-a's scoped value"
    );
    assert_eq!(
        get_setting_pg(&pool, "smtp_config").await.unwrap(),
        None,
        "a scoped write must not populate the bare key"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The transactional twin commits and rolls back with the caller's
/// transaction: a rolled-back write is invisible afterwards, which is
/// the whole reason the multi-key settings PUT uses this shape.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_setting_tx_rolls_back_and_commits_with_the_caller() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_settings_tx").await else {
        return;
    };
    set_setting_pg(&pool, "tx-key", "before").await.unwrap();
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        set_setting_tx_pg(&tx, "tx-key", "rolled-back")
            .await
            .unwrap();
        set_setting_tx_pg(&tx, "tx-new-key", "rolled-back")
            .await
            .unwrap();
        tx.rollback().await.unwrap();
    }
    assert_eq!(
        get_setting_pg(&pool, "tx-key").await.unwrap().as_deref(),
        Some("before"),
        "a rolled-back overwrite must not stick"
    );
    assert_eq!(get_setting_pg(&pool, "tx-new-key").await.unwrap(), None);
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        set_setting_tx_pg(&tx, "tx-key", "committed").await.unwrap();
        tx.commit().await.unwrap();
    }
    assert_eq!(
        get_setting_pg(&pool, "tx-key").await.unwrap().as_deref(),
        Some("committed")
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A storage failure surfaces as an error naming the DB, never as a
/// missing key or a silent success: `Ok(None)` for a broken table would
/// read as "not configured" and re-provision over real config.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_setting_storage_failure_is_an_error_not_an_absence() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_settings_err").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        client.batch_execute("DROP TABLE settings").await.unwrap();
    }
    let get_err = get_setting_pg(&pool, "any")
        .await
        .expect_err("get must fail");
    assert!(get_err.contains("DB error"), "got: {get_err}");
    let set_err = set_setting_pg(&pool, "any", "v")
        .await
        .expect_err("set must fail");
    assert!(set_err.contains("DB error"), "got: {set_err}");
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

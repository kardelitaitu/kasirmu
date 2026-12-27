//! `pg::plans` tests.
//!
//! The connection-dependent tests use the disposable-Postgres
//! throwaway-database harness from `pg_tests.rs`
//! (`throwaway_test_pool`), ignored unless the `pg-tests` feature is
//! on, exactly like the `pg_tests.rs` suite. The plan row is the
//! sync-gating decision (`plan_middleware` reads it), so every test
//! here pins a fail-closed shape: a storage failure must never read
//! as "no plan row" (the caller defaults that to Free and would
//! silently cut a paying tenant's sync), a successful write answer
//! must mean the row committed, and a corrupt stored value must
//! never grant Pro.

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
        eprintln!("PG plans test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    pool
}

/// A lazily-built pool pointed at an unreachable port: nothing connects
/// until `get()`, which then fails — the storage-error shape.
fn unreachable_pool() -> Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build")
}

/// Storage failure must fail closed on both plan doors, never read as
/// an answer: a dead pool is not "this tenant has no plan row" (the
/// plan handler and the sync gate both default `None` to Free, so a
/// swallowed error would silently downgrade a Pro tenant), and it is
/// not a successful assignment (the admin would believe the upgrade
/// landed). Each door must surface `PgError::Db` so the REST layer
/// answers a retryable 5xx.
#[tokio::test]
async fn plan_doors_fail_closed_on_storage_errors() {
    let pool = unreachable_pool();

    assert!(
        matches!(
            get_tenant_plan(&pool, "tenant-dead-pool").await,
            Err(PgError::Db(_))
        ),
        "get_tenant_plan on a dead pool must be a storage error, not None"
    );
    assert!(
        matches!(
            set_tenant_plan(&pool, "tenant-dead-pool", TenantPlan::Pro).await,
            Err(PgError::Db(_))
        ),
        "set_tenant_plan on a dead pool must be a storage error, not Ok"
    );
}

/// The same fail-closed rule one layer down: the pool connects but the
/// table is gone (a half-applied migration, a restored backup missing
/// the table). Neither door may degrade to the missing-row answer.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_plan_doors_fail_closed_when_the_table_is_missing() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgplans_notable").await else {
        return;
    };
    let tenant = format!("t-plan-notable-{}", uuid::Uuid::now_v7());
    set_tenant_plan(&pool, &tenant, TenantPlan::Pro)
        .await
        .expect("seed plan before dropping the table");

    {
        let client = pool.get().await.expect("client");
        client
            .execute("DROP TABLE tenant_plans CASCADE", &[])
            .await
            .expect("drop tenant_plans");
    }

    assert!(
        matches!(get_tenant_plan(&pool, &tenant).await, Err(PgError::Db(_))),
        "get_tenant_plan without its table must be a storage error, not None"
    );
    assert!(
        matches!(
            set_tenant_plan(&pool, &tenant, TenantPlan::Free).await,
            Err(PgError::Db(_))
        ),
        "set_tenant_plan without its table must be a storage error, not Ok"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A corrupt stored plan must never grant Pro. An unrecognised label
/// (a future plan name written by a newer build, a hand-edited row)
/// reads as Free — the documented fail-closed default — and a NULL
/// plan (schema drift: the column is `NOT NULL` in PG_INIT) is a
/// storage error, not a silent Free and not a missing row. The CHECK
/// constraint and NOT NULL are dropped inside the throwaway database
/// only, to manufacture the corrupt rows the production schema
/// forbids.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_plan_corrupt_stored_values_never_grant_pro() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgplans_corrupt").await else {
        return;
    };
    let suffix = uuid::Uuid::now_v7();
    let unknown = format!("t-plan-unknown-{suffix}");
    let shouting = format!("t-plan-shouting-{suffix}");
    let null_plan = format!("t-plan-null-{suffix}");

    {
        let client = pool.get().await.expect("client");
        client
            .batch_execute(
                "ALTER TABLE tenant_plans DROP CONSTRAINT tenant_plans_plan_check; \
                 ALTER TABLE tenant_plans ALTER COLUMN plan DROP NOT NULL;",
            )
            .await
            .expect("relax tenant_plans constraints in the throwaway database");
        for (tenant, plan) in [(&unknown, Some("enterprise")), (&shouting, Some("PRO"))] {
            client
                .execute(
                    "INSERT INTO tenant_plans (tenant_id, plan, updated_at) \
                     VALUES ($1, $2, '2026-12-27T00:00:00.000Z')",
                    &[tenant, &plan],
                )
                .await
                .expect("seed corrupt plan row");
        }
        client
            .execute(
                "INSERT INTO tenant_plans (tenant_id, plan, updated_at) \
                 VALUES ($1, NULL, '2026-12-27T00:00:00.000Z')",
                &[&null_plan],
            )
            .await
            .expect("seed NULL plan row");
    }

    assert_eq!(
        get_tenant_plan(&pool, &unknown)
            .await
            .expect("unknown label"),
        Some(TenantPlan::Free),
        "an unrecognised stored plan must read Free, never Pro"
    );
    assert_eq!(
        get_tenant_plan(&pool, &shouting)
            .await
            .expect("uppercase label"),
        Some(TenantPlan::Free),
        "plan labels are exact: 'PRO' is not the stored 'pro'"
    );
    assert!(
        matches!(
            get_tenant_plan(&pool, &null_plan).await,
            Err(PgError::Db(_))
        ),
        "a NULL stored plan must be a storage error, not Free or None"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A write whose transaction cannot commit must not report success,
/// and the plan change must roll back with it: the admin assigning
/// Pro (or revoking it) acts on the answer, so an `Ok` over a
/// rolled-back row would leave billing and gating disagreeing. A
/// deferred constraint trigger manufactures the commit-time failure
/// inside the throwaway database only.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_plan_set_commit_failure_is_an_error_and_rolls_back() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgplans_commit").await else {
        return;
    };
    let tenant = format!("t-plan-commit-{}", uuid::Uuid::now_v7());
    set_tenant_plan(&pool, &tenant, TenantPlan::Free)
        .await
        .expect("seed Free plan");

    {
        let client = pool.get().await.expect("client");
        client
            .batch_execute(
                "CREATE FUNCTION plan_commit_trap() RETURNS trigger \
                 LANGUAGE plpgsql AS $$ BEGIN \
                     RAISE EXCEPTION 'plan commit trap'; \
                 END $$; \
                 CREATE CONSTRAINT TRIGGER plan_commit_trap_trigger \
                 AFTER INSERT OR UPDATE ON tenant_plans \
                 DEFERRABLE INITIALLY DEFERRED \
                 FOR EACH ROW EXECUTE FUNCTION plan_commit_trap();",
            )
            .await
            .expect("install commit trap");
    }

    assert!(
        matches!(
            set_tenant_plan(&pool, &tenant, TenantPlan::Pro).await,
            Err(PgError::Db(_))
        ),
        "a plan write that cannot commit must surface as a storage error"
    );

    {
        let client = pool.get().await.expect("client");
        client
            .batch_execute(
                "DROP TRIGGER plan_commit_trap_trigger ON tenant_plans; \
                 DROP FUNCTION plan_commit_trap();",
            )
            .await
            .expect("remove commit trap");
    }
    assert_eq!(
        get_tenant_plan(&pool, &tenant).await.expect("read back"),
        Some(TenantPlan::Free),
        "the failed commit must roll the upgrade back, not leave Pro stored"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

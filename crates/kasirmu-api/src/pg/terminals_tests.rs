//! `pg::terminals` tests.
//!
//! The connection-dependent tests use the disposable-Postgres
//! throwaway-database harness from `pg_tests.rs`
//! (`throwaway_test_pool`), ignored unless the `pg-tests` feature is
//! on, exactly like the `pg_tests.rs` suite. Registration is the
//! credential-issuing door and verification is the pre-tenant read
//! the sync handshake trusts, so the pins here are the hijack guard
//! (CLOUD-TERMINAL-HIJACK-01's PG twin) and fail-closed storage
//! behaviour: a dead database must never read as "wrong secret" or
//! as a successful registration.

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
        eprintln!("PG terminals test skipped: throwaway_test_pool returned None ({url})");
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

/// Storage failure must fail closed on both terminal doors, never
/// read as an answer: a dead pool is not "wrong secret" (the terminal
/// would be told its credentials are invalid and stop retrying, or
/// worse, an operator would re-register over a live row), and it is
/// not a successful registration (the device would hold a secret the
/// server never stored). Each door must surface `PgError::Db` so the
/// REST layer answers a retryable 5xx.
#[tokio::test]
async fn terminal_doors_fail_closed_on_storage_errors() {
    let pool = unreachable_pool();

    assert!(
        matches!(
            register_terminal(&pool, "term-dead-pool", "hash", "front", Some("tenant-a")).await,
            Err(PgError::Db(_))
        ),
        "register_terminal on a dead pool must be a storage error, not Ok or Conflict"
    );
    assert!(
        matches!(
            verify_terminal_credentials(&pool, "term-dead-pool", "secret").await,
            Err(PgError::Db(_))
        ),
        "verify_terminal_credentials on a dead pool must be a storage error, not None"
    );
}

/// CLOUD-TERMINAL-HIJACK-01, PG twin: re-registering another tenant's
/// terminal id must refuse as a conflict and leave the victim's
/// secret and tenant binding exactly as they were — the conditional
/// upsert is the only thing between a guessed terminal id and a
/// rebound sync credential. The owning tenant rotating its own
/// secret is the legitimate path and must keep working, with the old
/// secret dead immediately.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_terminal_reregister_refuses_other_tenant_and_preserves_secret() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgterm_hijack").await else {
        return;
    };
    let suffix = uuid::Uuid::now_v7();
    let tenant = format!("t-term-owner-{suffix}");
    let other = format!("t-term-other-{suffix}");
    let term_id = format!("term-{suffix}");
    let hash = crate::routes::terminals::hash_secret;

    register_terminal(
        &pool,
        &term_id,
        &hash("owner-secret"),
        "front",
        Some(&tenant),
    )
    .await
    .expect("owner registration");

    let hijack = register_terminal(
        &pool,
        &term_id,
        &hash("attacker-secret"),
        "hijacked",
        Some(&other),
    )
    .await;
    assert!(
        matches!(hijack, Err(PgError::Conflict)),
        "another tenant re-registering the id must conflict, got: {hijack:?}"
    );

    let verified = verify_terminal_credentials(&pool, &term_id, "owner-secret")
        .await
        .expect("verify owner secret")
        .expect("owner secret must survive the hijack attempt");
    assert_eq!(verified.terminal_id, term_id);
    assert_eq!(verified.tenant_id.as_deref(), Some(tenant.as_str()));
    assert!(
        verify_terminal_credentials(&pool, &term_id, "attacker-secret")
            .await
            .expect("verify attacker secret")
            .is_none(),
        "the attacker's secret must not have replaced the owner's"
    );

    // The owner rotating its own secret is legitimate: the new secret
    // verifies under the same tenant, the old one is dead.
    register_terminal(
        &pool,
        &term_id,
        &hash("rotated-secret"),
        "front-2",
        Some(&tenant),
    )
    .await
    .expect("owner rotation");
    assert!(
        verify_terminal_credentials(&pool, &term_id, "owner-secret")
            .await
            .expect("verify old secret")
            .is_none(),
        "rotation must invalidate the previous secret"
    );
    let rotated = verify_terminal_credentials(&pool, &term_id, "rotated-secret")
        .await
        .expect("verify rotated secret")
        .expect("rotated secret must verify");
    assert_eq!(rotated.tenant_id.as_deref(), Some(tenant.as_str()));

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Legacy NULL-tenant rows stay rotatable by the legacy (tenantless)
/// path — `IS NOT DISTINCT FROM` exists for exactly that — but the
/// tenant boundary still holds in both directions: a tenant cannot
/// claim a legacy terminal id by re-registering it, and the
/// tenantless path cannot rebind a tenant-owned id. Either claim
/// would silently move a sync credential across the boundary the
/// handshake resolves the tenant from.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_terminal_legacy_null_tenant_rotation_and_claim_refusals() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgterm_legacy").await else {
        return;
    };
    let suffix = uuid::Uuid::now_v7();
    let tenant = format!("t-term-claim-{suffix}");
    let legacy_id = format!("term-legacy-{suffix}");
    let owned_id = format!("term-owned-{suffix}");
    let hash = crate::routes::terminals::hash_secret;

    register_terminal(&pool, &legacy_id, &hash("legacy-secret"), "old", None)
        .await
        .expect("legacy registration");
    register_terminal(&pool, &legacy_id, &hash("legacy-rotated"), "old-2", None)
        .await
        .expect("legacy rotation must stay possible");
    let legacy = verify_terminal_credentials(&pool, &legacy_id, "legacy-rotated")
        .await
        .expect("verify legacy")
        .expect("rotated legacy secret must verify");
    assert_eq!(legacy.tenant_id, None);

    let claim = register_terminal(
        &pool,
        &legacy_id,
        &hash("claim-secret"),
        "claimed",
        Some(&tenant),
    )
    .await;
    assert!(
        matches!(claim, Err(PgError::Conflict)),
        "a tenant claiming a legacy terminal id must conflict, got: {claim:?}"
    );
    assert!(
        verify_terminal_credentials(&pool, &legacy_id, "legacy-rotated")
            .await
            .expect("verify legacy after claim")
            .is_some(),
        "the refused claim must leave the legacy secret working"
    );

    register_terminal(
        &pool,
        &owned_id,
        &hash("owned-secret"),
        "front",
        Some(&tenant),
    )
    .await
    .expect("tenant registration");
    let unbind = register_terminal(&pool, &owned_id, &hash("unbind-secret"), "x", None).await;
    assert!(
        matches!(unbind, Err(PgError::Conflict)),
        "the tenantless path rebinding a tenant terminal must conflict, got: {unbind:?}"
    );
    let owned = verify_terminal_credentials(&pool, &owned_id, "owned-secret")
        .await
        .expect("verify owned")
        .expect("owned secret must survive the unbind attempt");
    assert_eq!(owned.tenant_id.as_deref(), Some(tenant.as_str()));

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The same fail-closed rule one layer down: the pool connects but
/// the table is gone (a half-applied migration, a restored backup
/// missing the table). Verification must not degrade to "wrong
/// secret" and registration must not report success. An unknown
/// terminal id on a healthy table is the legitimate `None`.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_terminal_doors_fail_closed_when_the_table_is_missing() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_pgterm_notable").await else {
        return;
    };
    let suffix = uuid::Uuid::now_v7();
    let tenant = format!("t-term-notable-{suffix}");
    let term_id = format!("term-{suffix}");
    let hash = crate::routes::terminals::hash_secret;

    assert!(
        verify_terminal_credentials(&pool, &format!("term-unknown-{suffix}"), "secret")
            .await
            .expect("verify unknown")
            .is_none(),
        "an unknown terminal id is the legitimate None"
    );
    register_terminal(&pool, &term_id, &hash("secret"), "front", Some(&tenant))
        .await
        .expect("seed terminal before dropping the table");

    {
        let client = pool.get().await.expect("client");
        client
            .execute("DROP TABLE sync_terminals CASCADE", &[])
            .await
            .expect("drop sync_terminals");
    }

    assert!(
        matches!(
            verify_terminal_credentials(&pool, &term_id, "secret").await,
            Err(PgError::Db(_))
        ),
        "verify without its table must be a storage error, not None"
    );
    assert!(
        matches!(
            register_terminal(&pool, &term_id, &hash("secret"), "front", Some(&tenant)).await,
            Err(PgError::Db(_))
        ),
        "register without its table must be a storage error, not Ok or Conflict"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

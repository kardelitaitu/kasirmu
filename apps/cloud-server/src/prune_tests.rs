use super::*;
use rusqlite::params;
use serial_test::serial;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Create a process-unique throwaway database (mirrors email_pg_tests.rs).
/// Returns `(db_url, db_name, admin_pool)` — the admin pool stays connected
/// to the base DB so the caller can `DROP DATABASE` on cleanup. Returns
/// `None` (test skips) when Postgres is unreachable or the URL role lacks
/// `CREATE DATABASE`.
async fn throwaway_pg_db(
    url: &str,
    prefix: &str,
) -> Option<(String, String, deadpool_postgres::Pool)> {
    let admin_pool = match crate::db::DbPool::connect_postgres(url, false, 20, false).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool.get().await.expect("admin client");
    // Sweep stale throwaway DBs from a crashed run.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE $1",
            &[&format!("{prefix}\\_%")],
        )
        .await
        .expect("stale database query")
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    for d in &stale {
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
            .expect("drop stale test database");
    }
    let db_name = format!("{prefix}_{}", std::process::id());
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop stale database should succeed");
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let (head, _old_db) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    Some((db_url, db_name, admin_pool))
}

/// The prune DELETE must treat ids as data, never as SQL. The cloud
/// server accepts client-supplied ids verbatim in `push_handler` (no
/// UUID validation), so a hostile id sitting in an old synced row must
/// not execute arbitrary statements when the hourly prune runs — the
/// "IDs are UUIDv7 — safe" comment is an assumption, not an invariant.
#[serial(pg_rls_cutover)]
#[test]
fn prune_delete_treats_hostile_id_as_data() {
    let conn = kasirmu_core::migrations::fresh_db();
    // An old synced row whose id carries a statement terminator plus a
    // destructive CREATE. If the DELETE interpolates the id, `hacked`
    // appears in the schema.
    let hostile_id = "x'); CREATE TABLE hacked(id TEXT);--";
    conn.execute(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
         VALUES (?1, 'act', '{}', 'synced', 0, NULL, '2025-01-01T00:00:00Z', '2025-01-02T00:00:00Z', 't1', 1)",
        params![hostile_id],
    )
    .unwrap();

    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));

    let conn = db.blocking_lock();
    let hacked: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'hacked'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        hacked, 0,
        "hostile id must never execute SQL in the prune DELETE"
    );
}

/// A row whose id cannot be READ must abort the cycle, not vanish from it.
///
/// The batch select ended in `rows.filter_map(|r| r.ok())`, which silently
/// DROPPED a row it could not read. That row is then never deleted — and the
/// loss is invisible: every other failure in this loop logs and breaks, and the
/// counter the code tells operators to watch (`PRUNE_QUEUE_DELETED_TOTAL`) would
/// simply stop moving, with nothing recording why. If EVERY id in a batch failed,
/// `ids.is_empty()` ended the cycle as though the queue were drained.
///
/// The trigger is a NULL id: `offline_queue.id` is `TEXT PRIMARY KEY`, and SQLite
/// accepts NULL there (only INTEGER PRIMARY KEY implies NOT NULL), so the column
/// reads back as `None` and `row.get::<_, String>(0)` fails with
/// `InvalidColumnType`. The row must still be present afterwards — a cycle that
/// aborted deleted nothing.
#[serial(pg_rls_cutover)]
#[test]
fn prune_aborts_instead_of_dropping_an_unreadable_id() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority) VALUES
         (NULL,    'act', '{}', 'synced', 0, NULL, '2025-01-01T00:00:00Z', '2025-01-02T00:00:00Z', 't1', 1),
         ('good-1','act', '{}', 'synced', 0, NULL, '2025-01-01T00:00:00Z', '2025-01-02T00:00:00Z', 't1', 1)",
    )
    .unwrap();

    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));

    let conn = db.blocking_lock();
    // The discriminating assertion is the READABLE row, not the unreadable one.
    //
    // `null_rows == 1` held either way: with the swallow restored the NULL row is
    // dropped from the batch and simply never gets deleted, so it is still there.
    // That made the first version of this pin a false green -- it passed against
    // the defect. What the abort actually changes is that the cycle stops BEFORE
    // deleting anything, so `good-1` -- a perfectly readable row in the same batch
    // -- survives. Under the swallow it is deleted and only the unreadable row is
    // left behind, which is the silent partial loss this pin exists to catch.
    let good_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = 'good-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        good_rows, 1,
        "the cycle must abort before deleting, not drop the unreadable id and carry on"
    );
}
/// A timestamp 30 days old — safely INSIDE the 90-day retention window.
///
/// The two SQLite prune fixtures wrote their "recent" rows with the
/// absolute literal '2026-08-09T00:00:00Z'. That crossed the horizon on
/// 2026-08-10 (measured 2026-11-08: the prune deleted the row each test
/// asserts must survive, and the counter test recorded 3 deletions where
/// 2 were expected) — a green codebase reddened by wall-clock time. The
/// PG tests in this file already compute recency with `Utc::now()`;
/// both SQLite tests now do the same.
fn recent_stamp() -> String {
    (chrono::Utc::now() - chrono::Duration::days(30))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// P-1 retention must cover API-pushed rows. `push_handler` persists
/// every accepted item with status `pending` and nothing ever
/// transitions it server-side, so the old `status IN ('synced','failed')`
/// filter exempted the entire push path — the cloud queue grew without
/// bound. Retention applies to every status: rows older than the 90-day
/// horizon are pruned (the anchor_expired -> snapshot recovery path is
/// the designed guardrail for stragglers), recent rows survive.
#[serial(pg_rls_cutover)]
#[test]
fn prune_ages_out_old_pending_rows_like_synced_ones() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(&format!(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority) VALUES
         ('old-pending', 'act', '{{}}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, 't1', 1),
         ('old-synced', 'act', '{{}}', 'synced', 0, NULL, '2025-01-02T00:00:00Z', '2025-01-03T00:00:00Z', 't1', 1),
         ('recent-pending', 'act', '{{}}', 'pending', 0, NULL, '{}', NULL, 't1', 1)",
        recent_stamp()
    ))
    .unwrap();

    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));

    let conn = db.blocking_lock();
    let remaining: Vec<String> = conn
        .prepare("SELECT id FROM offline_queue ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    assert_eq!(
        remaining,
        vec!["recent-pending".to_string()],
        "old pending and old synced rows must be pruned; the recent pending row survives"
    );
}
/// The prune must record every deleted row on the retention counter so
/// operators can observe that old queue rows are actually being aged
/// out (round-121 follow-up: retention observability).
#[serial(pg_rls_cutover)]
#[test]
fn prune_records_deleted_rows_on_retention_counter() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(&format!(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority) VALUES
         ('old-1', 'act', '{{}}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, 't1', 1),
         ('old-2', 'act', '{{}}', 'synced', 0, NULL, '2025-01-02T00:00:00Z', '2025-01-03T00:00:00Z', 't1', 1),
         ('fresh', 'act', '{{}}', 'pending', 0, NULL, '{}', NULL, 't1', 1)",
        recent_stamp()
    ))
    .unwrap();

    // Delta around the cycle: other prune tests (serialized via
    // #[serial(pg_rls_cutover)]) may have incremented the shared counter earlier.
    let before = crate::metrics::PRUNE_QUEUE_DELETED_TOTAL.get();
    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));
    let after = crate::metrics::PRUNE_QUEUE_DELETED_TOTAL.get();

    assert_eq!(
        (after - before) as u64,
        2,
        "the prune must record the two deleted rows on the retention counter"
    );
}

/// Integration test: the Postgres prune cycle applies P-1 offline-queue
/// retention — old rows (any status) are deleted, recent rows survive.
/// Skips when no reachable Postgres is configured, so the suite stays
/// green on machines without one.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_prune_ages_out_old_rows() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());

    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG prune integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let tenant = format!("pg-prune-test-{}", uuid::Uuid::now_v7());
    let recent = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
                 VALUES
                 ($1, 'act', '{}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, $4, 1),
                 ($2, 'act', '{}', 'synced', 0, NULL, '2025-01-02T00:00:00Z', '2025-01-03T00:00:00Z', $4, 1),
                 ($3, 'act', '{}', 'pending', 0, NULL, $5, NULL, $4, 1)",
                &[
                    &format!("old-pending-{tenant}"),
                    &format!("old-synced-{tenant}"),
                    &format!("recent-{tenant}"),
                    &tenant,
                    &recent,
                ],
            )
            .await
            .unwrap();
    }

    super::run_prune_cycle_pg(&pool)
        .await
        .expect("prune cycle should succeed");

    {
        let client = pool.get().await.unwrap();
        let rows = client
            .query(
                "SELECT id FROM offline_queue WHERE tenant_id = $1 ORDER BY id",
                &[&tenant],
            )
            .await
            .unwrap();
        let ids: Vec<String> = rows.iter().map(|r| r.get(0)).collect();
        assert_eq!(
            ids,
            vec![format!("recent-{tenant}")],
            "old pending and old synced rows must be pruned; the recent row survives"
        );

        client
            .execute("DELETE FROM offline_queue WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
    }
}

/// The `sent_reports` dedup table must not grow forever: claims older
/// than the 90-day horizon are aged out by the same prune cycle that
/// handles `offline_queue`. Seed an old claim plus fresh claims for two
/// tenants and assert only the old one is swept (fresh claims survive
/// regardless of tenant — the sweep must not over-delete).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_prune_ages_out_old_sent_reports() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());

    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG prune sent_reports integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-prune-sr-{}", uuid::Uuid::now_v7());
    let tenant_a = format!("{ns}-a");
    let tenant_b = format!("{ns}-b");
    let old = "2025-01-01T00:00:00Z"; // > 90 days before now
    let recent = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO sent_reports (tenant_id, period, report_id, sent_at) VALUES
                 ($1, '2025-01-01', 'r-old', $3),
                 ($2, '2026-08-01', 'r-fresh-a', $4),
                 ($2, '2026-08-02', 'r-fresh-b', $4)",
                &[&tenant_a, &tenant_b, &old, &recent],
            )
            .await
            .unwrap();
    }

    super::run_prune_cycle_pg(&pool)
        .await
        .expect("prune cycle should succeed");

    {
        let client = pool.get().await.unwrap();
        let rows = client
            .query(
                "SELECT tenant_id, period FROM sent_reports WHERE tenant_id IN ($1, $2) ORDER BY tenant_id, period",
                &[&tenant_a, &tenant_b],
            )
            .await
            .unwrap();
        let remaining: Vec<(String, String)> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
        assert_eq!(
            remaining,
            vec![
                (tenant_b.clone(), "2026-08-01".to_string()),
                (tenant_b.clone(), "2026-08-02".to_string()),
            ],
            "only the old claim is swept; fresh claims for both tenants survive"
        );

        client
            .execute(
                "DELETE FROM sent_reports WHERE tenant_id LIKE $1",
                &[&format!("{ns}-%")],
            )
            .await
            .unwrap();
    }
}

/// RED (TDD): the prune cycle must keep working after RLS cutover.
///
/// Post-cutover the app connects as `oz_app` with FORCE RLS, so a bare
/// `SELECT ... FROM offline_queue` sees zero rows (no GUC) and the prune
/// loop silently stops aging out old data — the cloud DB grows unbounded.
/// The cycle must scope itself to the BYPASSRLS `oz_email_discovery` role
/// (which the cutover grants) so retention still runs.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_prune_survives_rls_cutover() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_prune").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG prune RLS integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let mut owner = pool.get().await.expect("owner client");

    // Restricted role + FORCE RLS on the two tables the prune touches.
    let role = "oz_prune_probe";
    owner
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN
                    EXECUTE 'DROP OWNED BY {role}';
                    EXECUTE 'DROP ROLE {role}';
                END IF;
             END $$;
             CREATE ROLE {role} LOGIN PASSWORD 'oz_prune_pw';
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT, DELETE ON offline_queue, sent_reports TO {role};
             -- The BYPASSRLS role (mirrors rls-cutover.sql 2d): the prune
             -- must SET LOCAL ROLE into it for the cross-tenant sweep.
             DO $$ BEGIN
                 IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_email_discovery') THEN
                     CREATE ROLE oz_email_discovery NOLOGIN BYPASSRLS;
                 END IF;
             END $$;
             GRANT USAGE ON SCHEMA public TO oz_email_discovery;
             GRANT SELECT, DELETE ON offline_queue, sent_reports TO oz_email_discovery;
             GRANT oz_email_discovery TO {role};
             ALTER TABLE offline_queue ENABLE ROW LEVEL SECURITY;
             ALTER TABLE sent_reports ENABLE ROW LEVEL SECURITY;
             ALTER TABLE offline_queue FORCE ROW LEVEL SECURITY;
             ALTER TABLE sent_reports FORCE ROW LEVEL SECURITY;
             DROP POLICY IF EXISTS tenant_isolation ON offline_queue;
             CREATE POLICY tenant_isolation ON offline_queue
                 USING (tenant_id = current_setting('oz.tenant_id', true));
             DROP POLICY IF EXISTS tenant_isolation ON sent_reports;
             CREATE POLICY tenant_isolation ON sent_reports
                 USING (tenant_id = current_setting('oz.tenant_id', true));"
        ))
        .await
        .expect("prune probe role setup should succeed");

    // Seed an old row as owner (GUC-scoped, since FORCE applies to owner).
    let tenant = format!("pg-prune-rls-{}", uuid::Uuid::now_v7());
    let seed_tx = owner.transaction().await.unwrap();
    seed_tx
        .execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    seed_tx
        .execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
             VALUES ($1, 'act', '{}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, $2, 1)",
            &[&format!("old-{tenant}"), &tenant],
        )
        .await
        .unwrap();
    seed_tx.commit().await.unwrap();
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The app pool: connects AS the restricted role, to the throwaway DB.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_prune_probe:oz_prune_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let app_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&app_url).expect("valid app URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("app pool build")
    };

    // The REAL prune cycle, as the restricted role. Post-cutover it must
    // still delete the old row (the code must SET LOCAL ROLE
    // oz_email_discovery for the cross-tenant retention sweep).
    super::run_prune_cycle_pg(&app_pool)
        .await
        .expect("prune cycle should succeed");

    // Assert the old row is gone — from the OWNER's perspective (the probe
    // role cannot see the row under RLS regardless, so a probe-side query
    // would be a false positive).
    let owner = pool.get().await.unwrap();
    let remaining: i64 = owner
        .query_one(
            "SELECT COUNT(*) FROM offline_queue WHERE id = $1",
            &[&format!("old-{tenant}")],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        remaining, 0,
        "prune must delete the old row as the restricted role post-cutover"
    );

    // Cleanup: drop handles, then throwaway DB, then roles.
    drop(app_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
        .await
        .unwrap();
    // `oz_email_discovery` deliberately left in place — it is a cluster-wide
    // role that production code (`SET LOCAL ROLE oz_email_discovery`) and
    // other parallel test processes depend on; dropping it here would race
    // them (nextest runs each test in its own process, so #[serial(pg_rls_cutover)] never
    // serialized). It is created IF NOT EXISTS and owns nothing, so leaving
    // it across runs is safe.
}

/// A membership query that could not run must fail the cycle, not be read
/// as "not a member".
///
/// The prune gate ran `SELECT EXISTS(...)` against `pg_auth_members` and
/// ended in `.unwrap_or(false)`: a fault in that catalog read therefore
/// took the unscoped branch. Post-cutover (oz_app + FORCE RLS) that branch
/// sees zero rows and deletes nothing, while the cycle reports success and
/// the retention counter simply stops moving — a silent retention failure.
///
/// A session-local temp table named `pg_auth_members` (without a `roleid`
/// column) shadows the catalog for this session, so the membership query
/// raises `column m.roleid does not exist`. A pool of size 1 makes the
/// cycle reuse that connection. The cycle must answer `Err`, and the old
/// claim must still be present afterwards (a failed gate deletes nothing).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_prune_fails_closed_when_membership_check_cannot_run() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 1, true).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG prune integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let crate::db::DbPool::Postgres(pg_pool) = &pool else {
        unreachable!("connect_postgres returns a Postgres pool");
    };

    let ns = format!("pg-prune-memberfail-{}", uuid::Uuid::now_v7());
    {
        let client = pg_pool.get().await.expect("client");
        client
            .execute(
                "INSERT INTO sent_reports (tenant_id, period, report_id, sent_at)
                 VALUES ($1, '2024-01-01', 'r-old', '2025-01-01T00:00:00Z')",
                &[&ns],
            )
            .await
            .expect("seed an old sent_reports claim");
    }

    // Shadow the catalog on the single pooled session and drop the handle so
    // deadpool hands the same connection back to the cycle.
    let client = pool.pg_client().await.expect("pg_client");
    client
        .batch_execute("CREATE TEMP TABLE pg_auth_members (bogus int)")
        .await
        .expect("shadow pg_auth_members with a session-local temp table");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let result = super::run_prune_cycle_pg(pg_pool).await;
    assert!(
        result.is_err(),
        "a membership check that could not run must be Err, not Ok: {result:?}"
    );

    let client = pg_pool.get().await.expect("client");
    let remaining: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM sent_reports WHERE tenant_id = $1",
            &[&ns],
        )
        .await
        .expect("count remaining claims")
        .get(0);
    assert_eq!(
        remaining, 1,
        "a cycle that failed its membership gate must delete nothing"
    );
    client
        .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&ns])
        .await
        .expect("cleanup seeded claim");
}

/// A refused `SET LOCAL ROLE` must fail the cycle, not run the sweep
/// unscoped and delete rows with partial privilege.
///
/// A role can be a member of `oz_email_discovery` yet be denied the right
/// to SET it (`GRANT ... WITH SET FALSE`). The membership EXISTS read then
/// answers true, and `SET LOCAL ROLE` is refused. The old code swallowed
/// that refusal in the `sent_reports` branch (`let _ = tx.execute(...)`)
/// and still ran the unscoped DELETE, deleting old rows while reporting
/// success — and the queue branch merely `break`ed, also returning unit.
///
/// The cycle must answer `Err`, name the scope failure, and leave the seeded
/// claim untouched.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_prune_fails_closed_when_set_local_role_is_refused() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_prune_setfalse").await
    else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG prune setfalse integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let owner = pool.get().await.expect("owner client");

    // Restricted role with table grants, but membership WITHOUT the SET
    // privilege: `SET LOCAL ROLE oz_email_discovery` is refused.
    let role = "oz_prune_setfalse_probe";
    owner
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN
                    EXECUTE 'DROP OWNED BY {role}';
                    EXECUTE 'DROP ROLE {role}';
                END IF;
             END $$;
             CREATE ROLE {role} LOGIN PASSWORD 'oz_prune_pw';
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT, DELETE ON offline_queue, sent_reports TO {role};
             DO $$ BEGIN
                 IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_email_discovery') THEN
                     CREATE ROLE oz_email_discovery NOLOGIN BYPASSRLS;
                 END IF;
             END $$;
             GRANT USAGE ON SCHEMA public TO oz_email_discovery;
             GRANT SELECT, DELETE ON offline_queue, sent_reports TO oz_email_discovery;
             GRANT oz_email_discovery TO {role} WITH SET FALSE;"
        ))
        .await
        .expect("setfalse probe role setup should succeed");

    // Seed an old claim that an unscoped sweep would delete.
    let ns = format!("pg-prune-setfalse-{}", uuid::Uuid::now_v7());
    owner
        .execute(
            "INSERT INTO sent_reports (tenant_id, period, report_id, sent_at)
             VALUES ($1, '2024-01-01', 'r-old', '2025-01-01T00:00:00Z')",
            &[&ns],
        )
        .await
        .expect("seed an old sent_reports claim");
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The app pool: connects AS the restricted role, to the throwaway DB.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_prune_setfalse_probe:oz_prune_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let app_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&app_url).expect("valid app URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("app pool build")
    };

    let result = super::run_prune_cycle_pg(&app_pool).await;
    let err = result.expect_err("a refused SET LOCAL ROLE must fail the cycle");
    assert!(
        err.contains("failed to scope to oz_email_discovery"),
        "the error must name the scope failure, got: {err}"
    );

    // The owner sees the row: an unscoped DELETE would have removed it.
    let owner = pool.get().await.expect("owner client");
    let remaining: i64 = owner
        .query_one(
            "SELECT COUNT(*) FROM sent_reports WHERE tenant_id = $1",
            &[&ns],
        )
        .await
        .expect("count remaining claims")
        .get(0);
    assert_eq!(
        remaining, 1,
        "a cycle that could not scope to the discovery role must delete nothing"
    );

    // Cleanup: drop handles, then throwaway DB, then role.
    drop(app_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
        .await
        .unwrap();
}

// ── Loop entry points and partial-failure arms ───────────────────────
// The cycle bodies were exercised directly, but the `start_*_loop`
// entry points main() actually calls were not: a wiring slip that
// waited for the first hourly tick would leave a >90-day backlog in
// place for an hour after every deploy while every cycle test stayed
// green. The failure arms pin the other direction: one subsystem
// failing (stock archive, batch delete, connection acquire) must not
// silently take the rest of retention down with it, nor report success.

/// Poll `cond` until it holds or ~15s pass; returns the final value.
async fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
    for _ in 0..150 {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    cond()
}

/// The SQLite loop must run a cycle immediately on start, not after the
/// first hourly tick: a row already past retention at boot is pruned
/// within seconds, and a recent row survives that same first cycle.
#[serial(pg_rls_cutover)]
#[tokio::test]
async fn prune_loop_runs_a_cycle_immediately_on_start() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(&format!(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority) VALUES
         ('boot-old', 'act', '{{}}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, 't1', 1),
         ('boot-recent', 'act', '{{}}', 'pending', 0, NULL, '{}', NULL, 't1', 1)",
        recent_stamp()
    ))
    .unwrap();
    let db = Arc::new(Mutex::new(conn));

    start_prune_loop(db.clone());

    let probe = db.clone();
    let pruned = wait_until(|| {
        // try_lock: the cycle holds the connection while it works; a
        // contended probe just means "not done yet", never a failure.
        match probe.try_lock() {
            Ok(conn) => conn
                .query_row(
                    "SELECT COUNT(*) FROM offline_queue WHERE id = 'boot-old'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n == 0)
                .unwrap_or(false),
            Err(_) => false,
        }
    })
    .await;
    assert!(
        pruned,
        "the loop's immediate first cycle must prune a boot-time backlog, \
         not wait for the hourly tick"
    );
    let conn = db.lock().await;
    let recent: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = 'boot-recent'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        recent, 1,
        "the first cycle must not over-delete recent rows"
    );
}

/// A failing stock-movement archive must not block offline-queue
/// retention: the two subsystems share a cycle, not a fate. With the
/// archive's table gone the archive errors, and the old queue row is
/// still pruned in the same cycle.
#[serial(pg_rls_cutover)]
#[test]
fn prune_queue_retention_survives_a_failing_stock_archive() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
         VALUES ('old-1', 'act', '{}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, 't1', 1);
         DROP TABLE stock_movements;",
    )
    .unwrap();

    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));

    let conn = db.blocking_lock();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 0,
        "queue retention must proceed even when the stock archive fails"
    );
}

/// A batch delete that fails (here `offline_queue` is a view: readable,
/// not deletable) ends the cycle with the rows still present — the
/// failure is surfaced by retention visibly not advancing, and the
/// daemon task survives to retry next hour instead of panicking.
#[serial(pg_rls_cutover)]
#[test]
fn prune_cycle_survives_a_failing_batch_delete() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "ALTER TABLE offline_queue RENAME TO offline_queue_real;
         CREATE VIEW offline_queue AS SELECT * FROM offline_queue_real;
         INSERT INTO offline_queue_real (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
         VALUES ('old-1', 'act', '{}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, 't1', 1);",
    )
    .unwrap();

    let db = Arc::new(Mutex::new(conn));
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(run_prune_cycle(&db));

    let conn = db.blocking_lock();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM offline_queue_real", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 1,
        "a failed batch delete must leave the row for the next cycle, \
         not claim it pruned"
    );
}

/// A pool whose every checkout fails fast: nothing listens on port 1
/// (same construction as main_tests::unreachable_pg_pool).
fn unreachable_pg_pool() -> deadpool_postgres::Pool {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .expect("valid unreachable URL");
    let manager = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(Some(Duration::from_secs(2)))
        .create_timeout(Some(Duration::from_secs(2)))
        .build()
        .expect("unreachable pool build")
}

/// The PG cycle fails closed when it cannot acquire a connection: the
/// error names the acquire step so the loop logs a failed cycle and
/// retries next tick, instead of an unscoped/empty sweep reporting Ok.
#[tokio::test]
async fn pg_prune_cycle_fails_closed_when_no_connection_can_be_acquired() {
    let err = run_prune_cycle_pg(&unreachable_pg_pool())
        .await
        .expect_err("an unreachable database must fail the cycle, not pass it");
    assert!(
        err.contains("failed to acquire connection"),
        "the error must name the acquire step, got: {err}"
    );
}

/// The Postgres loop likewise runs a cycle immediately on start.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_prune_loop_runs_a_cycle_immediately_on_start() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 4, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG prune loop test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-prune-loop-{}", uuid::Uuid::now_v7());
    let recent = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
                 VALUES
                 ($1, 'act', '{}', 'pending', 0, NULL, '2025-01-01T00:00:00Z', NULL, $3, 1),
                 ($2, 'act', '{}', 'pending', 0, NULL, $4, NULL, $3, 1)",
                &[
                    &format!("boot-old-{tenant}"),
                    &format!("boot-recent-{tenant}"),
                    &tenant,
                    &recent,
                ],
            )
            .await
            .unwrap();
    }

    start_prune_loop_pg(pool.clone());

    // Poll the database (the spawned loop owns no handle to await).
    let mut pruned = false;
    for _ in 0..150 {
        let client = pool.get().await.unwrap();
        let row = client
            .query_one(
                "SELECT COUNT(*)::BIGINT FROM offline_queue WHERE tenant_id = $1 AND id LIKE 'boot-old-%'",
                &[&tenant],
            )
            .await
            .unwrap();
        if row.get::<_, i64>(0) == 0 {
            pruned = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        pruned,
        "the PG loop's immediate first cycle must prune a boot-time backlog"
    );
    let client = pool.get().await.unwrap();
    let recent_rows: i64 = client
        .query_one(
            "SELECT COUNT(*)::BIGINT FROM offline_queue WHERE tenant_id = $1 AND id LIKE 'boot-recent-%'",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(recent_rows, 1, "the first cycle must not over-delete");
    client
        .execute("DELETE FROM offline_queue WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
}

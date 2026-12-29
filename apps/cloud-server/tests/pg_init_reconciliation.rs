//! PostgreSQL init-time verification of the C38 pre-index reconciliation and
//! the C46 table backfills.
//!
//! C46: the generator drops every DML statement in the migration chain, so six
//! backfills the SQLite chain performed never reached an EXISTING PostgreSQL
//! database. C46 measured all six and ported the ONE that unambiguously
//! matters — 20260910_memo_child_tenant_id.sql — because memo_recipients has a
//! live PG writer (crates/kasirmu-api/src/pg/memos.rs:241, the memo fan-out) AND is
//! in RLS_TABLES, so its tenant_id is a live isolation key: a pre-migration row
//! carries the DEFAULT 'default' and is invisible to the correct tenant. The
//! other five are recorded as unmatterable in the RECONCILIATIONS comment,
//! each with its reason.
//!
//! The SQLite migration 20261011_open_shift_uniqueness.sql closes every open
//! shift but the newest for a user BEFORE it creates
//! idx_shifts_open_per_user, so the CREATE cannot fail on a database that
//! already holds a duplicate. Its own header says why the halves must travel
//! together: "the index without its reconciliation is exactly the
//! startup-bricking shape this file exists to prevent".
//!
//! The generator drops every DML statement in the migration chain (measured:
//! the generated PG file contained ZERO UPDATE statements while seven
//! migrations carry one), so the PG twin carried the bare index and a
//! PostgreSQL database holding two open shifts for one user FAILED AT INIT.
//! C38 added PRE_INDEX_RECONCILIATIONS to emit the repair first; this test is
//! the evidence its verified_by field names.
//!
//! Both directions, because one alone is worthless here:
//!
//! * a fresh database initialised from the generated file carries the index
//!   (the reconciliation is a guarded no-op where there is nothing to close);
//! * a database SEEDED with two open shifts for one user initialises
//!   successfully AND the older row is actually closed — the strong form,
//!   since a fresh database has no duplicate to prove the UPDATE ran on.
//!
//! House standard: a reachable run prints a PROVEN line and no skip line; the
//! control run against a dead port prints the skip line instead.
//!
//! Isolation: one throwaway database per test (oz_init_recon_test_%), never
//! the shared schema, roles, RLS or rls-cutover.sql.

/// Connect to the admin database, or None when PostgreSQL is unreachable.
/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn admin_client() -> Option<(tokio_postgres::Client, tokio_postgres::Config)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = url.parse::<tokio_postgres::Config>().ok()?;
    let (client, connection) = config.connect(tokio_postgres::NoTls).await.ok()?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Some((client, config))
}

/// Create an EMPTY throwaway database (no schema applied) and return a client.
///
/// Deliberately not applying PG_INIT here: each test decides when to run it,
/// because the point is to seed rows BEFORE init and prove init still works.
async fn empty_throwaway_db() -> Option<(tokio_postgres::Client, String)> {
    let (admin, config) = admin_client().await?;

    if let Ok(rows) = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE 'oz_init_recon_test_%'",
            &[],
        )
        .await
    {
        for row in rows {
            let name: String = row.get(0);
            let _ = admin
                .batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE);"))
                .await;
        }
    }

    let db_name = format!(
        "oz_init_recon_test_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    if admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
        .is_err()
    {
        eprintln!("SKIP: could not CREATE DATABASE {db_name} (insufficient privileges?)");
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let mut db_config = config;
    db_config.dbname(&db_name);
    let (client, connection) = db_config.connect(tokio_postgres::NoTls).await.ok()?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Some((client, db_name))
}

async fn drop_throwaway(db_name: &str) {
    if let Some((admin, _)) = admin_client().await {
        let _ = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
            .await;
    }
}

/// Does the guard index exist in this database?
async fn index_exists(client: &tokio_postgres::Client) -> bool {
    client
        .query_one(
            "SELECT COUNT(*) FROM pg_indexes WHERE schemaname = 'public' AND indexname = 'idx_shifts_open_per_user'",
            &[],
        )
        .await
        .expect("pg_indexes query")
        .get::<_, i64>(0)
        > 0
}

/// (1) A fresh database initialised from the generated file carries the index.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_on_a_fresh_database_creates_the_open_shift_index() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!("SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the fresh-init case");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must apply to a fresh database");

    assert!(
        index_exists(&client).await,
        "the guard index must exist after a fresh init"
    );

    eprintln!("PROVEN: fresh PG init carries idx_shifts_open_per_user");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}

/// (2) THE STRONG FORM: seed the duplicate, then init — which must SUCCEED and
/// actually CLOSE the older open shift.
///
/// Before C38 this init failed outright: the generated file created the unique
/// index with no preceding repair.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_survives_and_reconciles_a_seeded_duplicate_open_shift() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!("SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the duplicate case");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // Seed the PRE-C38 state by hand: just enough schema for two open shifts to
    // coexist, which is what a PostgreSQL database written by any other means
    // (a console session, a repair script, a migration) could hold. The index
    // does not exist yet, so both rows are accepted.
    client
        .batch_execute(
            "CREATE TABLE shifts (
                 id                    TEXT PRIMARY KEY,
                 user_id               TEXT NOT NULL,
                 terminal_id           TEXT,
                 opened_at             TEXT NOT NULL,
                 closed_at             TEXT,
                 opening_balance_minor BIGINT NOT NULL DEFAULT 0,
                 closing_balance_minor BIGINT,
                 expected_cash_minor   BIGINT,
                 cash_difference_minor BIGINT,
                 total_sales_minor     BIGINT NOT NULL DEFAULT 0,
                 total_cash_minor      BIGINT NOT NULL DEFAULT 0,
                 total_card_minor      BIGINT NOT NULL DEFAULT 0,
                 total_other_minor     BIGINT NOT NULL DEFAULT 0,
                 total_voids_minor     BIGINT NOT NULL DEFAULT 0,
                 total_refunds_minor   BIGINT NOT NULL DEFAULT 0,
                 notes                 TEXT NOT NULL DEFAULT '',
                 status                TEXT NOT NULL DEFAULT 'open',
                 created_at            TEXT NOT NULL DEFAULT '',
                 updated_at            TEXT NOT NULL DEFAULT '',
                 total_payouts_minor   BIGINT NOT NULL DEFAULT 0
             );
             INSERT INTO shifts (id, user_id, opened_at, notes, status)
             VALUES ('shift-old', 'user-dup', '2026-01-01T08:00:00.000Z', '', 'open'),
                    ('shift-new', 'user-dup', '2026-01-01T12:00:00.000Z', '', 'open');",
        )
        .await
        .expect("seed the duplicate-open-shift state");

    // THE ASSERTION THAT WOULD HAVE FAILED BEFORE C38: init must succeed.
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect(
            "PG_INIT must succeed on a database holding two open shifts for one user —              the pre-index reconciliation is what makes the unique index applicable",
        );

    assert!(
        index_exists(&client).await,
        "the guard index must now exist"
    );

    // The reconciliation RAN: the older row is closed, the newest survives.
    let closed: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM shifts WHERE id = 'shift-old' AND status = 'closed'",
            &[],
        )
        .await
        .expect("query the reconciled row")
        .get(0);
    assert_eq!(
        closed, 1,
        "the older duplicate must be CLOSED by the reconciliation"
    );
    let note: String = client
        .query_one("SELECT notes FROM shifts WHERE id = 'shift-old'", &[])
        .await
        .expect("read the reconciliation note")
        .get(0);
    assert!(
        note.contains("auto-closed: duplicate open shift"),
        "the reconciliation must stamp its own note, got: {note:?}"
    );
    let survivor: String = client
        .query_one("SELECT id FROM shifts WHERE status = 'open'", &[])
        .await
        .expect("exactly one open shift must remain")
        .get(0);
    assert_eq!(
        survivor, "shift-new",
        "the MOST RECENTLY opened row survives"
    );

    eprintln!("PROVEN: seeded duplicate reconciled by PG init (index created, older row closed)");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}
/// C46 STRONG FORM: a pre-migration `memo_recipients` row (tenant_id still at
/// its DEFAULT 'default') must be repaired to its owning memo's tenant by
/// PG_INIT.
///
/// This is the only one of the six C46 backfills with a live PostgreSQL writer
/// AND RLS membership, so it is the only one where the missing port is a real
/// isolation defect rather than dormant surface: the row belongs to a
/// non-default tenant but carries 'default', and RLS filters on tenant_id.
///
/// Seeding the pre-migration state is the point. A fresh database has no such
/// row, so asserting a no-op would prove nothing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_backfills_a_pre_migration_memo_recipient_tenant() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!(
            "SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the memo backfill case"
        );
        return;
    };

    // The pre-migration shape: memo_recipients WITHOUT tenant_id, holding a row
    // that belongs to tenant 'acme'. Enough of the surrounding schema for the
    // backfill's join to resolve; PG_INIT then converges everything else.
    client
        .batch_execute(
            "CREATE TABLE terminals (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 device_id TEXT NOT NULL UNIQUE
             );
             CREATE TABLE memos (
                 id         TEXT PRIMARY KEY,
                 tenant_id  TEXT NOT NULL,
                 title      TEXT NOT NULL,
                 body       TEXT NOT NULL
             );
             CREATE TABLE memo_recipients (
                 id              TEXT PRIMARY KEY,
                 memo_id         TEXT NOT NULL,
                 terminal_id     TEXT NOT NULL,
                 delivery_status TEXT NOT NULL DEFAULT 'pending',
                 UNIQUE (memo_id, terminal_id)
             );
             INSERT INTO terminals (id, name, device_id) VALUES ('term-1', 'T1', 'dev-1');
             INSERT INTO memos (id, tenant_id, title, body)
             VALUES ('memo-1', 'acme', 'Closing', 'Count the drawer');
             INSERT INTO memo_recipients (id, memo_id, terminal_id)
             VALUES ('rec-1', 'memo-1', 'term-1');",
        )
        .await
        .expect("seed the pre-migration memo_recipients state");

    // PG_INIT must apply (it adds tenant_id via the column reconciliation) and
    // the backfill must repair the row.
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must apply over the pre-migration memo_recipients table");

    let tenant: String = client
        .query_one(
            "SELECT tenant_id FROM memo_recipients WHERE id = 'rec-1'",
            &[],
        )
        .await
        .expect("the recipient row must survive the migration")
        .get(0);
    assert_eq!(
        tenant, "acme",
        "the backfill must stamp the OWNING memo's tenant, not the 'default' column default — a 'default' here hides the row from its real tenant under RLS"
    );

    eprintln!("PROVEN: pre-migration memo_recipients row backfilled to its memo tenant");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}

/// PG-MIGRATION-CANNOT-CONVERGE-A-FLAG-TYPE-01: a database provisioned by an
/// earlier schema generation keeps BOOLEAN 0/1 flags (and TIMESTAMPTZ
/// timestamps) because CREATE TABLE IF NOT EXISTS is inert for existing
/// tables and the column reconciliation only ever ADDED columns. The three
/// tax_rates partial indexes then compare a boolean to the integer 1,
/// SQLSTATE 42883, and the whole batch_execute rolls back: the service
/// cannot boot on its own existing database, while CI (fresh Postgres
/// service) can never see it.
///
/// Seed that legacy generation -- boolean flags with boolean defaults, a
/// partial index whose predicate reads the boolean (which also blocks a
/// bare ALTER COLUMN TYPE), timestamptz timestamps with a now() default --
/// then init. Init must converge the TYPES, preserve the values as 1/0 and
/// ISO-8601 UTC text, restore the declared defaults, create the declared
/// partial indexes, and be idempotent on a second apply.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_converges_legacy_boolean_flags_and_timestamptz_columns() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!(
            "SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the legacy flag-type case"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    client
        .batch_execute(
            "CREATE TABLE tax_rates (
                 id           TEXT PRIMARY KEY,
                 name         TEXT NOT NULL,
                 rate_bps     BIGINT NOT NULL DEFAULT 0,
                 is_default   BOOLEAN NOT NULL DEFAULT false,
                 is_inclusive BOOLEAN NOT NULL DEFAULT false,
                 created_at   TIMESTAMPTZ,
                 updated_at   TIMESTAMPTZ
             );
             CREATE UNIQUE INDEX idx_legacy_tax_default_name
                 ON tax_rates(name) WHERE is_default = true;
             INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at)
             VALUES ('tax-default', 'VAT', 1100, true, true, '2026-01-02T03:04:05.678Z'),
                    ('tax-other', 'Zero', 0, false, false, NULL);
             CREATE TABLE products (
                 id           TEXT PRIMARY KEY,
                 sku          TEXT UNIQUE,
                 name         TEXT NOT NULL,
                 is_active    BOOLEAN NOT NULL DEFAULT true,
                 track_serial BOOLEAN NOT NULL DEFAULT false,
                 created_at   TIMESTAMPTZ
             );
             INSERT INTO products (id, sku, name, is_active, track_serial, created_at)
             VALUES ('prod-on', 'SKU-ON', 'On', true, true, '2026-02-03T04:05:06.789Z'),
                    ('prod-off', 'SKU-OFF', 'Off', false, false, NULL);
             CREATE TABLE users (
                 id         TEXT PRIMARY KEY,
                 username   TEXT UNIQUE NOT NULL,
                 is_active  BOOLEAN NOT NULL DEFAULT true,
                 created_at TIMESTAMPTZ
             );
             INSERT INTO users (id, username, is_active, created_at)
             VALUES ('user-1', 'legacy-user', true, '2026-03-04T05:06:07.890Z');
             CREATE TABLE offline_queue (
                 id         TEXT PRIMARY KEY,
                 action     TEXT NOT NULL,
                 payload    TEXT NOT NULL,
                 status     TEXT NOT NULL DEFAULT 'pending',
                 created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
                 synced_at  TIMESTAMPTZ
             );
             INSERT INTO offline_queue (id, action, payload, created_at, synced_at)
             VALUES ('oq-1', 'sale.create', '{}', '2026-04-05T06:07:08.901Z', NULL);",
        )
        .await
        .expect("seed the legacy boolean/timestamptz generation");

    // THE ASSERTION THAT FAILED BEFORE THE FIX: init died here with
    // `operator does not exist: boolean = integer` at the partial indexes.
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect(
            "PG_INIT must converge a legacy boolean-flag database, not die on boolean = integer",
        );

    // Types converged to the declared generation.
    let types: Vec<(String, String, String)> = client
        .query(
            "SELECT table_name, column_name, data_type FROM information_schema.columns
              WHERE table_schema = 'public'
                AND (table_name, column_name) IN (
                    ('tax_rates','is_default'), ('tax_rates','is_inclusive'),
                    ('tax_rates','created_at'), ('products','is_active'),
                    ('products','track_serial'), ('products','created_at'),
                    ('users','is_active'), ('users','created_at'),
                    ('offline_queue','created_at'), ('offline_queue','synced_at'))
              ORDER BY table_name, column_name",
            &[],
        )
        .await
        .expect("column type query")
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        types,
        vec![
            ("offline_queue".into(), "created_at".into(), "text".into()),
            ("offline_queue".into(), "synced_at".into(), "text".into()),
            ("products".into(), "created_at".into(), "text".into()),
            ("products".into(), "is_active".into(), "bigint".into()),
            ("products".into(), "track_serial".into(), "bigint".into()),
            ("tax_rates".into(), "created_at".into(), "text".into()),
            ("tax_rates".into(), "is_default".into(), "bigint".into()),
            ("tax_rates".into(), "is_inclusive".into(), "bigint".into()),
            ("users".into(), "created_at".into(), "text".into()),
            ("users".into(), "is_active".into(), "bigint".into()),
        ],
        "every legacy boolean/timestamptz column must converge to the declared type"
    );

    // Values preserved: true -> 1, false -> 0, timestamps as ISO-8601 UTC
    // text (the declared TEXT generation's format), NULL stays NULL.
    let tax: (i64, i64, String) = {
        let row = client
            .query_one(
                "SELECT is_default, is_inclusive, created_at FROM tax_rates WHERE id = 'tax-default'",
                &[],
            )
            .await
            .expect("read converged tax row");
        (row.get(0), row.get(1), row.get(2))
    };
    assert_eq!(tax, (1, 1, "2026-01-02T03:04:05.678Z".to_string()));
    let tax_other: (i64, Option<String>) = {
        let row = client
            .query_one(
                "SELECT is_default, created_at FROM tax_rates WHERE id = 'tax-other'",
                &[],
            )
            .await
            .expect("read converged non-default tax row");
        (row.get(0), row.get(1))
    };
    assert_eq!(tax_other, (0, None), "false -> 0 and NULL must stay NULL");
    let prod: (i64, i64) = {
        let row = client
            .query_one(
                "SELECT is_active, track_serial FROM products WHERE id = 'prod-on'",
                &[],
            )
            .await
            .expect("read converged product row");
        (row.get(0), row.get(1))
    };
    assert_eq!(prod, (1, 1));
    let oq_created: String = client
        .query_one(
            "SELECT created_at FROM offline_queue WHERE id = 'oq-1'",
            &[],
        )
        .await
        .expect("read converged offline_queue row")
        .get(0);
    assert_eq!(oq_created, "2026-04-05T06:07:08.901Z");

    // Declared defaults restored (the boolean true/false and now()
    // defaults cannot survive the type change): a fresh insert that omits
    // the flag gets the declared 0/1, not an error.
    client
        .batch_execute(
            "INSERT INTO tax_rates (id, name, rate_bps) VALUES ('tax-new', 'New', 500);
             INSERT INTO products (id, sku, name) VALUES ('prod-new', 'SKU-NEW', 'New');
             INSERT INTO offline_queue (id, action, payload) VALUES ('oq-new', 'x', '{}');",
        )
        .await
        .expect("inserts relying on declared defaults must work after convergence");
    let defaults: (i64, i64) = {
        let row = client
            .query_one(
                "SELECT (SELECT is_default FROM tax_rates WHERE id = 'tax-new'),
                        (SELECT is_active FROM products WHERE id = 'prod-new')",
                &[],
            )
            .await
            .expect("read defaulted rows");
        (row.get(0), row.get(1))
    };
    assert_eq!(
        defaults,
        (0, 1),
        "declared flag defaults, not the legacy boolean ones"
    );

    // The declared partial indexes exist; the legacy predicate index that
    // blocked the type change is gone (dropped with a WARNING, never kept
    // as a boolean predicate over a bigint column).
    let index_names: Vec<String> = client
        .query(
            "SELECT indexname FROM pg_indexes WHERE schemaname = 'public'
              AND indexname IN ('idx_tax_rates_default_tenant_global',
                                'idx_tax_rates_default_entity',
                                'idx_tax_rates_default_location',
                                'idx_legacy_tax_default_name')
              ORDER BY indexname",
            &[],
        )
        .await
        .expect("index query")
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(
        index_names,
        vec![
            "idx_tax_rates_default_entity".to_string(),
            "idx_tax_rates_default_location".to_string(),
            "idx_tax_rates_default_tenant_global".to_string(),
        ]
    );

    // Idempotent: a converged database re-applies cleanly (every boot does).
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must be idempotent on the converged database");

    eprintln!(
        "PROVEN: legacy boolean flags + timestamptz columns converged by PG init (values, defaults, partial indexes, idempotent)"
    );
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}

/// Boolean B slice 3: a pre-existing PG database whose boolean columns
/// carry no CHECK (the generation before 20261229) converges at init:
/// corrupt rows repair fail-closed to 0 (logged via RAISE NOTICE in the
/// generated block), the named constraint lands, and a second init is a
/// no-op rather than a duplicate constraint.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_converges_boolean_check_constraints_and_repairs_corrupt_rows() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!(
            "SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the boolean CHECK case"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // Pre-existing tables in the declared BIGINT generation but WITHOUT
    // the boolean CHECKs, holding corrupt 2/-1 rows beside legit 1s.
    client
        .batch_execute(
            "CREATE TABLE products (
                 id TEXT PRIMARY KEY, sku TEXT NOT NULL, name TEXT NOT NULL,
                 is_active BIGINT NOT NULL DEFAULT 1,
                 track_serial BIGINT NOT NULL DEFAULT 0
             );
             INSERT INTO products (id, sku, name, is_active, track_serial) VALUES
                 ('prod-corrupt', 'SKU-C', 'Corrupt', 2, -1),
                 ('prod-legit', 'SKU-L', 'Legit', 1, 1);
             CREATE TABLE locations (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL,
                 is_primary BIGINT NOT NULL DEFAULT 0
             );
             INSERT INTO locations (id, name, is_primary) VALUES
                 ('loc-corrupt', 'Corrupt', 2),
                 ('loc-primary', 'Primary', 1);
             CREATE TABLE tax_rates (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, rate_bps BIGINT NOT NULL,
                 is_default BIGINT NOT NULL DEFAULT 0,
                 is_inclusive BIGINT NOT NULL DEFAULT 0,
                 is_active BIGINT NOT NULL DEFAULT 1
             );
             INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active) VALUES
                 ('tax-corrupt', 'Corrupt', 500, -1, 2, 7),
                 ('tax-default', 'Default', 500, 1, 0, 1);",
        )
        .await
        .expect("seed pre-Boolean-B tables with corrupt boolean rows");

    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must converge boolean CHECKs on a pre-existing database");

    // Corrupt rows repaired fail-closed to 0; legit 1s untouched.
    let repaired: (i64, i64, i64, i64, i64, i64) = {
        let row = client
            .query_one(
                "SELECT (SELECT is_active FROM products WHERE id = 'prod-corrupt'),
                        (SELECT track_serial FROM products WHERE id = 'prod-corrupt'),
                        (SELECT is_primary FROM locations WHERE id = 'loc-corrupt'),
                        (SELECT is_default FROM tax_rates WHERE id = 'tax-corrupt'),
                        (SELECT is_inclusive FROM tax_rates WHERE id = 'tax-corrupt'),
                        (SELECT is_active FROM tax_rates WHERE id = 'tax-corrupt')",
                &[],
            )
            .await
            .expect("read repaired rows");
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
            row.get(5),
        )
    };
    assert_eq!(repaired, (0, 0, 0, 0, 0, 0), "corrupt booleans repair to 0");
    let legit: (i64, i64, i64) = {
        let row = client
            .query_one(
                "SELECT (SELECT is_active FROM products WHERE id = 'prod-legit'),
                        (SELECT is_primary FROM locations WHERE id = 'loc-primary'),
                        (SELECT is_default FROM tax_rates WHERE id = 'tax-default')",
                &[],
            )
            .await
            .expect("read legit rows");
        (row.get(0), row.get(1), row.get(2))
    };
    assert_eq!(legit, (1, 1, 1), "legit boolean 1s survive convergence");

    // Named constraints landed exactly once per converged column.
    let constraints: Vec<String> = client
        .query(
            "SELECT conname FROM pg_constraint
              WHERE conname LIKE 'chk_%_boolean' ORDER BY conname",
            &[],
        )
        .await
        .expect("constraint query")
        .iter()
        .map(|r| r.get(0))
        .collect();
    for expected in [
        "chk_locations_is_primary_boolean",
        "chk_products_is_active_boolean",
        "chk_products_track_serial_boolean",
        "chk_tax_rates_is_active_boolean",
        "chk_tax_rates_is_default_boolean",
        "chk_tax_rates_is_inclusive_boolean",
    ] {
        assert_eq!(
            constraints.iter().filter(|c| *c == expected).count(),
            1,
            "{expected} must exist exactly once, got {constraints:?}"
        );
    }

    // The CHECK now refuses corrupt writes, naming the constraint.
    let err = client
        .execute(
            "UPDATE products SET is_active = 2 WHERE id = 'prod-legit'",
            &[],
        )
        .await
        .expect_err("CHECK must refuse is_active = 2 after convergence");
    assert!(
        err.to_string().contains("chk_products_is_active_boolean")
            || format!("{err:?}").contains("chk_products_is_active_boolean"),
        "refusal must name the constraint, got: {err}"
    );

    // The repair-log twin exists in PG (empty: PG repairs log via NOTICE).
    let log_rows: i64 = client
        .query_one("SELECT COUNT(*) FROM boolean_repair_log", &[])
        .await
        .expect("boolean_repair_log must exist in the PG twin")
        .get(0);
    assert_eq!(log_rows, 0);

    // Idempotent: second init adds no duplicate constraint.
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must be idempotent on the converged database");
    let after: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM pg_constraint WHERE conname = 'chk_products_is_active_boolean'",
            &[],
        )
        .await
        .expect("constraint recount")
        .get(0);
    assert_eq!(after, 1, "second init must not duplicate the constraint");

    eprintln!(
        "PROVEN: PG boolean CHECK convergence repairs corrupt rows to 0, lands named constraints once, refuses 2, idempotent"
    );
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}

/// Boolean B slice 3, fresh side: CREATE TABLE declares the CHECK
/// unnamed, so the convergence guard must recognise that equivalent on
/// the second boot instead of adding a duplicate named constraint.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_init_fresh_boolean_checks_do_not_duplicate_on_second_boot() {
    let Some((client, db_name)) = empty_throwaway_db().await else {
        eprintln!(
            "SKIP: PostgreSQL unreachable — set OZ_TEST_PG_URL to run the fresh boolean CHECK case"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    for boot in 1..=2 {
        client
            .batch_execute(kasirmu_core::migrations::PG_INIT)
            .await
            .unwrap_or_else(|e| panic!("PG_INIT boot {boot} on a fresh database: {e}"));
    }
    let named: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM pg_constraint WHERE conname LIKE 'chk_%_boolean'",
            &[],
        )
        .await
        .expect("named constraint count")
        .get(0);
    assert_eq!(
        named, 0,
        "fresh databases carry the unnamed CREATE TABLE CHECK; convergence must not add named duplicates"
    );
    let err = client
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, is_active) VALUES ('p-bad', 'SKU-BAD', 'Bad', 100, 'IDR', 2)",
            &[],
        )
        .await
        .expect_err("fresh CHECK must refuse is_active = 2");
    assert_eq!(
        err.as_db_error().map(|e| e.code().code()),
        Some("23514"),
        "refusal must be check_violation (23514), got: {err:?}"
    );

    eprintln!("PROVEN: fresh PG boolean CHECKs survive second boot without named duplicates");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway(&db_name).await;
}

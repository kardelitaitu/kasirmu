//! Unit tests for the migrate_sqlite_to_pg bin, relocated from the bin
//! root's inline mod-tests per the house test-file rule (13-09-26 split).
//! Resolves the crate root through the glob import below.

use super::*;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Create an isolated throwaway database and return its `(url, name)`.
///
/// Both PG tests here used to point `connect_postgres` at the **shared base**
/// database, and `connect_postgres` applies the whole `PG_INIT` on every connect
/// (`schema.rs:41`-`:44`). `PG_INIT` carries `AccessExclusiveLock` DDL, so two
/// parallel test binaries applying it to one database deadlock each other — which
/// is not a new discovery: this repo already names it at
/// `apps/cloud-server/src/sync_store_tests.rs:12-14` ("isolated database to avoid AccessExclusiveLock
/// deadlocks from concurrent PG_INIT DDL on the shared base DB") and works around
/// it at `apps/cloud-server/src/db_tests.rs:764-767`, where the admin connection deliberately passes
/// `apply_schema = false` because "concurrent catalog DDL across parallel PG test
/// binaries is a flake source". This mirrors that established fix; the migration
/// bin is simply the one place it never reached.
///
/// Caller must release the database with [`drop_throwaway_pg_db`].
async fn throwaway_pg_db() -> Option<(String, String)> {
    use std::str::FromStr;
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).ok()?;
    let admin_mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin_pool = deadpool_postgres::Pool::builder(admin_mgr)
        .max_size(2)
        .build()
        .ok()?;
    let admin = admin_pool.get().await.ok()?;

    // Reclaim databases left behind by a crashed run of either test.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE 'oz_migrate_test_%'",
            &[],
        )
        .await
        .ok()?
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    for d in &stale {
        let _ = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await;
    }

    // `.simple()` (hex, no hyphens) for the reason recorded at
    // `sync_store_tests.rs:42`-`:44`: the name is interpolated as an unquoted
    // identifier, and UUID `Display` hyphens turn `CREATE DATABASE` into a syntax
    // error that "silently skipped every sync-store PG test". Same trap here.
    let db_name = format!(
        "oz_migrate_test_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
        .ok()?;
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(admin_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Swap the path segment, preserving any query string (e.g. `?sslmode=`).
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url.as_str(), None),
    };
    let (head, _old_db) = base.rsplit_once('/')?;
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    Some((db_url, db_name))
}

/// Drop a database created by [`throwaway_pg_db`]. Best-effort: a leaked
/// database is a disk problem, not a wrong test result, and the next run's
/// stale sweep in [`throwaway_pg_db`] reclaims it.
async fn drop_throwaway_pg_db(db_name: &str) {
    use std::str::FromStr;
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Ok(config) = tokio_postgres::Config::from_str(&url) else {
        return;
    };
    let admin_mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let Ok(admin_pool) = deadpool_postgres::Pool::builder(admin_mgr)
        .max_size(1)
        .build()
    else {
        return;
    };
    let Ok(client) = admin_pool.get().await else {
        return;
    };
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

fn sqlite_with_data() -> (tempfile::TempDir, PathBuf) {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("kasir.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE tenant_plans (
                 tenant_id TEXT PRIMARY KEY,
                 plan      TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );
             CREATE TABLE settings (
                 key        TEXT PRIMARY KEY,
                 value      TEXT NOT NULL DEFAULT '',
                 updated_at TEXT NOT NULL
             );
             INSERT INTO tenant_plans VALUES ('tenant-a', 'pro', '2026-01-01T00:00:00Z');
             INSERT INTO tenant_plans VALUES ('tenant-b', 'free', '2026-01-02T00:00:00Z');
             INSERT INTO settings VALUES ('store.name', 'Migrate Store', '2026-01-03T00:00:00Z');",
    )
    .unwrap();
    (dir, path)
}

#[test]
fn fnv1a_is_stable() {
    assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    // XOR of two fragment hashes is order-independent.
    let a = fnv1a("x") ^ fnv1a("y");
    let b = fnv1a("y") ^ fnv1a("x");
    assert_eq!(a, b);
}

#[test]
fn sqlite_rows_checksum_matches_readback() {
    let (_dir, path) = sqlite_with_data();
    let conn = Connection::open(&path).unwrap();
    let rows = read_sqlite_rows(&conn, "tenant_plans").unwrap();
    assert_eq!(rows.len(), 2);
    let checksum: u64 = rows
        .iter()
        .map(|r| fnv1a(&r.checksum_fragment()))
        .fold(0u64, |acc, h| acc ^ h);
    assert_ne!(checksum, 0);
    // The checksum is deterministic across reads.
    let rows2 = read_sqlite_rows(&conn, "tenant_plans").unwrap();
    let checksum2: u64 = rows2
        .iter()
        .map(|r| fnv1a(&r.checksum_fragment()))
        .fold(0u64, |acc, h| acc ^ h);
    assert_eq!(checksum, checksum2);
}

#[test]
fn topo_sort_orders_fk_children_after_parents() {
    let tables = vec![
        "sale_lines".to_string(),
        "sales".to_string(),
        "products".to_string(),
        "users".to_string(),
    ];
    let edges = vec![
        ("sale_lines".to_string(), "sales".to_string()),
        ("sale_lines".to_string(), "products".to_string()),
        ("sales".to_string(), "users".to_string()),
    ];
    let order = topo_sort(&tables, &edges);
    let pos = |t: &str| order.iter().position(|x| x == t).unwrap();
    assert!(
        pos("sales") < pos("sale_lines"),
        "sale_lines after sales: {order:?}"
    );
    assert!(
        pos("products") < pos("sale_lines"),
        "sale_lines after products: {order:?}"
    );
    assert!(pos("users") < pos("sales"), "sales after users: {order:?}");
    // Cycle fallback preserves the configured order.
    let cyclic = vec!["a".to_string(), "b".to_string()];
    let edges = vec![
        ("a".to_string(), "b".to_string()),
        ("b".to_string(), "a".to_string()),
    ];
    assert_eq!(topo_sort(&cyclic, &edges), cyclic);
}

/// Integration test: migrate a SQLite DB into a live Postgres and verify
/// row counts + checksums. Skips when Postgres is unreachable.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_migrate_and_verify() {
    let (db_url, db_name) = match throwaway_pg_db().await {
        Some(v) => v,
        None => {
            eprintln!("PG migration integration test skipped: cannot create throwaway DB");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let pool = match connect_postgres(&db_url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG migration integration test skipped: {e}");
            drop_throwaway_pg_db(&db_name).await;
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-migrate-test-{}", uuid::Uuid::now_v7());
    let tenant_a = format!("{ns}-a");
    let tenant_b = format!("{ns}-b");
    let store_key = format!("{ns}-store");

    // Seed a second SQLite DB whose tenant/settings rows are namespaced.
    let dir2 = kasirmu_test_support::tempdir();
    let path2 = dir2.path().join("kasir.db");
    {
        let conn = Connection::open(&path2).unwrap();
        conn.execute_batch(&format!(
                "CREATE TABLE tenant_plans (
                     tenant_id TEXT PRIMARY KEY,
                     plan      TEXT NOT NULL,
                     updated_at TEXT NOT NULL
                 );
                 CREATE TABLE settings (
                     key        TEXT PRIMARY KEY,
                     value      TEXT NOT NULL DEFAULT '',
                     updated_at TEXT NOT NULL
                 );
                 INSERT INTO tenant_plans VALUES ('{tenant_a}', 'pro', '2026-02-01T00:00:00Z');
                 INSERT INTO tenant_plans VALUES ('{tenant_b}', 'free', '2026-02-02T00:00:00Z');
                 INSERT INTO settings VALUES ('{store_key}', 'Migrated Store', '2026-02-03T00:00:00Z');",
            ))
            .unwrap();
    }

    // Clean any rows left by previous (possibly crashed) runs of this
    // test, then run the migration.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "DELETE FROM tenant_plans WHERE tenant_id LIKE 'pg-migrate-test-%'",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM settings WHERE key LIKE 'pg-migrate-test-%'",
                &[],
            )
            .await
            .unwrap();
    }

    // Direct call: connect + copy (bypasses env parsing). The built-in
    // whole-table verification is still not asserted, and the namespaced check
    // below still does the work — but the reason changed. This comment used to
    // read "parallel test binaries share this DB", which was true and is now
    // false: the database belongs to this run alone. So discarding
    // `_copied`/`_tables`/`_failures` is a standing choice rather than a
    // constraint, and `copy_and_verify` can now be asserted on the whole table
    // without another test's rows corrupting the comparison. Left as-is here on
    // purpose — strengthening an assertion is a separate change from fixing the
    // database it runs against, and the two should not share a commit.
    let conn = Connection::open(&path2).unwrap();
    let (_copied, _tables, _failures) = copy_and_verify(
        &pool,
        &conn,
        &["tenant_plans".to_string(), "settings".to_string()],
        500,
        false,
    )
    .await
    .unwrap();

    // Namespaced verification: every seeded row made it with an
    // identical checksum (tenant_id / key is the first column).
    let ns_prefix = format!("{ns}-");
    for table in ["tenant_plans", "settings"] {
        let columns = sqlite_columns(&conn, table).unwrap();
        let src = read_sqlite_rows(&conn, table).unwrap();
        let mut pg = read_pg_rows(&pool, table, &columns).await.unwrap();
        pg.retain(|r| matches!(&r.cells[0], Cell::Text(t) if t.starts_with(&ns_prefix)));
        assert_eq!(pg.len(), src.len(), "{table} row count");
        let src_sum: u64 = src
            .iter()
            .map(|r| fnv1a(&r.checksum_fragment()))
            .fold(0u64, |acc, h| acc ^ h);
        let pg_sum: u64 = pg
            .iter()
            .map(|r| fnv1a(&r.checksum_fragment()))
            .fold(0u64, |acc, h| acc ^ h);
        assert_eq!(pg_sum, src_sum, "{table} checksum");
    }

    // Verify the migrated values round-trip.
    let client = pool.get().await.unwrap();
    let plan: String = client
        .query_one(
            "SELECT plan FROM tenant_plans WHERE tenant_id = $1",
            &[&tenant_a],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(plan, "pro");
    let store: String = client
        .query_one("SELECT value FROM settings WHERE key = $1", &[&store_key])
        .await
        .unwrap()
        .get(0);
    assert_eq!(store, "Migrated Store");

    // Cleanup.
    client
        .execute(
            "DELETE FROM tenant_plans WHERE tenant_id LIKE $1",
            &[&format!("{ns}-%")],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM settings WHERE key LIKE $1",
            &[&format!("{ns}-%")],
        )
        .await
        .unwrap();
    // Release the database. The DELETE blocks here and at the top of this test
    // existed only because the base database outlived the run; they are kept
    // because deleting them would widen this change past the connection itself,
    // and because they cost nothing.
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_pg_db(&db_name).await;
}

/// Volume test: migrate a SQLite DB seeded with the **real** schema
/// (`kasirmu_core::migrations::run`) and 10k+ rows across several tables, then
/// assert every row made it with an identical checksum. Exercises the
/// copy batching and the checksum path at the volume the cutover will
/// actually see. Skips when Postgres is unreachable.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_migrate_large_db() {
    let (db_url, db_name) = match throwaway_pg_db().await {
        Some(v) => v,
        None => {
            eprintln!("PG migration volume test skipped: cannot create throwaway DB");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let pool = match connect_postgres(&db_url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG migration volume test skipped: {e}");
            drop_throwaway_pg_db(&db_name).await;
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-migrate-vol-{}", uuid::Uuid::now_v7());
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("kasir.db");

    // Clean any rows left by previous runs of this test (a crashed run
    // keeps its rows, and `copy_and_verify` compares whole tables), then
    // seed the source DB.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "DELETE FROM offline_queue WHERE tenant_id LIKE 'pg-migrate-vol-%'",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM products WHERE tenant_id LIKE 'pg-migrate-vol-%'",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM settings WHERE key LIKE 'pg-migrate-vol-%'",
                &[],
            )
            .await
            .unwrap();
    }

    {
        let mut conn = Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();

        let now = "2026-03-01T00:00:00Z";
        let tenant = format!("{ns}-default");
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                    .prepare(
                        "INSERT INTO offline_queue \
                         (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority) \
                         VALUES (?1, 'complete_sale', ?2, 'pending', 0, NULL, ?3, NULL, ?4, 1)",
                    )
                    .unwrap();
            for i in 0..10_000 {
                stmt.execute(rusqlite::params![
                    format!("{ns}-q{i:05}"),
                    format!(r#"{{"total":{i}}}"#),
                    now,
                    tenant,
                ])
                .unwrap();
            }
        }
        {
            let mut stmt = tx
                    .prepare(
                        "INSERT INTO products \
                         (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at, \
                          track_serial, product_type, version, cost_minor, store_id, tenant_id, \
                          brand, rack_location, notes, unit, is_active, default_supplier_id, popularity_score) \
                         VALUES (?1, ?2, ?3, ?4, 'USD', ?5, ?5, '', 0, 'retail', 1, 0, NULL, ?6, \
                                 NULL, NULL, NULL, NULL, 1, NULL, 0.0)",
                    )
                    .unwrap();
            for i in 0..300 {
                stmt.execute(rusqlite::params![
                    format!("{ns}-p{i:04}"),
                    format!("{ns}-SKU-{i:04}"),
                    format!("Volume Product {i}"),
                    100 + i as i64,
                    now,
                    tenant,
                ])
                .unwrap();
            }
        }
        {
            let mut stmt = tx
                .prepare("INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)")
                .unwrap();
            for i in 0..100 {
                stmt.execute(rusqlite::params![
                    format!("{ns}-key-{i}"),
                    format!("value-{i}"),
                    now
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    // Migrate the three tables at volume. `copy_and_verify`'s built-in
    // whole-table verification is not asserted here: the shared dev DB
    // is written by parallel test binaries (webhooks, email), so a
    // concurrent row can legitimately appear mid-verify. The definitive
    // check below compares only this run's namespaced rows.
    let conn = Connection::open(&path).unwrap();
    let (copied, tables, _failures) = copy_and_verify(
        &pool,
        &conn,
        &[
            "offline_queue".to_string(),
            "products".to_string(),
            "settings".to_string(),
        ],
        500,
        false,
    )
    .await
    .unwrap();
    assert_eq!(tables, 3);
    assert_eq!(copied, 10_400, "10k queue + 300 products + 100 settings");

    // Namespaced verification: every row this test seeded made it to
    // Postgres with an identical checksum (ids/keys all carry the ns
    // prefix as their first column).
    let ns_prefix = format!("{ns}-");
    for table in ["offline_queue", "products", "settings"] {
        let columns = sqlite_columns(&conn, table).unwrap();
        let src = read_sqlite_rows(&conn, table).unwrap();
        let mut pg = read_pg_rows(&pool, table, &columns).await.unwrap();
        pg.retain(|r| matches!(&r.cells[0], Cell::Text(t) if t.starts_with(&ns_prefix)));
        assert_eq!(pg.len(), src.len(), "{table} row count");
        let src_sum: u64 = src
            .iter()
            .map(|r| fnv1a(&r.checksum_fragment()))
            .fold(0u64, |acc, h| acc ^ h);
        let pg_sum: u64 = pg
            .iter()
            .map(|r| fnv1a(&r.checksum_fragment()))
            .fold(0u64, |acc, h| acc ^ h);
        assert_eq!(pg_sum, src_sum, "{table} checksum");
    }

    // Exact row counts on the destination, then spot-check values.
    let client = pool.get().await.unwrap();
    let queue_rows: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
            &[&format!("{ns}-default")],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(queue_rows, 10_000);
    let product_rows: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM products WHERE tenant_id = $1",
            &[&format!("{ns}-default")],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(product_rows, 300);
    let payload: String = client
        .query_one(
            "SELECT payload FROM offline_queue WHERE id = $1",
            &[&format!("{ns}-q09999")],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(payload, r#"{"total":9999}"#);
    let price: i64 = client
        .query_one(
            "SELECT price_minor FROM products WHERE sku = $1",
            &[&format!("{ns}-SKU-0299")],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(price, 100 + 299);

    // Cleanup.
    client
        .execute(
            "DELETE FROM offline_queue WHERE tenant_id LIKE $1",
            &[&format!("{ns}-%")],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM products WHERE tenant_id LIKE $1",
            &[&format!("{ns}-%")],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM settings WHERE key LIKE $1",
            &[&format!("{ns}-%")],
        )
        .await
        .unwrap();
    // See the matching note in `pg_integration_migrate_and_verify`: the row
    // DELETEs are retained for a minimal diff, and the isolation now comes from
    // dropping the database the whole test wrote into.
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_pg_db(&db_name).await;
}

// ── CLI argument refusals ────────────────────────────────────────
//
// The bin is the cutover tool: a vacuous or panicking invocation
// must refuse loudly before touching either database. `--batch 0`
// reached `src_rows.chunks(0)` in copy.rs, which panics; an empty
// `--tables` entry was silently "skipped (missing on source)" and
// the run still exited Ok having copied nothing.

fn parse(argv: &[&str]) -> Result<Option<Args>, String> {
    parse_args_from(argv.iter().map(|s| s.to_string()), |name| match name {
        "DATABASE_URL" => Some("postgres://localhost/db".to_string()),
        _ => None,
    })
}

#[test]
fn migrate_args_defaults_and_flags_parse() {
    let args = parse(&[]).unwrap().expect("defaults parse");
    assert_eq!(args.sqlite, PathBuf::from("kasir.db"));
    assert_eq!(args.pg, "postgres://localhost/db");
    assert_eq!(args.tables.len(), DEFAULT_TABLES.len());
    assert_eq!(args.batch, 500);
    assert!(!args.dry_run);

    let args = parse(&[
        "--sqlite",
        "src.db",
        "--pg",
        "postgres://h/db",
        "--tables",
        "products, sales",
        "--batch",
        "25",
        "--dry-run",
    ])
    .unwrap()
    .expect("flags parse");
    assert_eq!(args.sqlite, PathBuf::from("src.db"));
    assert_eq!(
        args.tables,
        vec!["products".to_string(), "sales".to_string()]
    );
    assert_eq!(args.batch, 25);
    assert!(args.dry_run);

    assert!(parse(&["--help"]).unwrap().is_none());
    assert!(parse(&["--nope"]).is_err());
    assert!(parse(&["--batch"]).is_err());
    assert!(parse(&["--batch", "many"]).is_err());
}

#[test]
fn migrate_args_refuse_vacuous_or_panicking_values() {
    for argv in [
        vec!["--batch", "0"],
        vec!["--tables", ""],
        vec!["--tables", "products,,sales"],
        vec!["--tables", " , "],
        vec!["--pg", ""],
        vec!["--pg", "   "],
        vec!["--sqlite", ""],
        vec!["--sqlite", "   "],
    ] {
        assert!(
            parse(&argv).is_err(),
            "{argv:?} must refuse instead of a vacuous/panicking run"
        );
    }
}

#[test]
fn migrate_args_empty_env_falls_back_instead_of_blank_values() {
    // Compose pass-through shape: exported-but-empty means unset.
    let args = parse_args_from(std::iter::empty(), |name| match name {
        "OZ_DB_PATH" => Some(String::default()),
        "DATABASE_URL" => Some("  ".to_string()),
        _ => None,
    });
    assert!(
        args.is_err(),
        "empty DATABASE_URL with no --pg must name the missing target"
    );
    let args = parse_args_from(
        ["--pg".to_string(), "postgres://h/db".to_string()].into_iter(),
        |name| match name {
            "OZ_DB_PATH" => Some(String::default()),
            _ => None,
        },
    )
    .unwrap()
    .expect("empty OZ_DB_PATH falls back to the default file");
    assert_eq!(args.sqlite, PathBuf::from("kasir.db"));
}

// ── Blob cells, missing values, and PG decode refusals ───────────
//
// The copy surface is text/int/real today, but SQLite is dynamically
// typed: a BLOB stored in a TEXT column (a corrupted import, a future
// binary column) must checksum as blob bytes on both sides, never
// collide with the hex text of the same bytes — otherwise verify
// would pass a row whose type changed in transit. Likewise a PG
// column type none of the four probes can decode (boolean, array)
// must refuse loudly naming the column, not silently checksum as
// NULL and report OK.

#[test]
fn migrate_args_missing_flag_values_refuse_by_name() {
    for (argv, needle) in [
        (vec!["--sqlite"], "--sqlite needs a path"),
        (vec!["--pg"], "--pg needs a URL"),
        (vec!["--tables"], "--tables needs a comma list"),
    ] {
        let err = parse(&argv).expect_err("flag without value must refuse");
        assert!(err.contains(needle), "{argv:?} error names the flag: {err}");
    }
}

#[test]
fn sqlite_blob_cells_checksum_as_hex_not_as_text() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE blobs (id TEXT PRIMARY KEY, data BLOB);
         INSERT INTO blobs VALUES ('a', X'00ff10');
         INSERT INTO blobs VALUES ('b', NULL);
         INSERT INTO blobs VALUES ('c', X'');
         INSERT INTO blobs VALUES ('d', '00ff10');",
    )
    .unwrap();
    let rows = read_sqlite_rows(&conn, "blobs").unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].cells[1], Cell::Blob(vec![0x00, 0xff, 0x10]));
    assert_eq!(rows[1].cells[1], Cell::Null);
    assert_eq!(rows[2].cells[1], Cell::Blob(Vec::new()));
    assert_eq!(rows[3].cells[1], Cell::Text("00ff10".to_string()));
    // The fragment distinguishes blob bytes from their hex spelling
    // and from NULL/empty, so a type-changing copy cannot verify OK.
    assert_eq!(rows[0].checksum_fragment(), "t:a;b:00ff10;");
    assert_eq!(rows[1].checksum_fragment(), "t:b;\\N;");
    assert_eq!(rows[2].checksum_fragment(), "t:c;b:;");
    assert_ne!(
        rows[0].checksum_fragment(),
        rows[3].checksum_fragment(),
        "blob 00ff10 and text '00ff10' must not checksum alike"
    );
}

#[test]
fn sqlite_missing_table_read_refuses_and_columns_are_empty() {
    let conn = Connection::open_in_memory().unwrap();
    // PRAGMA table_info on a missing table is an empty result, which
    // is exactly how copy_and_verify detects "missing on source".
    assert_eq!(
        sqlite_columns(&conn, "no_such_table").unwrap(),
        Vec::<String>::new()
    );
    let err = match read_sqlite_rows(&conn, "no_such_table") {
        Ok(_) => panic!("reading a missing table must refuse, not return zero rows"),
        Err(e) => e,
    };
    assert!(
        err.contains("no_such_table"),
        "error names the table: {err}"
    );
}

#[test]
fn wildcard_null_accepts_every_parameter_type() {
    use tokio_postgres::types::{IsNull, ToSql, Type};
    // The whole point of WildcardNull: a NULL in a TEXT column must
    // bind where Option::<i64> would be refused client-side.
    for ty in [
        Type::TEXT,
        Type::INT8,
        Type::FLOAT8,
        Type::BYTEA,
        Type::BOOL,
    ] {
        assert!(
            <WildcardNull as ToSql>::accepts(&ty),
            "wildcard null must accept {ty}"
        );
        let mut out = bytes::BytesMut::new();
        assert!(matches!(
            WildcardNull.to_sql(&ty, &mut out).unwrap(),
            IsNull::Yes
        ));
        assert!(out.is_empty(), "NULL writes no bytes for {ty}");
    }
}

/// PG side of the blob story: bytea round-trips as `Cell::Blob`
/// (including NULL bytea as `Cell::Null`), an undecodable column
/// type refuses naming the column, `insert_pg_batch` refuses a
/// column the source does not have instead of panicking, and a
/// dry-run after a real copy verifies clean without writing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_blob_decode_and_batch_refusals() {
    let (db_url, db_name) = match throwaway_pg_db().await {
        Some(v) => v,
        None => {
            eprintln!("PG blob integration test skipped: cannot create throwaway DB");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let pool = match connect_postgres(&db_url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG blob integration test skipped: {e}");
            drop_throwaway_pg_db(&db_name).await;
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "CREATE TABLE ca1_blob_probe (
                     id TEXT PRIMARY KEY, data BYTEA, flag BOOLEAN);
                 INSERT INTO ca1_blob_probe VALUES ('a', '\\x00ff10', true);
                 INSERT INTO ca1_blob_probe VALUES ('b', NULL, false);",
            )
            .await
            .unwrap();
    }

    let cols = vec!["id".to_string(), "data".to_string()];
    let rows = read_pg_rows(&pool, "ca1_blob_probe", &cols).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].cells[1], Cell::Blob(vec![0x00, 0xff, 0x10]));
    assert_eq!(rows[0].checksum_fragment(), "t:a;b:00ff10;");
    assert_eq!(rows[1].cells[1], Cell::Null, "NULL bytea decodes as Null");

    // Boolean is outside the four probes: refuse, naming the column,
    // rather than checksumming it as something it is not.
    let err = match read_pg_rows(&pool, "ca1_blob_probe", &["flag".to_string()]).await {
        Ok(_) => panic!("boolean column must refuse to decode"),
        Err(e) => e,
    };
    assert!(
        err.contains("ca1_blob_probe.flag"),
        "decode error names table.column: {err}"
    );

    // insert_pg_batch: empty batch is a no-op; a PG column absent
    // from the SQLite column list refuses by name (schema drift),
    // and a blob row inserts and reads back byte-identical.
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        insert_pg_batch(&tx, "ca1_blob_probe", &cols, &cols, &[])
            .await
            .unwrap();
        let drifted = vec!["id".to_string(), "renamed_col".to_string()];
        let one = [Row {
            cells: vec![Cell::Text("x".into()), Cell::Blob(vec![1, 2])],
        }];
        let err = insert_pg_batch(&tx, "ca1_blob_probe", &drifted, &cols, &one)
            .await
            .expect_err("drifted column must refuse");
        assert!(
            err.contains("renamed_col"),
            "refusal names the drifted column: {err}"
        );
        insert_pg_batch(&tx, "ca1_blob_probe", &cols, &cols, &one)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let rows = read_pg_rows(&pool, "ca1_blob_probe", &cols).await.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].cells[0], Cell::Text("x".to_string()));
    assert_eq!(rows[2].cells[1], Cell::Blob(vec![1, 2]));

    // Dry-run after a real copy: verifies clean, writes nothing.
    let (_dir, path) = sqlite_with_data();
    let conn = Connection::open(&path).unwrap();
    let tables = vec!["settings".to_string(), "missing_on_source".to_string()];
    let (copied, processed, failures) = copy_and_verify(&pool, &conn, &tables, 500, false)
        .await
        .unwrap();
    assert_eq!((copied, processed, failures), (1, 2, 0));
    let (copied, processed, failures) = copy_and_verify(&pool, &conn, &tables, 500, true)
        .await
        .unwrap();
    assert_eq!(
        (copied, processed, failures),
        (1, 2, 0),
        "dry-run re-verifies the already-copied rows and skips the missing table"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_pg_db(&db_name).await;
}

// ── run_with_args: the operator-facing exits ───────────────────────
//
// `copy_and_verify` was tested directly, but the wiring around it was
// not: a missing source file, the success exit, the idempotent
// re-run, and — the one that protects the cutover — a verification
// failure turning into a non-zero exit instead of a cheerful summary.
// A wiring slip there (failures counted but not propagated) would
// report a half-migrated database as a completed cutover.

fn run_args(sqlite: PathBuf, pg: String, dry_run: bool) -> Args {
    Args {
        sqlite,
        pg,
        tables: vec!["tenant_plans".to_string(), "settings".to_string()],
        batch: 500,
        dry_run,
    }
}

/// A missing SQLite source refuses by name BEFORE Postgres is touched:
/// the PG URL here is unreachable, so any other error (or a hang)
/// proves the order flipped and the operator would be sent debugging
/// the destination when the source path is the typo.
#[tokio::test]
async fn run_with_args_missing_sqlite_refuses_before_touching_postgres() {
    let dir = kasirmu_test_support::tempdir();
    let missing = dir.path().join("no-such.db");
    let err = run_with_args(run_args(
        missing.clone(),
        "postgres://postgres:postgres@127.0.0.1:1/postgres".into(),
        false,
    ))
    .await
    .expect_err("a missing source database must refuse");
    assert!(
        err.contains("SQLite DB not found") && err.contains(&missing.display().to_string()),
        "refusal names the missing source path: {err}"
    );
}

/// The full operator path on a fresh destination: copy, verify,
/// exit Ok — then re-run (idempotent, `ON CONFLICT DO NOTHING`) and
/// dry-run against the migrated state, both still Ok, with the rows
/// present exactly once.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_run_with_args_copies_verifies_and_reruns() {
    let (db_url, db_name) = match throwaway_pg_db().await {
        Some(v) => v,
        None => {
            eprintln!("PG run_with_args integration test skipped: cannot create throwaway DB");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let (_dir, path) = sqlite_with_data();

    run_with_args(run_args(path.clone(), db_url.clone(), false))
        .await
        .expect("first migration run must copy and verify clean");
    run_with_args(run_args(path.clone(), db_url.clone(), false))
        .await
        .expect("re-run must be idempotent, not a conflict failure");
    run_with_args(run_args(path, db_url.clone(), true))
        .await
        .expect("dry-run against the migrated state must verify clean");

    let pool = connect_postgres(&db_url).await.expect("reconnect");
    let client = pool.get().await.unwrap();
    let plans: i64 = client
        .query_one("SELECT COUNT(*) FROM tenant_plans", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(plans, 2, "both tenant plans migrated exactly once");
    let store: String = client
        .query_one("SELECT value FROM settings WHERE key = 'store.name'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(store, "Migrate Store");

    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_pg_db(&db_name).await;
}

/// A destination row that already diverged (synced earlier, edited
/// since) is never clobbered — and the checksum mismatch must turn
/// the run into a refusal, not a summary line. This is the exit the
/// operator's cutover script branches on.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_run_with_args_refuses_when_verification_fails() {
    let (db_url, db_name) = match throwaway_pg_db().await {
        Some(v) => v,
        None => {
            eprintln!("PG run_with_args refusal test skipped: cannot create throwaway DB");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // Plant a diverged destination row under the same key the source
    // carries ('store.name' = 'Migrate Store' in sqlite_with_data).
    let pool = connect_postgres(&db_url).await.expect("seed connect");
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO settings (key, value, updated_at) \
                 VALUES ('store.name', 'Already Synced', '2026-01-04T00:00:00Z')",
                &[],
            )
            .await
            .unwrap();
    }

    let (_dir, path) = sqlite_with_data();
    let err = run_with_args(run_args(path, db_url.clone(), false))
        .await
        .expect_err("a checksum mismatch must refuse, not summarise");
    assert!(
        err.contains("failed verification"),
        "refusal names the verification failure: {err}"
    );

    // The diverged row survived untouched: ON CONFLICT DO NOTHING
    // means the migration reports the divergence, never overwrites it.
    let client = pool.get().await.unwrap();
    let store: String = client
        .query_one("SELECT value FROM settings WHERE key = 'store.name'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        store, "Already Synced",
        "destination row must not be clobbered"
    );

    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_pg_db(&db_name).await;
}

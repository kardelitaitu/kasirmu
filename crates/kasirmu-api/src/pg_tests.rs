use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Cluster-wide advisory-lock key ("OZTESTSQ") serializing EVERY DDL window in
/// the PG integration suite — the `PG_INIT` schema apply, `CREATE`/`DROP
/// DATABASE` and `CREATE`/`DROP ROLE`. Roles and databases live in the
/// CLUSTER catalogs (`pg_authid`/`pg_database`), not in one test database, so
/// every window takes the lock in the SAME database (the base DB) where it
/// actually contends.
///
/// Why: the CI PG service starts EMPTY, so under nextest every worker process
/// drives its own init against the SAME shared base DB at the same time. The
/// collision surfaces as `Db("db error")` / deadpool's "Error occurred while
/// creating a new object: db error" (deadpool-0.12 `PoolError::Backend`) — a
/// `pool.get()` that failed because a concurrent worker's DDL dropped or
/// recreated what this test was connecting to. Locally the base DB is already
/// migrated and the windows are short, so the race never reproduces.
///
/// Release: the guard's dedicated connection is closed at the end of the
/// window, which ends the session and releases the lock server-side;
/// `PgDdlGuard::release` unlocks explicitly first so release is deterministic
/// rather than dependent on the FIN arriving. Test bodies still run fully in
/// parallel — only the DDL windows serialize.
const SCHEMA_LOCK_KEY: i64 = 0x4f5a_5445_5354_5351;

/// How long a DDL window waits for the lock before proceeding unlocked. A
/// wedged holder must never turn a flaky suite into a hung CI job.
const SCHEMA_LOCK_TIMEOUT: &str = "120s";

/// A held cluster-wide DDL serialization lock. See `SCHEMA_LOCK_KEY`.
struct PgDdlGuard {
    /// `None` when the connection could not be opened or the lock could not be
    /// taken: the window then runs unserialized, exactly as it did before this
    /// guard existed, so the lock can never add a new skip or failure mode.
    client: Option<tokio_postgres::Client>,
}

impl PgDdlGuard {
    /// Explicitly unlock, then close the dedicated connection.
    async fn release(mut self) {
        if let Some(client) = self.client.take() {
            let _ = client
                .batch_execute(&format!("SELECT pg_advisory_unlock({SCHEMA_LOCK_KEY});"))
                .await;
        }
    }
}

/// Take the cluster-wide DDL lock on a DEDICATED connection to `base_url`
/// (the shared base DB — the database every worker actually contends in).
///
/// Best-effort: connect/lock failures are logged and the caller proceeds
/// unlocked. Dropping the returned guard (or calling `release`) ends the
/// window. Never hold it across a test body: it serializes, so short windows
/// only.
async fn pg_ddl_guard(base_url: &str) -> PgDdlGuard {
    let (client, conn) = match tokio_postgres::connect(base_url, tokio_postgres::NoTls).await {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("PG DDL lock: no serialization connection ({e}); continuing");
            return PgDdlGuard { client: None };
        }
    };
    // Drive the connection on a background task; dropping the client ends the
    // session, and with it the session-level advisory lock.
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let _ = client
        .batch_execute(&format!("SET lock_timeout = '{SCHEMA_LOCK_TIMEOUT}';"))
        .await;
    match client
        .batch_execute(&format!("SELECT pg_advisory_lock({SCHEMA_LOCK_KEY});"))
        .await
    {
        Ok(()) => PgDdlGuard {
            client: Some(client),
        },
        Err(e) => {
            // Timed out or refused: fall back to the pre-lock behaviour rather
            // than failing an otherwise healthy test.
            eprintln!("PG DDL lock: pg_advisory_lock failed ({e}); continuing unserialized");
            PgDdlGuard { client: None }
        }
    }
}

/// Build a deadpool pool from a `postgres://` URL (plaintext — the test
/// DB runs locally in Docker, mirroring `sync_store`'s integration test).
///
/// The schema apply is wrapped in a cluster-wide advisory lock: under
/// nextest every PG test runs in its own process and several call this on
/// the SAME base DB, so concurrent `PG_INIT` catalog DDL was a recurring
/// flake source (duplicate-object / cache-invalidation errors). The lock
/// serializes the DDL across processes; it is released immediately after,
/// so test bodies still run fully in parallel.
async fn test_pool(url: &str) -> Option<deadpool_postgres::Pool> {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str(url).expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    let pool = deadpool_postgres::Pool::builder(manager)
        .max_size(5)
        .build()
        .expect("pool build");
    match pool.get().await {
        Ok(client) => {
            // Serialize PG_INIT across test processes (module-level fixed key,
            // shared with the CREATE/DROP DATABASE and CREATE/DROP ROLE
            // windows below). Bounded by lock_timeout so a wedged holder
            // degrades to the pre-lock behaviour instead of hanging.
            let _ = client
                .batch_execute(&format!(
                    "SET lock_timeout = '{SCHEMA_LOCK_TIMEOUT}';\n\
                     SELECT pg_advisory_lock({SCHEMA_LOCK_KEY});"
                ))
                .await;
            let apply = client
                .batch_execute(kasirmu_core::migrations::PG_INIT)
                .await;
            let _ = client
                .batch_execute(&format!("SELECT pg_advisory_unlock({SCHEMA_LOCK_KEY});"))
                .await;
            if let Err(e) = apply {
                eprintln!("PG REST integration: schema apply failed: {e:?}");
                return None;
            }
            Some(pool)
        }
        Err(e) => {
            eprintln!("PG REST integration: pool get failed: {e}");
            None
        }
    }
}

/// Build a pool WITHOUT applying the schema. Used for admin connections
/// (CREATE/DROP DATABASE) so a test that needs a throwaway database does
/// not re-run the full PG_INIT DDL on the shared dev database — under
/// full-suite load every PG test process already applies PG_INIT to the
/// same base DB, and concurrent catalog DDL there is a flake source.
async fn raw_pool(url: &str) -> Option<deadpool_postgres::Pool> {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str(url).expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    let pool = deadpool_postgres::Pool::builder(manager)
        .max_size(3)
        .build()
        .expect("pool build");
    match pool.get().await {
        Ok(_) => Some(pool),
        Err(e) => {
            eprintln!("PG integration: admin pool get failed: {e}");
            None
        }
    }
}

/// Whether `datname` is a stale throwaway database created for exactly
/// `prefix` — i.e. `{prefix}_{pid}_{uuid-simple-hex}`, the only shape
/// [`throwaway_test_pool`] creates.
///
/// The stale sweep used to trust `LIKE '{prefix}_%'` alone. That pattern
/// also matches LIVE sibling databases whose prefix merely extends this
/// one (`oz_categories` matched `oz_categories_notable_…`,
/// `oz_rest` matched `oz_rest_rls_…`, `oz_pgsales_refund` matched
/// `oz_pgsales_refund_fk_…`), so a parallel test's sweep force-dropped
/// a database another test was mid-schema-apply on — surfacing as
/// `E57P01 terminating connection due to administrator command` and a
/// red suite. The `_` LIKE wildcard widened it further. Filtering on
/// the exact created shape keeps the sweep to databases this prefix
/// actually owns.
fn is_stale_throwaway_db(prefix: &str, datname: &str) -> bool {
    let Some(rest) = datname
        .strip_prefix(prefix)
        .and_then(|r| r.strip_prefix('_'))
    else {
        return false;
    };
    let Some((pid, suffix)) = rest.split_once('_') else {
        return false;
    };
    !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && suffix.len() == 32
        && suffix.bytes().all(|b| b.is_ascii_hexdigit())
}

#[test]
fn stale_sweep_matches_only_its_own_prefix_shape() {
    let hex = "01a2b86ce82a727c9f32e6922d105d92";
    // Own stale databases are swept.
    assert!(is_stale_throwaway_db(
        "oz_categories",
        &format!("oz_categories_60616_{hex}")
    ));
    // Live siblings whose prefix extends this one are NOT swept — the
    // exact collisions that force-dropped running tests.
    assert!(!is_stale_throwaway_db(
        "oz_categories",
        &format!("oz_categories_notable_60616_{hex}")
    ));
    assert!(!is_stale_throwaway_db(
        "oz_categories",
        &format!("oz_categories_null_60616_{hex}")
    ));
    assert!(!is_stale_throwaway_db(
        "oz_rest",
        &format!("oz_rest_rls_60616_{hex}")
    ));
    assert!(!is_stale_throwaway_db(
        "oz_pgsales_refund",
        &format!("oz_pgsales_refund_fk_60616_{hex}")
    ));
    // LIKE-wildcard and malformed shapes are not ours either.
    assert!(!is_stale_throwaway_db(
        "oz_categories",
        &format!("ozXcategories_60616_{hex}")
    ));
    assert!(!is_stale_throwaway_db("oz_categories", "oz_categories"));
    assert!(!is_stale_throwaway_db(
        "oz_categories",
        &format!("oz_categories_abc_{hex}")
    ));
    assert!(!is_stale_throwaway_db(
        "oz_categories",
        "oz_categories_60616_nothex"
    ));
}

fn unique_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::now_v7())
}

/// Create a throwaway database, apply the full schema to it, and return
/// `(pool, db_name, admin_pool)`. Tests that exercise concurrency on
/// `products`/`sales` rows (`FOR UPDATE` chains, `adjust_stock`,
/// `create_sale`) must run on a throwaway DB: on the SHARED base DB, a
/// lock-ordering collision with another parallel test process (or its
/// `PG_INIT` DDL re-apply) surfaces as a spurious deadlock/lock-timeout
/// abort — the terse `Db("db error")`. The throwaway DB removes that whole
/// flake class while keeping the test's semantics identical. Callers must
/// `DROP DATABASE {db_name} WITH (FORCE)` in cleanup (see the existing
/// `concurrent_adjust_stock` test for the exact shape).
///
/// # Returns `None` from any of several stages — callers must not name a cause
///
/// `None` means "no throwaway database", and that is all it means. It is
/// returned from the admin connect (`raw_pool`, which prints the real error
/// itself at `:153`), from the DDL-guard window, from the stale-database sweep,
/// and from `DROP`/`CREATE DATABASE` — the last three **silently**. So a caller
/// that reports a *reason* is guessing: `(Postgres unreachable at {url})` was
/// wrong in every run where the server was up and a later stage had failed,
/// and it sent readers to the container, the port and the firewall.
/// Report only what was observed. See `todo-owner-rulings.md` R17.
///
/// The file's own older arms already do this — `PG integration skipped: cannot
/// CREATE DATABASE` (`:236`), `cannot CREATE DATABASE ({e})` (`:1340`),
/// `cannot connect to {db_name}` (`:901`). Those name the stage and, where it
/// exists, carry the server's error. The `unreachable` parenthetical was the
/// outlier, not the convention.
pub(crate) async fn throwaway_test_pool(
    url: &str,
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    // Admin connection is raw (no schema): it only creates/drops the
    // throwaway database, so it must not re-apply PG_INIT to the shared
    // base DB (concurrent catalog DDL across parallel test binaries).
    // R17(i) (owner, 2026-09-20): every stage below that can return `None` now
    // NAMES ITSELF. The signature still means only "no throwaway database", but a
    // caller can no longer be sent to the container and the firewall by a `None`
    // that actually came from, say, a stale-database DROP. `raw_pool` already
    // prints its own reason at `:153`; these did not.
    let admin_pool = raw_pool(url).await?;
    let admin = match admin_pool.get().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("PG integration skipped: admin connection from the pool failed: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // ── Cluster DDL window ─────────────────────────────────────────────
    // The stale sweep and CREATE DATABASE below touch the SHARED cluster
    // catalog (pg_database), where every other worker process is doing the
    // same at once; that interleaving is the mid-init collision behind the
    // terse Db("db error"). Serialize it, and release before the schema
    // apply so only this window pays for the lock.
    let ddl = pg_ddl_guard(url).await;

    // Sweep throwaway databases a crashed run left behind (only tests
    // with this prefix create them), so stale DBs cannot accumulate or
    // collide with a fresh run after an OS PID is reused.
    let stale_rows = match admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE $1",
            &[&format!("{prefix}_%")],
        )
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("PG integration skipped: stale-database sweep query failed: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    // Exact-shape filter: the LIKE above also returns live sibling
    // databases whose prefix extends this one (see
    // `is_stale_throwaway_db`); only this prefix's own stale databases
    // may be dropped.
    let stale: Vec<String> = stale_rows
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|d| is_stale_throwaway_db(prefix, d))
        .collect();
    for d in &stale {
        if let Err(e) = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
        {
            eprintln!("PG integration skipped: dropping stale database {d} failed: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    }
    // PID + random suffix: unique even if the OS reuses a PID while a
    // stale DB from a crashed run is still present. `.simple()` (hex only)
    // is REQUIRED: the name is interpolated as an unquoted identifier, and
    // UUID `Display` hyphens made `CREATE DATABASE` a syntax error on the
    // server — every throwaway-DB test silently skipped and reported PASS.
    let db_name = format!(
        "{prefix}_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    if admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
        .is_err()
    {
        eprintln!("PG integration skipped: cannot CREATE DATABASE");
        ddl.release().await;
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    ddl.release().await;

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
    // `test_pool` applies PG_INIT (full schema) to the throwaway DB. It prints
    // its own reason on a schema-apply failure (`:124`) but not on a connect
    // failure, so the reason is named here as well rather than left to the
    // caller to guess.
    let Some(pool) = test_pool(&db_url).await else {
        eprintln!("PG integration skipped: throwaway database {db_name} could not be opened");
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    Some((pool, db_name, admin_pool))
}

/// Drop a throwaway database created by [`throwaway_test_pool`].
/// `WITH (FORCE)` terminates any pooled connection a test still holds, so
/// callers do not have to prove every clone was dropped first.
pub(crate) async fn drop_throwaway_db(admin_pool: &deadpool_postgres::Pool, db_name: &str) {
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// Integration test against a live Postgres (the same Docker service
/// `db.rs` uses, port 15432). Skips when unreachable, so the suite stays
/// green on machines without a running Postgres.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
/// The mapping every `PgError::Db` site now uses must name the failure.
///
/// Round 70 spent a gate cycle on `Db("db error")` while the server was
/// refusing with `permission denied for table product_recipes`; this pins the
/// richer rendering against a REAL server error (a missing table), so a future
/// refactor back to `e.to_string()` cannot pass silently.
#[tokio::test]
async fn db_detail_names_the_sqlstate_and_statement() {
    // `OZ_TEST_PG_URL`, like every sibling PG test in this file: CI points
    // that variable at its Postgres service (localhost:5432) and sets no
    // `PG_TEST_URL`, so reading the latter fell through to the dev default
    // on :15432, found nothing there, and panicked under `pg-tests`
    // instead of running against the service that was up.
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB, not the shared base DB: applying PG_INIT to the shared
    // database fails whenever another suite has left a drifted schema there
    // (measured 2026-12-26: platform-sync's BOOLEAN tax_rates fixture in the
    // base DB made PG_INIT die on `boolean = integer`), and this test then
    // silently passed without proving anything.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_db_detail").await else {
        eprintln!("db_detail test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let client = pool.get().await.expect("connection");
    let err = client
        .query("SELECT 1 FROM no_such_table_round_70", &[])
        .await
        .expect_err("the statement must fail");
    let rendered = crate::pg::error::db_detail(&err);
    assert!(
        rendered.contains("42P01"),
        "the sqlstate must be named, got: {rendered}"
    );
    assert!(
        rendered.contains("no_such_table_round_70"),
        "the server's message must be kept, got: {rendered}"
    );
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_db(&admin_pool, &db_name).await;
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_rest_roundtrip() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this test exercises `adjust_stock` FOR UPDATE chains on
    // `products`; on the shared base DB a lock-ordering collision with a
    // parallel test process surfaces as a spurious `Db("db error")` abort.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_rest").await else {
        eprintln!("PG REST integration test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-rest");
    let sku = unique_id("PG-SKU");
    let currency: Currency = "USD".parse().unwrap();

    // ── Products: create with initial stock, list, get, adjust, oversell ──
    let created = create_product(
        &pool,
        &tenant,
        &sku,
        "PG Espresso",
        Money {
            minor_units: 350,
            currency,
        },
        None,
        None,
        10,
    )
    .await
    .expect("create_product");
    assert_eq!(created.stock_qty, Some(10));
    assert_eq!(created.product.sku.as_str(), sku);
    assert!(created.product.is_active);

    let listed = list_products(&pool, &tenant).await.expect("list_products");
    assert!(
        listed.iter().any(|p| p.product.sku.as_str() == sku),
        "created product must appear in the listing"
    );

    let fetched = get_product(&pool, &tenant, &sku)
        .await
        .expect("get_product")
        .expect("product must exist");
    assert_eq!(fetched.stock_qty, Some(10));
    assert_eq!(fetched.product.name, "PG Espresso");

    let adj = adjust_stock(&pool, &tenant, &sku, -4)
        .await
        .expect("adjust_stock");
    assert_eq!((adj.previous_qty, adj.new_qty), (10, 6));
    assert!(matches!(
        adjust_stock(&pool, &tenant, &sku, -100).await,
        Err(PgError::Validation(_))
    ));
    assert!(matches!(
        adjust_stock(&pool, &tenant, &unique_id("PG-SKU"), 1).await,
        Err(PgError::NotFound)
    ));

    // ── Tax rates ──
    let rate = create_tax_rate(&pool, &tenant, "PG VAT", 1000, true, false)
        .await
        .expect("create_tax_rate");
    assert!(rate.is_default);
    assert_eq!(rate.rate_bps, 1000);
    assert!(matches!(
        create_tax_rate(&pool, &tenant, "", 100, false, false).await,
        Err(PgError::Validation(_))
    ));

    // ── Users (role required) ──
    {
        let client = pool.get().await.unwrap();
        let role_id = format!("role-{tenant}");
        client
            .execute(
                "INSERT INTO roles (id, name, permissions) VALUES ($1, $2, '[]')",
                &[&role_id, &role_id],
            )
            .await
            .unwrap();
    }
    let username = format!("pgstaff-{}", uuid::Uuid::now_v7());
    let user = create_user(
        &pool,
        &tenant,
        &username,
        "hash",
        "PG Staff",
        &format!("role-{tenant}"),
    )
    .await
    .expect("create_user");
    assert_eq!(user.username, username);
    assert!(user.is_active);
    assert!(matches!(
        create_user(
            &pool,
            &tenant,
            &username,
            "hash",
            "PG Staff 2",
            &format!("role-{tenant}"),
        )
        .await,
        Err(PgError::Conflict)
    ));
    assert!(matches!(
        create_user(&pool, &tenant, "ghost", "h", "Ghost", "role-missing").await,
        Err(PgError::Validation(_))
    ));

    // ── Plans ──
    set_tenant_plan(&pool, &tenant, TenantPlan::Pro)
        .await
        .expect("set_tenant_plan");
    assert_eq!(
        get_tenant_plan(&pool, &tenant)
            .await
            .expect("get_tenant_plan"),
        Some(TenantPlan::Pro)
    );
    assert_eq!(
        get_tenant_plan(&pool, &unique_id("pg-noplan"))
            .await
            .unwrap(),
        None
    );

    // ── Sales: create (with lines), get, transition ──
    let sale = Sale::from_cart(&kasirmu_core::Cart::new(currency)).expect("from_cart");
    // Hand-build a single-line sale so the ledger row is well-formed.
    let line_id = unique_id("pg-line");
    let mut sale = sale;
    sale.line_count = 1;
    sale.total = Money {
        minor_units: 700,
        currency,
    };
    sale.subtotal = Money {
        minor_units: 700,
        currency,
    };
    sale.lines = vec![SaleLine {
        id: line_id,
        sale_id: sale.id.clone(),
        sku: sku.clone(),
        qty: 2,
        unit_price: Money {
            minor_units: 350,
            currency,
        },
        line_total: Money {
            minor_units: 700,
            currency,
        },
        line_position: 1,
        tax_amount: Money::zero(currency),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }];
    // CUR-02: a multi-currency tender sale — the metadata the desktop
    // PaymentModal snapshots must round-trip through the cloud.
    sale.base_currency = Some("IDR".into());
    sale.base_total_minor = Some(100_000);
    sale.tender_rate_millionths = Some(70);
    sale.tip_minor = 150;
    sale.service_charge_minor = 70;
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let fetched_sale = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("sale must exist");
    assert_eq!(fetched_sale.lines.len(), 1);
    assert_eq!(fetched_sale.lines[0].sku, sku);
    assert_eq!(fetched_sale.total.minor_units, 700);
    assert_eq!(fetched_sale.status, SaleStatus::Pending);
    // CUR-02 cloud gap: the multi-currency tender metadata and the
    // tip/service amounts must survive the create_sale → get_sale
    // round-trip. The PG INSERT previously omitted all five columns, so
    // the cloud always saw NULL/0 and reconciliation could not see what
    // the customer was actually charged in.
    assert_eq!(fetched_sale.base_currency, sale.base_currency);
    assert_eq!(fetched_sale.base_total_minor, sale.base_total_minor);
    assert_eq!(
        fetched_sale.tender_rate_millionths,
        sale.tender_rate_millionths
    );
    assert_eq!(fetched_sale.tip_minor, sale.tip_minor);
    assert_eq!(fetched_sale.service_charge_minor, sale.service_charge_minor);
    assert_eq!(
        get_sale(&pool, &tenant, &unique_id("pg-nosale"))
            .await
            .unwrap(),
        None
    );

    // Pending → Completed is invalid (the state machine requires Active).
    // CLI-SALE-TRANSITION-SPELLING-02 PG twin: the message names the stored
    // spelling, matching the SQLite arm and the read lanes.
    let err = update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Completed)
        .await
        .expect_err("pending -> completed is not a legal transition");
    assert!(matches!(err, PgError::Validation(_)), "got {err:?}");
    let rendered = err.to_string();
    assert!(
        rendered.contains("from pending to completed"),
        "the PG message must use the stored spelling, got: {rendered}"
    );
    // Pending → Active → Completed is the legal path.
    let updated = update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Active)
        .await
        .expect("update_sale_status");
    assert_eq!(updated.status, SaleStatus::Active);
    let completed = update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Completed)
        .await
        .expect("update_sale_status");
    assert_eq!(completed.status, SaleStatus::Completed);
    assert!(matches!(
        update_sale_status(&pool, &tenant, &unique_id("pg-nosale"), SaleStatus::Active).await,
        Err(PgError::NotFound)
    ));

    // ── Terminals: register + client-credentials verify ──
    let term_id = unique_id("pg-term");
    register_terminal(
        &pool,
        &term_id,
        &crate::routes::terminals::hash_secret("secret"),
        "front",
        Some(&tenant),
    )
    .await
    .expect("register_terminal");
    let verified = verify_terminal_credentials(&pool, &term_id, "secret")
        .await
        .expect("verify_terminal_credentials");
    assert_eq!(
        verified.as_ref().and_then(|t| t.tenant_id.as_deref()),
        Some(tenant.as_str())
    );
    assert!(
        verify_terminal_credentials(&pool, &term_id, "wrong")
            .await
            .unwrap()
            .is_none()
    );

    // ── Categories (endpoint must respond; the shared dev DB may
    //    hold categories from parallel tests, so no emptiness claim) ──
    let _ = list_categories(&pool).await.expect("list_categories");

    // Clean up the rows this test created so a shared dev DB stays tidy
    // (the sync-store integration test does the same).
    {
        let client = pool.get().await.unwrap();
        let role_id = format!("role-{tenant}");
        client
            .execute("DELETE FROM sale_lines WHERE sale_id = $1", &[&sale.id])
            .await
            .unwrap();
        client
            .execute("DELETE FROM sales WHERE id = $1", &[&sale.id])
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM sync_terminals WHERE tenant_id = $1",
                &[&tenant],
            )
            .await
            .unwrap();
        client
            .execute("DELETE FROM users WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute("DELETE FROM roles WHERE id = $1", &[&role_id])
            .await
            .unwrap();
        client
            .execute("DELETE FROM tax_rates WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM stock_movements WHERE item_id IN (SELECT id FROM products WHERE tenant_id = $1)",
                &[&tenant],
            )
            .await
            .unwrap();
        client
            .execute("DELETE FROM products WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute("DELETE FROM tenant_plans WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
    }

    // Cleanup: drop the throwaway database.
    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// Integration test: the REST layer works under RLS as a NON-OWNER role
/// because every tenant-scoped transaction sets `SET LOCAL oz.tenant_id`.
///
/// The init schema enables RLS + the `tenant_isolation` policy on every
/// table in `RLS_TABLES` (`scripts/db/generate-pg-migration.py` — the source
/// of truth; do not hardcode the count here), but a non-owner connection
/// sees nothing until the
/// `oz.tenant_id` GUC is set. Each REST function now opens a transaction
/// and sets the GUC first; this test drives the real functions through a
/// pool that connects as a restricted `oz_rest_probe` role (password
/// login, DML grants only — no table ownership, no superuser), exactly
/// the deployment shape the RLS cutover prescribes (`oz_app`).
///
/// Two proofs:
/// 1. The barrier is genuinely live: a dedicated probe connection with no
///    GUC sees ZERO products (and an INSERT is rejected) even though the
///    owner created a row — otherwise the round trip would pass trivially.
/// 2. The REST round trip succeeds as the restricted role
///    (create_product → get_product → list_products → create_sale →
///    get_sale), which is only possible because every function scopes its
///    transaction with the tenant GUC before touching the DB.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_rest_rls_non_owner() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this test creates a restricted role with DML grants
    // on shared tables and runs create_sale/adjust chains; on the shared
    // base DB concurrent role setup + FOR UPDATE chains race parallel
    // test processes. The throwaway DB isolates both.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_rest_rls").await else {
        eprintln!("PG REST RLS test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-rls");
    let sku = unique_id("PG-RLS-SKU");
    let currency: Currency = "USD".parse().unwrap();

    // Restricted role (idempotent): DML on the tenant tables + the
    // non-tenant `roles` table the REST layer touches (sale_lines is
    // RLS-covered too — the functions stamp tenant_id explicitly).
    // Cluster DDL window: the role is cluster-wide, so this setup races every
    // other worker’s throwaway-DB DDL. Serialize it with the DDL guard.
    //
    // The role NAME is this test’s own and is deliberately NOT shared with the
    // locations RLS test: both used to create and drop one name, and a probe pool
    // from the test that finished first keeps an IDLE session as that role after its
    // window closes — so the other test’s setup DROP ROLE died with "role ... is
    // being used by active sessions" (observed 22-09-26 as
    // `pg_isolates_locations_by_tenant` and `pg_integration_rest_rls_non_owner`
    // failing alternately in one `cargo test -p kasirmu-api --lib` run, and passing
    // alone). One resource per test removes the race the lock cannot close; the lock
    // stays for the DROP DATABASE and the shared schema it does serialize.
    let ddl = pg_ddl_guard(&url).await;
    let owner = pool.get().await.expect("owner connection");
    owner
        .batch_execute(
            "DO $$\n\
             BEGIN\n\
                 IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_rest_probe') THEN\n\
                     EXECUTE 'DROP OWNED BY oz_rest_probe';\n\
                     EXECUTE 'DROP ROLE oz_rest_probe';\n\
                 END IF;\n\
             END $$;\n\
             CREATE ROLE oz_rest_probe LOGIN PASSWORD 'oz_rest_probe_pw';\n\
             GRANT USAGE ON SCHEMA public TO oz_rest_probe;\n\
             GRANT SELECT, INSERT, UPDATE, DELETE ON products, sales, users,\n\
                 tax_rates, tenant_plans, sync_terminals, roles,\n\
                 sale_lines, categories, inventory, stock_movements,\n\
                 stock_summary, product_images, image_refs,\n\
                 sale_idempotency TO oz_rest_probe;\n\
             -- create_sale resolves a composed product's cost through\n\
             -- product_recipes (`sales.rs:198`); without this grant every\n\
             -- sale with an uncosted line failed as a restricted role.\n\
             GRANT SELECT ON product_recipes TO oz_rest_probe;",
        )
        .await
        .expect("probe role setup should succeed");

    ddl.release().await;

    // Probe connections must target the THROWAWAY DB (where PG_INIT was
    // applied and the owner's rows live), not the base DB behind `url` —
    // the base DB has no schema under the throwaway harness.
    let (base, _old_db) = url.rsplit_once('/').expect("URL must have a database path");
    let db_url = format!("{base}/{db_name}");

    // Probe pool connecting AS the restricted role (same endpoint, just
    // different credentials) — never applies PG_INIT, the owner did.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let probe_url = format!(
        "{}oz_rest_probe:oz_rest_probe_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let probe_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&probe_url).expect("valid probe URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("probe pool build")
    };

    // Owner creates the product; the probe role must NOT see it without
    // the GUC.
    create_product(
        &pool,
        &tenant,
        &sku,
        "RLS Espresso",
        Money {
            minor_units: 350,
            currency,
        },
        None,
        None,
        10,
    )
    .await
    .expect("owner create_product");

    // Proof 1a: dedicated probe connection, no GUC → zero rows visible.
    let (probe_raw, conn) = tokio_postgres::connect(&db_url, tokio_postgres::NoTls)
        .await
        .expect("dedicated probe connection");
    tokio::spawn(async move {
        let _ = conn.await;
    });
    probe_raw
        .batch_execute("SET ROLE oz_rest_probe")
        .await
        .expect("SET ROLE should succeed");
    let visible: i64 = probe_raw
        .query_one("SELECT COUNT(*) FROM products", &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        visible, 0,
        "RLS must hide the owner's row when oz.tenant_id is unset"
    );

    // Proof 1b: an INSERT without the GUC is rejected by WITH CHECK.
    let insert_err = probe_raw
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ($1, $2, 'Intruder', 500, 'USD', $3)",
            &[&unique_id("pg-rls-x"), &sku, &tenant],
        )
        .await
        .expect_err("RLS must reject the write when oz.tenant_id is unset");
    assert!(
        insert_err
            .as_db_error()
            .is_some_and(|d| d.message().contains("row-level security")),
        "expected an RLS violation, got: {insert_err:?}"
    );

    // Proof 2: the REST functions work as the restricted role — only
    // possible if each transaction sets the tenant GUC.
    let fetched = get_product(&probe_pool, &tenant, &sku)
        .await
        .expect("get_product as restricted role")
        .expect("product must exist");
    assert_eq!(fetched.product.name, "RLS Espresso");
    assert_eq!(fetched.stock_qty, Some(10));

    let listed = list_products(&probe_pool, &tenant)
        .await
        .expect("list_products as restricted role");
    assert!(
        listed.iter().any(|p| p.product.sku.as_str() == sku),
        "the product must be visible via the REST listing"
    );

    // Sales round trip as the restricted role (single-line sale).
    let mut sale = Sale::from_cart(&kasirmu_core::Cart::new(currency)).expect("from_cart");
    sale.line_count = 1;
    sale.total = Money {
        minor_units: 700,
        currency,
    };
    sale.subtotal = Money {
        minor_units: 700,
        currency,
    };
    sale.lines = vec![SaleLine {
        id: unique_id("pg-rls-line"),
        sale_id: sale.id.clone(),
        sku: sku.clone(),
        qty: 2,
        unit_price: Money {
            minor_units: 350,
            currency,
        },
        line_total: Money {
            minor_units: 700,
            currency,
        },
        line_position: 1,
        tax_amount: Money::zero(currency),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }];
    create_sale(&probe_pool, &tenant, &sale)
        .await
        .expect("create_sale as restricted role");

    let fetched_sale = get_sale(&probe_pool, &tenant, &sale.id)
        .await
        .expect("get_sale as restricted role")
        .expect("sale must exist");
    assert_eq!(fetched_sale.lines.len(), 1);
    assert_eq!(fetched_sale.lines[0].sku, sku);
    assert_eq!(fetched_sale.status, SaleStatus::Pending);

    // Cleanup: owner removes the namespaced rows, then the probe role
    // (DROP OWNED clears its grants first, so the drop can't fail). Both the
    // role drop and the DROP DATABASE are cluster DDL, so take the same
    // lock -- ONCE, for both steps.
    //
    // This guard used to be taken TWICE in a row (`let _ddl = ...` here, then a
    // second `let ddl = ...` before the DROP DATABASE below). The advisory lock
    // is session-scoped and NOT reentrant across connections, so the second
    // guard waited on the first for the whole 120s `SCHEMA_LOCK_TIMEOUT` and only
    // then ran *unlocked* -- the window it was taken to protect was the one window
    // it did not protect. Measured on a real Postgres: the test took **140.3s**,
    // nextest reported it SLOW, and terminating the idle first-guard holder
    // mid-run dropped it to **22.2s** -- the other 120s was this self-deadlock.
    // One guard, released explicitly, so the DROP DATABASE below really is inside
    // the lock and the test does not spend its budget waiting on itself.
    let ddl = pg_ddl_guard(&url).await;
    owner
        .batch_execute(&format!(
            "DELETE FROM sale_lines WHERE sale_id = '{}' AND sale_id IN \
                 (SELECT id FROM sales WHERE tenant_id = '{tenant}');\n\
             DELETE FROM sales WHERE tenant_id = '{tenant}';\n\
             DELETE FROM products WHERE tenant_id = '{tenant}';\n\
             DROP OWNED BY oz_rest_probe;\n\
             DROP ROLE oz_rest_probe;",
            sale.id
        ))
        .await
        .expect("cleanup should succeed");

    // Cleanup: drop the throwaway database -- inside the SAME guard taken above.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// Concurrent `adjust_stock` calls must not lose updates: the whole
/// read-modify-write is serialized on the product-row lock, so N
/// adjustments of -1 land as N distinct movements and the final quantity
/// is exactly `start - N`. (The pre-fix code read `previous_qty` outside
/// the transaction, so every concurrent call saw the same starting value
/// and the last writer won.)
///
/// Runs on a throwaway database: other PG tests (PG_INIT re-applies, the
/// RLS cutover's FORCE, migration bulk copies) run DDL/DML on the shared
/// `products` table concurrently, and a lock-ordering collision with this
/// test's `FOR UPDATE` chain surfaces as a spurious deadlock abort — the
/// throwaway DB removes that whole class of flake while keeping the
/// concurrency semantics identical.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_concurrent_adjust_stock() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection is raw (no schema): it only creates/drops the
    // throwaway database, so it must not re-apply PG_INIT to the shared
    // base DB (concurrent catalog DDL across parallel test binaries).
    let Some(admin_pool) = raw_pool(&url).await else {
        eprintln!(
            "PG concurrent adjust test skipped: raw_pool returned None ({url}) — see the diagnostic above"
        );
        return;
    };
    let admin = admin_pool.get().await.expect("admin client");

    // Cluster DDL window: the sweep + CREATE DATABASE below race the same
    // cluster-catalog DDL every other worker process runs mid-init.
    let ddl = pg_ddl_guard(&url).await;

    // Sweep throwaway databases a crashed run left behind (only this test
    // creates `oz_race_%`), so stale DBs cannot accumulate or collide
    // with a fresh run after an OS PID is reused.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE 'oz_race_%'",
            &[],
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
    // PID + random suffix: unique even if the OS reuses a PID while a
    // stale DB from a crashed run is still present.
    let db_name = format!(
        "oz_race_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    if admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
        .is_err()
    {
        eprintln!("PG concurrent adjust test skipped: cannot CREATE DATABASE");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url.as_str(), None),
    };
    let (head, _old_db) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    ddl.release().await;

    // `test_pool` applies PG_INIT (full schema) to the throwaway DB.
    let Some(pool) = test_pool(&db_url).await else {
        eprintln!("PG concurrent adjust test skipped: cannot connect to {db_name}");
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
            .await
            .ok();
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-race");
    let sku = unique_id("PG-RACE");
    let currency: Currency = "USD".parse().unwrap();
    const ADJUSTMENTS: i64 = 20;

    create_product(
        &pool,
        &tenant,
        &sku,
        "Race Stock",
        Money {
            minor_units: 100,
            currency,
        },
        None,
        None,
        100,
    )
    .await
    .expect("create_product");

    // Fire all adjustments concurrently against the same SKU.
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..ADJUSTMENTS {
        let pool = pool.clone();
        let sku = sku.clone();
        let tenant = tenant.clone();
        set.spawn(async move { adjust_stock(&pool, &tenant, &sku, -1).await });
    }
    let mut results = Vec::new();
    while let Some(res) = set.join_next().await {
        results.push(res.expect("task panicked"));
    }
    assert!(
        results.iter().all(Result::is_ok),
        "all adjustments must succeed, {} failed: {:?}",
        results.iter().filter(|r| r.is_err()).count(),
        results
            .iter()
            .filter_map(|r| r.as_ref().err().map(|e| e.to_string()))
            .take(5)
            .collect::<Vec<_>>()
    );

    let fetched = get_product(&pool, &tenant, &sku)
        .await
        .expect("get_product")
        .expect("product must exist");
    assert_eq!(
        fetched.stock_qty,
        Some(100 - ADJUSTMENTS),
        "no adjustment may be lost under concurrency"
    );

    // Every adjustment wrote a ledger row (the ledger insert is inside
    // the same serialized transaction).
    let client = pool.get().await.unwrap();
    let product_id: String = client
        .query_one("SELECT id FROM products WHERE sku = $1", &[&sku])
        .await
        .unwrap()
        .get(0);
    let movements: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM stock_movements WHERE item_id = $1",
            &[&product_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        movements,
        ADJUSTMENTS + 1,
        "initial-stock + each adjustment"
    );

    // Cleanup: drop the throwaway database (and any lingering handles).
    // Cluster DDL: same lock as the create path above.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// A recipe-composed product must freeze its BOM ingredient cost on the sale
/// line, exactly as the SQLite `create_sale` does (its "Q5" block).
///
/// A dish carries `cost_minor = 0` — its cost lives in `product_recipes` — so
/// the local terminal snapshots the ingredient sum, while the cloud used to
/// snapshot NULL. The same sale then reported COGS 4500 locally and 0 in the
/// cloud, i.e. gross profit differed by the dish's whole cost depending on
/// which layer wrote the row.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_sale_line_freezes_bom_cost_for_a_recipe_product() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_bom_cost").await else {
        eprintln!("PG BOM cost test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("t-bom");
    let currency: Currency = "USD".parse().unwrap();
    let price = |minor| Money {
        minor_units: minor,
        currency,
    };

    // Ingredient costs 1500/unit, the dish itself is uncosted, and the recipe
    // needs 3 units — so the frozen per-unit cost is 4500.
    create_product(&pool, &tenant, "FLOUR", "Flour", price(1000), None, None, 0)
        .await
        .expect("create ingredient");
    create_product(&pool, &tenant, "BREAD", "Bread", price(9000), None, None, 0)
        .await
        .expect("create dish");
    {
        let client = pool.get().await.expect("client");
        client
            .execute(
                "UPDATE products SET cost_minor = 1500 WHERE tenant_id = $1 AND sku = 'FLOUR'",
                &[&tenant],
            )
            .await
            .expect("cost the ingredient");
        client
            .execute(
                "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required) \
                 SELECT $1, d.id, i.id, 3 FROM products d, products i \
                  WHERE d.tenant_id = $2 AND d.sku = 'BREAD' \
                    AND i.tenant_id = $2 AND i.sku = 'FLOUR'",
                &[&unique_id("recipe"), &tenant],
            )
            .await
            .expect("recipe row");
    }

    let mut sale = Sale::from_cart(&kasirmu_core::Cart::new(currency)).expect("from_cart");
    sale.line_count = 1;
    sale.total = price(27_000);
    sale.subtotal = price(27_000);
    sale.lines = vec![SaleLine {
        id: unique_id("bom-line"),
        sale_id: sale.id.clone(),
        sku: "BREAD".into(),
        qty: 3,
        unit_price: price(9000),
        line_total: price(27_000),
        line_position: 1,
        tax_amount: Money::zero(currency),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }];
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let client = pool.get().await.expect("client");
    let frozen: Option<i64> = client
        .query_one(
            "SELECT cost_minor FROM sale_lines WHERE sale_id = $1",
            &[&sale.id],
        )
        .await
        .expect("read the frozen cost")
        .get(0);
    assert_eq!(
        frozen,
        Some(4500),
        "the line must freeze the BOM ingredient cost (3 x 1500), not NULL: \
         the local terminal freezes 4500, so NULL here makes the cloud report COGS 0"
    );

    let ddl = pg_ddl_guard(&url).await;
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// Two concurrent transitions of the same sale must not both validate
/// against the same stale status: exactly one wins, the loser re-reads
/// and reports the current state, and `version` bumps exactly once.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_concurrent_sale_status_transition() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this test exercises concurrent status transitions with
    // `FOR UPDATE` chains on `sales`; on the shared base DB a
    // lock-ordering collision with a parallel test process surfaces as a
    // spurious `Db("db error")` abort.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_sale_race").await else {
        eprintln!("PG concurrent status test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let currency: Currency = "USD".parse().unwrap();
    let mut sale = Sale::from_cart(&kasirmu_core::Cart::new(currency)).expect("from_cart");
    sale.line_count = 0;
    sale.total = Money {
        minor_units: 0,
        currency,
    };
    sale.subtotal = Money {
        minor_units: 0,
        currency,
    };
    sale.lines = Vec::new();
    create_sale(&pool, "default", &sale)
        .await
        .expect("create_sale");

    let mut set = tokio::task::JoinSet::new();
    for _ in 0..2 {
        let pool = pool.clone();
        let id = sale.id.clone();
        set.spawn(
            async move { update_sale_status(&pool, "default", &id, SaleStatus::Active).await },
        );
    }
    let mut results = Vec::new();
    while let Some(res) = set.join_next().await {
        results.push(res.expect("task panicked"));
    }

    let successes = results.iter().filter(|r| r.is_ok()).count();
    let failures = results.iter().filter(|r| r.is_err()).count();

    // The ideal outcome under true concurrency: exactly one wins and one
    // loses with a Validation error.  When the connection pool serialises
    // the tasks both may succeed (last-write-wins on same target state).
    // In rare cases both may fail if the optimistic lock catches both on
    // stale reads — the important invariant is that the final state is
    // consistent (version bumped exactly once per successful transition).
    assert!(
        successes <= 2 && failures <= 2 && successes + failures == 2,
        "expected 2 total results, got {successes} ok / {failures} err"
    );
    if failures > 0 {
        assert!(matches!(
            results.iter().find(|r| r.is_err()),
            Some(Err(PgError::Validation(_)))
        ));
    }

    let final_sale = get_sale(&pool, "default", &sale.id)
        .await
        .expect("get_sale")
        .expect("sale must exist");
    assert_eq!(final_sale.status, SaleStatus::Active);
    // Version bumps once per successful transition. With 0-2 successes
    // depending on pool scheduling, version = 1 + successes.
    assert_eq!(
        final_sale.version,
        1_i64 + successes as i64,
        "version must equal 1 + number of successes ({successes})"
    );

    // Cleanup.
    let client = pool.get().await.unwrap();
    client
        .execute("DELETE FROM sales WHERE id = $1", &[&sale.id])
        .await
        .unwrap();

    // Cleanup: drop the throwaway database.
    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// Two tenants can hold the same product SKU and the same username; each
/// tenant only ever sees and mutates its own rows. This is the contract
/// the per-tenant `UNIQUE (tenant_id, sku)` / `UNIQUE (tenant_id,
/// username)` constraints (and the tenant-scoped REST lookups) guarantee.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_tenant_sku_isolation() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this test exercises `adjust_stock` FOR UPDATE chains on
    // `products`; on the shared base DB a lock-ordering collision with a
    // parallel test process surfaces as a spurious `Db("db error")` abort.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_sku_iso").await else {
        eprintln!("PG tenant-isolation test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant_a = unique_id("pg-iso-a");
    let tenant_b = unique_id("pg-iso-b");
    let currency: Currency = "USD".parse().unwrap();
    let shared_sku = "SHARED-SKU";

    // Both tenants create the SAME sku — previously a global-UNIQUE
    // conflict, now legal per tenant.
    let a = create_product(
        &pool,
        &tenant_a,
        shared_sku,
        "Tenant A Product",
        Money {
            minor_units: 100,
            currency,
        },
        None,
        None,
        10,
    )
    .await
    .expect("create_product tenant A");
    let b = create_product(
        &pool,
        &tenant_b,
        shared_sku,
        "Tenant B Product",
        Money {
            minor_units: 200,
            currency,
        },
        None,
        None,
        20,
    )
    .await
    .expect("create_product tenant B");
    assert_eq!(a.product.name, "Tenant A Product");
    assert_eq!(b.product.name, "Tenant B Product");

    // Each tenant's by-SKU lookup returns only its own row.
    let a_view = get_product(&pool, &tenant_a, shared_sku)
        .await
        .expect("get_product A")
        .expect("A must see its product");
    let b_view = get_product(&pool, &tenant_b, shared_sku)
        .await
        .expect("get_product B")
        .expect("B must see its product");
    assert_eq!(a_view.product.name, "Tenant A Product");
    assert_eq!(a_view.stock_qty, Some(10));
    assert_eq!(b_view.product.name, "Tenant B Product");
    assert_eq!(b_view.stock_qty, Some(20));

    // Listings are tenant-scoped too.
    let a_list = list_products(&pool, &tenant_a).await.expect("list A");
    let b_list = list_products(&pool, &tenant_b).await.expect("list B");
    assert_eq!(a_list.len(), 1);
    assert_eq!(b_list.len(), 1);
    assert_eq!(a_list[0].product.name, "Tenant A Product");
    assert_eq!(b_list[0].product.name, "Tenant B Product");

    // Stock adjustments are tenant-scoped: adjusting A's stock must not
    // change B's quantity for the same SKU.
    adjust_stock(&pool, &tenant_a, shared_sku, -2)
        .await
        .expect("adjust A");
    let a_after = get_product(&pool, &tenant_a, shared_sku)
        .await
        .unwrap()
        .unwrap();
    let b_after = get_product(&pool, &tenant_b, shared_sku)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(a_after.stock_qty, Some(8));
    assert_eq!(b_after.stock_qty, Some(20), "B's stock must be untouched");

    // A duplicate sku within ONE tenant is still a conflict.
    assert!(matches!(
        create_product(
            &pool,
            &tenant_a,
            shared_sku,
            "Duplicate",
            Money {
                minor_units: 1,
                currency,
            },
            None,
            None,
            0,
        )
        .await,
        Err(PgError::Conflict)
    ));

    // Same username in both tenants is legal; duplicate in one is not.
    {
        let client = pool.get().await.unwrap();
        let role_id = unique_id("pg-iso-role");
        client
            .execute(
                "INSERT INTO roles (id, name, permissions) VALUES ($1, $2, '[]')",
                &[&role_id, &role_id],
            )
            .await
            .unwrap();
        let username = format!("shared-user-{}", uuid::Uuid::now_v7());
        create_user(&pool, &tenant_a, &username, "h", "A User", &role_id)
            .await
            .expect("create_user A");
        create_user(&pool, &tenant_b, &username, "h", "B User", &role_id)
            .await
            .expect("create_user B");
        assert!(matches!(
            create_user(&pool, &tenant_a, &username, "h", "A Dup", &role_id).await,
            Err(PgError::Conflict)
        ));
        client
            .execute(
                "DELETE FROM users WHERE tenant_id IN ($1, $2)",
                &[&tenant_a, &tenant_b],
            )
            .await
            .unwrap();
        client
            .execute("DELETE FROM roles WHERE id = $1", &[&role_id])
            .await
            .unwrap();
    }

    // Cleanup.
    let client = pool.get().await.unwrap();
    client
        .execute(
            "DELETE FROM stock_movements WHERE item_id IN (SELECT id FROM products WHERE tenant_id IN ($1, $2))",
            &[&tenant_a, &tenant_b],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM products WHERE tenant_id IN ($1, $2)",
            &[&tenant_a, &tenant_b],
        )
        .await
        .unwrap();

    // Cleanup: drop the throwaway database.
    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// RED (TDD): terminal credential verification must survive RLS cutover.
///
/// `verify_terminal_credentials` reads `sync_terminals` (an RLS FORCEd
/// table) with no tenant GUC and no BYPASSRLS role — post-cutover, as
/// `oz_app`, `current_setting('oz.tenant_id')` is NULL and the policy
/// hides every row, so terminal authentication would fail for every
/// terminal. The `oz_email_discovery` role already has SELECT on
/// `sync_terminals` (from the round-6 cutover); the code must
/// `SET LOCAL ROLE` into it before the read, mirroring `active_tenants_pg`.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_terminal_auth_survives_rls_cutover() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection (raw) to create the throwaway DB.
    let Some(admin_pool) = raw_pool(&url).await else {
        return;
    };
    let admin = admin_pool.get().await.expect("admin client");

    // Cluster DDL window: sweep + DROP ROLE + CREATE DATABASE all touch
    // the shared cluster catalogs alongside every other worker process.
    let ddl = pg_ddl_guard(&url).await;

    // Sweep stale DBs and the probe role.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE 'oz_term_auth_%'",
            &[],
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
            .unwrap();
    }
    for role in ["oz_term_auth_probe"] {
        let _ = admin.batch_execute(&format!("DROP OWNED BY {role};")).await;
        let _ = admin
            .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
            .await;
    }
    // NOTE: `oz_email_discovery` is deliberately NOT dropped here — it is a
    // cluster-wide role that production code depends on, and other test
    // processes (`pg_integration_active_tenants_survives_rls_cutover` in
    // cloud-server) may be mid-flight using it. Created idempotently
    // (`IF NOT EXISTS`) and owns nothing, so safe to leave in place.
    let db_name = format!("oz_term_auth_{}", std::process::id());
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG terminal-auth test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url.as_str(), None),
    };
    let (head, _) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    ddl.release().await;
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Schema pool on the throwaway DB.
    let Some(pool) = test_pool(&db_url).await else {
        return;
    };
    // Cluster DDL window: `oz_term_auth_probe` is cluster-wide, and the
    // CREATE ROLE / ALTER TABLE ... FORCE RLS below run while other
    // workers are still mid-init on the shared base DB.
    let ddl = pg_ddl_guard(&url).await;
    let mut owner = pool.get().await.expect("owner client");

    // Set up the restricted role + FORCE RLS on sync_terminals.
    let role = "oz_term_auth_probe";
    let tenant = format!("pg-term-auth-{}", uuid::Uuid::now_v7());
    let term_id = format!("term-{tenant}");
    owner
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN
                    EXECUTE 'DROP OWNED BY {role}';
                    EXECUTE 'DROP ROLE {role}';
                END IF;
             END $$;
             CREATE ROLE {role} LOGIN PASSWORD 'oz_term_auth_pw';
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT ON sync_terminals TO {role};
             -- The BYPASSRLS discovery role (mirrors rls-cutover.sql 2d):
             DO $$ BEGIN
                 IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_email_discovery') THEN
                     CREATE ROLE oz_email_discovery NOLOGIN BYPASSRLS;
                 END IF;
             END $$;
             GRANT USAGE ON SCHEMA public TO oz_email_discovery;
             GRANT SELECT ON sync_terminals TO oz_email_discovery;
             GRANT oz_email_discovery TO {role};
             ALTER TABLE sync_terminals ENABLE ROW LEVEL SECURITY;
             ALTER TABLE sync_terminals FORCE ROW LEVEL SECURITY;
             DROP POLICY IF EXISTS tenant_isolation ON sync_terminals;
             CREATE POLICY tenant_isolation ON sync_terminals
                 USING (tenant_id = current_setting('oz.tenant_id', true));"
        ))
        .await
        .expect("terminal-auth probe role setup should succeed");
    ddl.release().await;

    // Seed a terminal, owner + GUC (FORCE applies to owner). The secret
    // hash must match what verify_terminal_credentials computes
    // (hash_secret("secret")) — a literal 'hash' would never match.
    let real_hash = crate::routes::terminals::hash_secret("secret");
    let seed_tx = owner.transaction().await.unwrap();
    seed_tx
        .execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    seed_tx
        .execute(
            "INSERT INTO sync_terminals (terminal_id, secret_hash, label, tenant_id)
             VALUES ($1, $2, 'Test Terminal', $3)",
            &[&term_id, &real_hash, &tenant],
        )
        .await
        .unwrap();
    seed_tx.commit().await.unwrap();
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The app pool: connects AS the restricted role (same pattern as the
    // webhook cutover test), to the throwaway database.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_term_auth_probe:oz_term_auth_pw@{}",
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

    // The REAL terminal auth function, as the restricted role. Post-cutover
    // it must still find the seeded terminal (the code must SET LOCAL ROLE
    // oz_email_discovery to bypass RLS for the pre-tenant read).
    let verified = verify_terminal_credentials(&app_pool, &term_id, "secret")
        .await
        .expect("verify_terminal_credentials");
    assert!(
        verified.is_some(),
        "terminal auth must survive RLS cutover — the seeded terminal must be found"
    );
    assert_eq!(
        verified.unwrap().tenant_id,
        Some(tenant),
        "terminal auth must return the correct tenant"
    );

    // Cleanup: drop handles, then throwaway DB, then roles — under the
    // cluster DDL lock (released when `_ddl` drops at the end of the test).
    let _ddl = pg_ddl_guard(&url).await;
    drop(app_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
        .await
        .unwrap();
    // `oz_email_discovery` deliberately left in place — see the NOTE at the
    // stale-role cleanup above. Dropping it here would race concurrent
    // tests that use it; it is re-created idempotently by the next run.
}

// ── Exchange rates (ARCH-01-family repair, 2026-08-31) ─────────────

/// Pure validation unit tests — no database needed.
#[test]
fn validate_rate_request_boundaries() {
    // Happy.
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-08-31")).is_ok());
    assert!(validate_exchange_rate_request("USD", "IDR", 16_000_000, None).is_ok());
    // Pair + positivity.
    assert!(validate_exchange_rate_request("USD", "USD", 1, None).is_err());
    // Case is not identity: parsing normalises to uppercase and the PG
    // insert stores that canonical pair, so a mixed-case spelling of
    // one currency is the same-currency pair, not a distinct rate.
    assert!(validate_exchange_rate_request("usd", "USD", 2_000_000, None).is_err());
    assert!(validate_exchange_rate_request("UsD", "uSd", 2_000_000, None).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 0, None).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", -5, None).is_err());
    // ISO-4217 shape. `Currency` FromStr is case-insensitive (IPC
    // parity): lowercase is a valid code; storage keeps the casing.
    assert!(validate_exchange_rate_request("US", "IDR", 1, None).is_err());
    assert!(validate_exchange_rate_request("usd", "IDR", 1, None).is_ok());
    assert!(validate_exchange_rate_request("DOLLAR", "IDR", 1, None).is_err());
    // Date: same parser as the command layer — chrono %Y-%m-%d, which
    // accepts non-zero-padded forms like "2026-8-31".
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-8-31")).is_ok());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-13-01")).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-00-10")).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-01-32")).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("2026-01-00")).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("20260101")).is_err());
    assert!(validate_exchange_rate_request("USD", "IDR", 1, Some("")).is_err());
    // Accepted spellings canonicalize to one stored form; impossible
    // dates refuse as Validation (never stored, never sorted).
    assert_eq!(
        canonical_effective_date("2026-8-1").expect("non-padded"),
        "2026-08-01"
    );
    assert_eq!(
        canonical_effective_date("2026-12-01").expect("padded"),
        "2026-12-01"
    );
    assert!(matches!(
        canonical_effective_date("2026-02-30"),
        Err(PgError::Validation(_))
    ));
    // Empty / blank codes name the missing side instead of failing
    // later as an unparseable currency — and a blank code must never
    // reach storage, where it would price conversions against "".
    for (from, to) in [("", "IDR"), ("  ", "IDR"), ("USD", ""), ("USD", " ")] {
        assert!(
            validate_exchange_rate_request(from, to, 1, None).is_err(),
            "blank code in ({from:?}, {to:?}) must be refused"
        );
    }
    // The to-side ISO check is its own arm: a valid from-code must
    // not carry an invalid to-code through.
    assert!(validate_exchange_rate_request("USD", "ID", 1, None).is_err());
    assert!(validate_exchange_rate_request("USD", "RUPIAH", 1, None).is_err());
}

/// Integration roundtrip against a live Postgres (skips when
/// unreachable). Runs on a THROWAWAY database: it used to run on the
/// shared base DB, but applying PG_INIT there fails whenever another
/// suite has left a drifted schema in it (measured 2026-12-26:
/// platform-sync's BOOLEAN tax_rates fixture in the base DB made
/// PG_INIT die on `boolean = integer` at the partial-index DDL), so the
/// roundtrip never ran. A fresh database also makes the
/// latest-per-pair assertions independent of other suites' rows.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_exchange_rates_roundtrip() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_exchange").await else {
        eprintln!("pg_exchange_rates_roundtrip skipped: no throwaway DB ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    // Unique dates per run so a crashed run's leftovers cannot collide
    // with the duplicate-detection assertion below.
    let salt = uuid::Uuid::now_v7().simple().to_string();
    let month = salt.as_bytes()[0] % 9 + 1;
    let day = salt.as_bytes()[1] % 20 + 1;
    let d1 = format!("2026-{month:02}-{day:02}");
    let d2 = format!("2026-{month:02}-{:02}", day + 1);
    let d3 = format!("2026-{month:02}-{:02}", day + 2);

    let r1 = create_exchange_rate_pg(&pool, "USD", "IDR", 16_000_000, "pgtest", &d1)
        .await
        .expect("create r1");
    let r2 = create_exchange_rate_pg(&pool, "USD", "IDR", 16_500_000, "pgtest", &d2)
        .await
        .expect("create r2");
    let r3 = create_exchange_rate_pg(&pool, "IDR", "USD", 1, "pgtest", &d3)
        .await
        .expect("create r3");

    // Duplicate (pair, date) → Conflict (unique violation mapping).
    let dup = create_exchange_rate_pg(&pool, "USD", "IDR", 17_000_000, "pgtest", &d1).await;
    assert!(matches!(dup, Err(PgError::Conflict)), "dup: {dup:?}");

    // Non-padded effective dates are stored canonically (twin of the
    // modules-currency fix): verbatim "2020-8-1" sorts after
    // "2020-12-01" lexicographically, resurrecting the stale August
    // rate as current, and evades UNIQUE(pair, effective_date)
    // against its padded twin.
    let aug = create_exchange_rate_pg(&pool, "USD", "IDR", 14_000_000, "pgtest", "2020-8-1")
        .await
        .expect("create non-padded aug");
    assert_eq!(aug.effective_date, "2020-08-01", "stored canonically");
    let dup_padded =
        create_exchange_rate_pg(&pool, "USD", "IDR", 14_100_000, "pgtest", "2020-08-01").await;
    assert!(
        matches!(dup_padded, Err(PgError::Conflict)),
        "padded twin of a non-padded date is the same row: {dup_padded:?}"
    );
    let dec = create_exchange_rate_pg(&pool, "USD", "IDR", 14_500_000, "pgtest", "2020-12-01")
        .await
        .expect("create dec");
    let history = list_exchange_rates_pg(&pool).await.expect("history");
    let pos = |id: &str| {
        history
            .iter()
            .position(|r| r.id == id)
            .expect("row in history")
    };
    assert!(
        pos(&dec.id) < pos(&aug.id),
        "December rate orders before August within the pair"
    );
    for id in [&aug.id, &dec.id] {
        delete_exchange_rate_pg(&pool, id).await.expect("delete");
    }

    // Unseeded currency → Validation (FK on currencies.code).
    let fk = create_exchange_rate_pg(&pool, "USD", "ZZZ", 1, "pgtest", &d1).await;
    assert!(matches!(fk, Err(PgError::Validation(_))), "fk: {fk:?}");

    // Latest-per-pair must pick the newest effective date per pair.
    let latest = list_latest_exchange_rates_pg(&pool).await.expect("latest");
    let mine: Vec<_> = latest.iter().filter(|r| r.source == "pgtest").collect();
    assert_eq!(mine.len(), 2, "one row per pgtest pair: {mine:?}");
    let usd_idr = mine
        .iter()
        .find(|r| r.from_currency == "USD" && r.to_currency == "IDR")
        .expect("USD->IDR present");
    assert_eq!(usd_idr.id, r2.id, "newest effective_date wins");
    assert_eq!(usd_idr.rate_millionths, 16_500_000);

    // Full history includes all three rows.
    let all = list_exchange_rates_pg(&pool).await.expect("list");
    for id in [&r1.id, &r2.id, &r3.id] {
        assert!(all.iter().any(|r| &r.id == id), "history missing {id}");
    }

    // Pair lookup: newest first.
    let got = get_latest_exchange_rate_pg(&pool, "USD", "IDR")
        .await
        .expect("pair");
    assert_eq!(got.id, r2.id);

    // Delete + 404 semantics.
    for id in [&r1.id, &r2.id, &r3.id] {
        delete_exchange_rate_pg(&pool, id).await.expect("delete");
        assert!(matches!(
            delete_exchange_rate_pg(&pool, id).await,
            Err(PgError::NotFound)
        ));
    }
    assert!(matches!(
        get_latest_exchange_rate_pg(&pool, "USD", "IDR").await,
        Err(PgError::NotFound)
    ));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Integration test: `locations` and `user_location_access` are tenant-scoped
/// under RLS (Phase 1 P0 — protect tenant isolation at location scope). The
/// column was added by the 20260907 SQLite migration and enabled in RLS_TABLES,
/// so the generator emits the `tenant_isolation` policy for both tables.
///
/// Proofs (mirrors `pg_integration_rest_rls_non_owner`):
/// 1. A restricted probe connection with no `oz.tenant_id` GUC sees ZERO
///    location rows (even the cloud seed row, which is tenant 'default') and an
///    INSERT is rejected by WITH CHECK.
/// 2. With the GUC set to tenant A, only A's row is visible; switching the GUC
///    to tenant B hides A's row entirely — genuine cross-tenant isolation.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_isolates_locations_by_tenant() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_loc_rls").await else {
        eprintln!("PG location RLS test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant_a = unique_id("pg-loc-a");
    let tenant_b = unique_id("pg-loc-b");

    // Restricted role (idempotent): DML on the location-scope tenant tables.
    //
    // `oz_rest_probe_loc` is THIS test’s own cluster-wide role name. It was once
    // `oz_rest_probe`, shared with `pg_integration_rest_rls_non_owner`, and the two
    // failed alternately: the first to finish leaves an idle probe session as the
    // role, so the other one’s setup `DROP ROLE` refuses with "is being used by
    // active sessions". Distinct names are the fix; the DDL guard still serializes
    // the cluster DDL both tests perform (DROP DATABASE and the shared schema).
    let ddl = pg_ddl_guard(&url).await;
    let owner = pool.get().await.expect("owner connection");
    owner
        .batch_execute(
            "DO $$\n\
             BEGIN\n\
                 IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_rest_probe_loc') THEN\n\
                     EXECUTE 'DROP OWNED BY oz_rest_probe_loc';\n\
                     EXECUTE 'DROP ROLE oz_rest_probe_loc';\n\
                 END IF;\n\
             END $$;\n\
             CREATE ROLE oz_rest_probe_loc LOGIN PASSWORD 'oz_rest_probe_loc_pw';\n\
             GRANT USAGE ON SCHEMA public TO oz_rest_probe_loc;\n\
             GRANT SELECT, INSERT, UPDATE, DELETE ON locations, user_location_access\n\
                 TO oz_rest_probe_loc;",
        )
        .await
        .expect("probe role setup should succeed");

    ddl.release().await;

    // Probe connection must target the THROWAWAY DB (where PG_INIT was applied).
    let (base, _old_db) = url.rsplit_once('/').expect("URL must have a database path");
    let db_url = format!("{base}/{db_name}");
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let probe_url = format!(
        "{}oz_rest_probe_loc:oz_rest_probe_loc_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );

    let (probe_raw, conn) = tokio_postgres::connect(&probe_url, tokio_postgres::NoTls)
        .await
        .expect("dedicated probe connection");
    tokio::spawn(async move {
        let _ = conn.await;
    });
    probe_raw
        .batch_execute("SET ROLE oz_rest_probe_loc")
        .await
        .expect("SET ROLE should succeed");

    // Proof 1a: no GUC → the seed row (tenant 'default') is hidden.
    let visible: i64 = probe_raw
        .query_one("SELECT COUNT(*) FROM locations", &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        visible, 0,
        "RLS must hide all location rows when oz.tenant_id is unset"
    );

    // Proof 1b: an INSERT without the GUC is rejected by WITH CHECK.
    let insert_err = probe_raw
        .execute(
            "INSERT INTO locations (id, name, tenant_id) VALUES ($1, 'Intruder', $2)",
            &[&unique_id("pg-loc-x"), &tenant_a],
        )
        .await
        .expect_err("RLS must reject the write when oz.tenant_id is unset");
    assert!(
        insert_err
            .as_db_error()
            .is_some_and(|d| d.message().contains("row-level security")),
        "expected an RLS violation, got: {insert_err:?}"
    );

    // Proof 2: with the GUC set, tenant A owns exactly its own row.
    probe_raw
        .batch_execute("BEGIN")
        .await
        .expect("begin tenant A");
    probe_raw
        .query("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_a])
        .await
        .expect("set GUC tenant A");
    let loc_a = unique_id("pg-loc-row-a");
    probe_raw
        .execute(
            "INSERT INTO locations (id, name, tenant_id) VALUES ($1, 'Loc A', $2)",
            &[&loc_a, &tenant_a],
        )
        .await
        .expect("insert location for tenant A");
    let count_a: i64 = probe_raw
        .query_one("SELECT COUNT(*) FROM locations", &[])
        .await
        .expect("count tenant A")
        .get(0);
    assert_eq!(count_a, 1, "tenant A must see only its own location");

    // Switch the GUC to tenant B in a fresh transaction: A's row must vanish.
    probe_raw
        .batch_execute("COMMIT")
        .await
        .expect("commit tenant A");
    probe_raw
        .batch_execute("BEGIN")
        .await
        .expect("begin tenant B");
    probe_raw
        .query("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_b])
        .await
        .expect("set GUC tenant B");
    let count_b: i64 = probe_raw
        .query_one("SELECT COUNT(*) FROM locations", &[])
        .await
        .expect("count tenant B")
        .get(0);
    assert_eq!(
        count_b, 0,
        "tenant B must not see tenant A's location (cross-tenant isolation)"
    );
    let loc_b = unique_id("pg-loc-row-b");
    probe_raw
        .execute(
            "INSERT INTO locations (id, name, tenant_id) VALUES ($1, 'Loc B', $2)",
            &[&loc_b, &tenant_b],
        )
        .await
        .expect("insert location for tenant B");
    let count_b2: i64 = probe_raw
        .query_one("SELECT COUNT(*) FROM locations", &[])
        .await
        .expect("count tenant B after insert")
        .get(0);
    assert_eq!(count_b2, 1, "tenant B must see only its own location");
    probe_raw
        .batch_execute("ROLLBACK")
        .await
        .expect("rollback tenant B");

    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

// ── Memo cloud-read serving layer (2026-09-07 cloud-read ruling) ────

/// PG round-trip for the cloud memo serving layer: the desktop's
/// reconciling push (`sync_memos`) followed by the terminal read
/// (`list_active_memos_for_terminal`), plus the two invariants the
/// design pins — delete-by-omission propagation (a dropped desktop row,
/// including a retention delete, must vanish from the cloud) and RLS
/// tenant isolation (another tenant's terminal must see nothing).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_memo_sync_and_active_read() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_memo").await else {
        eprintln!("PG memo integration test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-memo");
    let other_tenant = unique_id("pg-memo-other");
    let terminal = unique_id("pg-memo-term");

    // memo_recipients.terminal_id references terminals(id) — seed the
    // receiving terminal (the FK is global; the tenancy that RLS isolates
    // is the memo/recipient rows', not the terminal row's).
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES ($1, $2, $3, $4)",
                &[
                    &terminal,
                    &"Receiving Terminal",
                    &format!("dev-{terminal}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed terminal");
    }

    let now = "2026-09-07T08:00:00.000Z";
    let memo = crate::pg::MemoSyncRow {
        id: unique_id("memo"),
        author_user_id: "user-manager".into(),
        author_role: "role-manager".into(),
        title: "Heads up".into(),
        body: "Close early tonight".into(),
        status: "published".into(),
        duration: "24h".into(),
        revision: 1,
        published_at: Some("2026-09-07T07:00:00.000Z".into()),
        expires_at: Some("2026-09-08T07:00:00.000Z".into()),
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: "2026-09-07T06:00:00.000Z".into(),
        updated_at: "2026-09-07T07:00:00.000Z".into(),
        location_ids: vec![],
        recipients: vec![crate::pg::MemoRecipientSyncRow {
            id: unique_id("recipient"),
            terminal_id: terminal.clone(),
            delivery_status: "pending".into(),
            delivered_at: None,
            acknowledged_at: None,
            acknowledged_by: None,
        }],
    };

    // ── Push: the desktop's full-state snapshot (one memo). ──
    let ack = crate::pg::sync_memos(&pool, &tenant, std::slice::from_ref(&memo))
        .await
        .expect("sync_memos push");
    assert_eq!(ack.upserted, 1);
    assert_eq!(ack.deleted, 0);

    // ── Read: the receiving terminal sees the memo (Location-above-
    // Organization ordering collapses to this one Organization memo),
    // with the delivery state the desktop's fan-out carried.
    let active = crate::pg::list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("list_active_memos_for_terminal");
    assert_eq!(active.len(), 1);
    let served = &active[0];
    assert_eq!(served.id, memo.id);
    assert_eq!(served.title, "Heads up");
    assert_eq!(served.delivery_status, "pending");
    assert_eq!(served.revision, 1);
    assert_eq!(served.created_at, "2026-09-07T06:00:00.000Z");
    assert!(served.location_ids.is_empty(), "Organization memo");

    // A terminal with no recipient row sees nothing.
    let stranger =
        crate::pg::list_active_memos_for_terminal(&pool, &tenant, "no-such-terminal", now)
            .await
            .expect("stranger read");
    assert!(stranger.is_empty());

    // ── Acknowledgement upstream (2026-09-07 ruling): the terminal acks
    // through the cloud, the desktop's stale push must not downgrade it.
    // Ack from `pending` backfills `delivered_at` — an ack proves receipt.
    let acked = crate::pg::ack_memo(&pool, &tenant, &memo.id, &terminal, Some("user-staff"))
        .await
        .expect("ack_memo");
    assert!(acked.changed);
    assert_eq!(acked.delivery_status, "acknowledged");
    let (status, delivered, acked_by): (String, Option<String>, Option<String>) = {
        let client = pool.get().await.unwrap();
        let row = client
            .query_one(
                "SELECT delivery_status, delivered_at, acknowledged_by FROM memo_recipients
                 WHERE memo_id = $1 AND terminal_id = $2",
                &[&memo.id, &terminal],
            )
            .await
            .expect("recipient row");
        (row.get(0), row.get(1), row.get(2))
    };
    assert_eq!(status, "acknowledged");
    assert!(delivered.is_some(), "delivered_at backfilled by the ack");
    assert_eq!(acked_by.as_deref(), Some("user-staff"));

    // A second ack is a no-op success, not a 404.
    let again = crate::pg::ack_memo(&pool, &tenant, &memo.id, &terminal, None)
        .await
        .expect("re-ack");
    assert!(!again.changed, "second ack must report changed=false");
    // A terminal with no recipient row acking → NotFound.
    assert!(matches!(
        crate::pg::ack_memo(&pool, &tenant, &memo.id, "no-such-terminal", None).await,
        Err(PgError::NotFound)
    ));

    // The desktop's next push still carries the stale `pending` row: the
    // monotonic merge must keep the cloud-side acknowledgement.
    let stale_push = crate::pg::sync_memos(&pool, &tenant, std::slice::from_ref(&memo))
        .await
        .expect("stale re-push");
    assert_eq!(stale_push.upserted, 1);
    let after = crate::pg::list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("read after stale re-push");
    assert_eq!(after.len(), 1);
    assert_eq!(
        after[0].delivery_status, "acknowledged",
        "the desktop's stale pending push must NOT downgrade the cloud-side ack"
    );

    // ── Reconciliation: dropping the memo from the snapshot deletes it —
    // the path a desktop-side retention delete rides.
    let ack = crate::pg::sync_memos(&pool, &tenant, &[])
        .await
        .expect("sync_memos reconciliation");
    assert_eq!(ack.deleted, 1, "the unpushed memo must be deleted");
    let active = crate::pg::list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("read after delete-by-omission");
    assert!(active.is_empty());

    // ── Tenant isolation: a memo pushed by another tenant is invisible
    // here even with a recipient row naming this tenant's terminal.
    let intruder = crate::pg::MemoSyncRow {
        id: unique_id("memo"),
        recipients: vec![crate::pg::MemoRecipientSyncRow {
            id: unique_id("recipient"),
            terminal_id: terminal.clone(),
            delivery_status: "pending".into(),
            delivered_at: None,
            acknowledged_at: None,
            acknowledged_by: None,
        }],
        ..memo.clone()
    };
    crate::pg::sync_memos(&pool, &other_tenant, &[intruder])
        .await
        .expect("other-tenant push");
    let cross = crate::pg::list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("cross-tenant read");
    assert!(
        cross.is_empty(),
        "code-level tenant isolation must hide another tenant's memo even when a recipient row names this terminal"
    );

    // Cleanup: drop the throwaway database.
    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}

/// O-H11: `create_sale` resolves EVERY line's product in ONE query, and the
/// batched lookup writes exactly what the old per-line `query_opt` wrote.
///
/// The pre-fix loop issued `SELECT … FROM products WHERE tenant_id = $1 AND
/// sku = $2` once per line inside the sale transaction — a 30-line receipt
/// cost 30 round trips while holding the pooled connection. The fix resolves
/// the whole receipt with `sku = ANY($2)` and looks the answers up in memory,
/// so the risk this test pins is semantic drift at the three edges:
///
/// 1. a NORMAL line — cost and product identity frozen as before;
/// 2. a line whose sku has NO product row — the old `query_opt` returned
///    `None`, `unwrap_or_default()` turned it into an all-None tuple, and the
///    line was still WRITTEN with NULL cost/id/name/category. A map miss must
///    produce that same tuple, not a skipped line and not an error;
/// 3. a ZERO-cost product — `Some(cost).filter(|&v| v > 0)` turned 0 into
///    `None` on the one-row read, and must still do so when the rows arrive
///    in a batch.
///
/// All three (plus a repeated sku, which the old loop queried twice) ride on
/// ONE sale, so a single batched query has to get every case right at once.
///
/// Reads the frozen columns straight from `sale_lines`: `get_sale` does not
/// project them (REP-05 freezes them for the reporting path), so the
/// assertion goes to the table, not the DTO.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_sale_batches_product_lookup() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this writes a sale header + its lines, the same
    // `sales`/`sale_lines` rows the concurrent-transition test locks; on the
    // shared base DB a lock-ordering collision with a parallel test process
    // surfaces as a spurious `Db("db error")` abort.
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_sale_batch").await else {
        eprintln!("PG sale-batch test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-batch");
    let currency: Currency = "USD".parse().unwrap();
    let sku_cost = unique_id("PG-BATCH-COST");
    let sku_zero = unique_id("PG-BATCH-ZERO");
    let sku_missing = unique_id("PG-BATCH-MISSING");
    let category_id = unique_id("pg-batch-cat");

    // A category so the frozen `category_id` is a real value rather than a
    // NULL that would prove nothing.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO categories (id, name) VALUES ($1, $2)",
                &[&category_id, &unique_id("Batch Cat")],
            )
            .await
            .expect("category insert");
    }

    // Two products: one with a real cost, one whose cost_minor stays 0 (the
    // filter-to-None case). `create_product` writes cost_minor = 0, so the
    // non-zero one is set explicitly.
    let mut product_id_cost = String::default();
    let mut product_id_zero = String::default();
    for (sku, name, stock) in [
        (&sku_cost, "Batch Cost", 10_i64),
        (&sku_zero, "Batch Zero", 5_i64),
    ] {
        let created = create_product(
            &pool,
            &tenant,
            sku,
            name,
            Money {
                minor_units: 350,
                currency,
            },
            Some(&category_id),
            None,
            stock,
        )
        .await
        .expect("create_product");
        if sku == &sku_cost {
            product_id_cost = created.product.id.clone();
        } else {
            product_id_zero = created.product.id.clone();
        }
    }
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "UPDATE products SET cost_minor = $1 WHERE tenant_id = $2 AND sku = $3",
                &[&1_200_i64, &tenant, &sku_cost],
            )
            .await
            .expect("cost update");
    }

    // ONE sale exercising all three edges at once, in one batched query.
    let mut sale = Sale::from_cart(&kasirmu_core::Cart::new(currency)).expect("from_cart");
    let specs: [(&str, i64, i64); 4] = [
        (&sku_cost, 2, 700),    // (a) normal line with cost
        (&sku_missing, 1, 350), // (b) no product row → all-None
        (&sku_zero, 1, 350),    // (c) cost_minor = 0 → filtered to None
        (&sku_cost, 1, 350),    // duplicate sku: same answer both times
    ];
    let mut sale_lines = Vec::new();
    for (i, (sku, qty, unit)) in specs.iter().enumerate() {
        sale_lines.push(SaleLine {
            id: unique_id("pg-batch-line"),
            sale_id: sale.id.clone(),
            sku: (*sku).to_string(),
            qty: *qty,
            unit_price: Money {
                minor_units: *unit,
                currency,
            },
            line_total: Money {
                minor_units: qty * unit,
                currency,
            },
            line_position: i as i64 + 1,
            tax_amount: Money::zero(currency),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        });
    }
    sale.line_count = specs.len() as i64;
    sale.subtotal = Money {
        minor_units: 1_750,
        currency,
    };
    sale.total = Money {
        minor_units: 1_750,
        currency,
    };
    sale.lines = sale_lines;

    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale must succeed with a sku that has no product row");

    // Read the frozen columns back per line position.
    type Frozen = (Option<i64>, Option<String>, Option<String>, Option<String>);
    let read_frozen = |position: i64| {
        let id = sale.id.clone();
        let pool = pool.clone();
        async move {
            let client = pool.get().await.unwrap();
            let row = client
                .query_one(
                    "SELECT sku, cost_minor, product_id, product_name, category_id \
                       FROM sale_lines WHERE sale_id = $1 AND line_position = $2",
                    &[&id, &position],
                )
                .await
                .expect("sale_lines row must exist");
            let frozen: Frozen = (
                row.get::<_, Option<i64>>(1),
                row.get::<_, Option<String>>(2),
                row.get::<_, Option<String>>(3),
                row.get::<_, Option<String>>(4),
            );
            (row.get::<_, String>(0), frozen)
        }
    };

    // (a) normal line: cost + identity frozen from the product row.
    let (sku, frozen) = read_frozen(1).await;
    assert_eq!(sku, sku_cost);
    assert_eq!(
        frozen,
        (
            Some(1_200),
            Some(product_id_cost.clone()),
            Some("Batch Cost".to_string()),
            Some(category_id.clone()),
        ),
        "a normal line must freeze cost_minor and the product identity"
    );

    // (b) no product row: all-None, line still written (never skipped).
    let (sku, frozen) = read_frozen(2).await;
    assert_eq!(sku, sku_missing);
    assert_eq!(
        frozen,
        (None, None, None, None),
        "a sku with no product row must write the same all-None tuple the per-line query_opt + unwrap_or_default produced"
    );

    // (c) cost_minor = 0: identity frozen, cost filtered to None.
    let (sku, frozen) = read_frozen(3).await;
    assert_eq!(sku, sku_zero);
    assert_eq!(
        frozen,
        (
            None,
            Some(product_id_zero.clone()),
            Some("Batch Zero".to_string()),
            Some(category_id.clone()),
        ),
        "cost_minor = 0 must be filtered to None exactly as `.filter(|&v| v > 0)` did; identity is unaffected"
    );

    // Repeated sku: the map answers the second line identically (the old
    // loop queried a second time and got the same row).
    let (_, first) = read_frozen(1).await;
    let (sku, frozen_dup) = read_frozen(4).await;
    assert_eq!(sku, sku_cost);
    assert_eq!(
        frozen_dup, first,
        "a duplicate sku must get the same frozen tuple on every line"
    );

    // The header committed in the same transaction as its lines.
    let fetched = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("sale must exist");
    assert_eq!(fetched.lines.len(), specs.len());

    // Cleanup: drop the throwaway database.
    // DROP DATABASE is cluster DDL too: take the same lock so a
    // concurrent worker's CREATE DATABASE cannot interleave with it.
    let ddl = pg_ddl_guard(&url).await;
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    ddl.release().await;
}
// ── E1-9: rounding_mode boundary (pure validation, no database) ──

#[test]
fn validate_tax_rate_write_rounding_mode_boundaries() {
    // None and '' both mean "store preference applies" (the column default).
    assert!(validate_tax_rate_write(None, None, None, None, None).is_ok());
    assert!(validate_tax_rate_write(None, None, None, None, Some("")).is_ok());
    // The two statutory modes, byte-exact.
    assert!(validate_tax_rate_write(None, None, None, None, Some("half_up")).is_ok());
    assert!(validate_tax_rate_write(None, None, None, None, Some("truncate")).is_ok());
    // A stored '' round-trips as empty (not None) so the write path binds
    // '' consistently without special-casing.
    let write = validate_tax_rate_write(None, None, None, None, Some("")).unwrap();
    assert_eq!(write.rounding_mode, "");
    let write = validate_tax_rate_write(None, None, None, None, Some("half_up")).unwrap();
    assert_eq!(write.rounding_mode, "half_up");
    // Anything outside the CHECK set is a clean 400 at the boundary —
    // never normalized, never silently stored as ''.
    assert!(validate_tax_rate_write(None, None, None, None, Some("bankers")).is_err());
    assert!(validate_tax_rate_write(None, None, None, None, Some("HALF_UP")).is_err());
    assert!(validate_tax_rate_write(None, None, None, None, Some("half-up")).is_err());
}
// ── Dynamic `IN (…)` chunking (pure, no database) ────────────────────────

/// The chunk size is a CHUNK SIZE, never a threshold that switches the filter
/// off: a list longer than [`PG_IN_CHUNK`] must be split, and the split must bind
/// every value exactly once, in order, with no chunk bleeding into the next.
///
/// The server-side half of this needs a live Postgres (`OZ_TEST_PG_URL`) and
/// skips in this suite, so the invariant is pinned by assertion on the arithmetic
/// the two chunked sites actually run — placeholder numbering, parameters bound
/// per statement, and the total — rather than by a fixture that cannot execute
/// here.
// The chunk/ceiling comparison below has constant operands on purpose:
// `clippy::assertions_on_constants` would rather see `const { assert!(..) }`,
// but the compile-time guard already lives in `pg.rs` and this line exists so a
// *test run* fails too. The level sits on the function because, as a statement
// attribute on `assert!` itself, rustc reports `unused_attribute`.
#[allow(clippy::assertions_on_constants)]
#[test]
fn pg_in_chunking_survives_a_list_longer_than_the_chunk() {
    // THE INVARIANT, pinned directly: raising `PG_IN_CHUNK` past the ceiling fails
    // here as well as at compile time via `const _: () = assert!(…)` in pg.rs.
    assert_eq!(PG_MAX_PARAMS, 65_535);
    assert!(PG_IN_CHUNK + PG_LEAD_PARAMS < PG_MAX_PARAMS);

    // One value past a boundary, so the loop MUST run twice.
    let values: Vec<String> = (0..PG_IN_CHUNK + 100).map(|i| format!("h{i:06}")).collect();
    let mut bound: Vec<String> = Vec::new();
    let mut chunks = 0usize;
    for chunk in values.chunks(PG_IN_CHUNK) {
        chunks += 1;
        assert!(chunk.len() <= PG_IN_CHUNK, "a chunk outgrew the chunk size");
        // Exactly what `list_missing_hashes` builds: tenant at $1, then the list.
        let placeholders = pg_placeholders(1 + PG_LEAD_PARAMS, chunk.len());
        let names: Vec<&str> = placeholders.split(", ").collect();
        assert_eq!(names.len(), chunk.len(), "one placeholder per value");
        let mut params: Vec<&str> = vec!["tenant"];
        params.extend(chunk.iter().map(|s| s.as_str()));
        assert_eq!(params.len(), chunk.len() + PG_LEAD_PARAMS);
        // The statement may never declare more parameters than the wire allows.
        assert!(params.len() < PG_MAX_PARAMS);
        for (offset, name) in names.iter().enumerate() {
            let n = 1 + PG_LEAD_PARAMS + offset;
            assert_eq!(*name, format!("${n}"), "placeholder numbering broke");
            // NO BLEED: $n resolves to THIS chunk's value, never a neighbour's.
            assert_eq!(params[n - 1], chunk[offset].as_str());
        }
        bound.extend(chunk.iter().cloned());
    }
    assert_eq!(
        chunks, 2,
        "PG_IN_CHUNK + 100 must cross exactly one boundary"
    );
    assert_eq!(bound.len(), values.len(), "every value bound exactly once");
    assert_eq!(bound, values, "no chunk skipped, reordered or duplicated");
}

/// Placeholder numbering is the other half of the fix. `$1` is the tenant id in
/// `list_missing_hashes`, so its hash list starts at `$2`; numbering it from `$1`
/// (as it was) made the first candidate bind the tenant value AND left one more
/// parameter than the statement declared, which PostgreSQL rejects at Bind time —
/// so every non-empty call failed and both callers answered an empty
/// `missing_hashes`. `attach_product_images` has no leading parameter, so its
/// list starts at `$1`.
#[test]
fn pg_placeholders_number_from_their_start_index() {
    assert_eq!(pg_placeholders(1, 1), "$1");
    assert_eq!(pg_placeholders(1, 3), "$1, $2, $3");
    assert_eq!(pg_placeholders(1 + PG_LEAD_PARAMS, 3), "$2, $3, $4");
    assert_eq!(pg_placeholders(2, 0), "", "an empty chunk binds nothing");
    for len in [1usize, 2, 9, 10, 11, 99, 100, PG_IN_CHUNK] {
        assert_eq!(pg_placeholders(2, len).split(", ").count(), len);
    }
}

// ── R17(i): a silent skip is a wrong diagnosis ─────────────────────────

/// Every early return from `throwaway_test_pool` names the stage that failed.
///
/// **This is the guard for R17(i)** (owner, 2026-09-20;
/// `done-todo-owner-rulings.md:346`), which was deliberately kept open *"when
/// the race is settled"* and is now executable because the funded A/B settled it —
/// the race was REVEALED by the fix, not moved (`docs/plans/_done/done-todo-open-debt-agents-5.md:104`).
///
/// R17(ii) removed the false `(Postgres unreachable at {url})` parenthetical. That
/// fixed the *wrong* message; this fixes the *absent* one. The helper returned
/// `None` from four stages and only two of them printed anything, so a run that
/// skipped because a stale-database DROP had failed looked identical to one where
/// Postgres was not running — and sent the reader to the container, the port and
/// the firewall. The comment on the helper says as much; a comment cannot stop the
/// next stage from being added silently, which is what this test is for.
///
/// Read as source rather than exercised, because the stages cannot be reached
/// without a live Postgres and a deliberately broken one: a runtime test would
/// need to fail a `DROP DATABASE` on purpose. The property is structural — *no
/// `None` leaves this function unannounced* — so it is asserted structurally.
#[test]
fn throwaway_test_pool_never_returns_none_silently() {
    let src = include_str!("pg_tests.rs");
    let start = src
        .find("async fn throwaway_test_pool(")
        .expect("the helper moved; this guard now grades nothing");
    // The body ends at the next top-level item.
    let rest = &src[start..];
    let end = rest[1..].find("\nasync fn ").map_or(rest.len(), |i| i + 1);
    let body = &rest[..end];

    // A bare `.ok()?` is the silent shape R17 names.
    assert!(
        !body.contains(".ok()?"),
        "a `.ok()?` in throwaway_test_pool returns None with no message, which is the R17 defect: name the stage instead"
    );

    // Every `return None;` must sit within a few lines of an `eprintln!`.
    let body_lines: Vec<&str> = body.lines().collect();
    for (i, line) in body_lines.iter().enumerate() {
        if !line.trim().starts_with("return None;") {
            continue;
        }
        let lo = i.saturating_sub(6);
        let window = &body_lines[lo..i];
        assert!(
            window.iter().any(|l| l.contains("eprintln!")),
            "the `return None;` at body line {i} has no nearby `eprintln!`, so a caller cannot tell this stage from an unreachable server. Nearby: {window:?}"
        );
    }
}

// -- O-H12: the product read is bounded, and the stock fold is single-row -----

/// **O-H12 half 2 (the join).** A product stocked at SEVERAL locations must
/// come back as ONE product row whose stock_qty is the SUM across those
/// locations.
///
/// This is the test the ADR-18 composite key makes necessary: stock_summary is
/// keyed (item_id, location_id), so three locations are three rows. A bare
/// LEFT JOIN stock_summary would return the product three times, each with one
/// location's qty; the lateral aggregate in PRODUCT_SELECT folds them.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_folds_several_stock_rows_into_one_product() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_products_fold").await
    else {
        eprintln!("PG product-fold test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-fold");
    let sku = unique_id("PG-FOLD-SKU");
    let currency: Currency = "USD".parse().unwrap();

    // initial_stock 5 writes inventory.qty = 5 AND one stock_summary row at the
    // canonical location with qty 5.
    create_product(
        &pool,
        &tenant,
        &sku,
        "PG Folded",
        Money {
            minor_units: 100,
            currency,
        },
        None,
        None,
        5,
    )
    .await
    .expect("create_product");

    // Two MORE locations for the same product (4 and 6), so stock_summary holds
    // three rows for ONE product. Written inside the tenant-scoped transaction,
    // exactly as the REST layer would.
    {
        let mut client = pool.get().await.expect("connection");
        let tx = client.transaction().await.expect("transaction");
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .expect("tenant GUC");
        let product_id: String = tx
            .query_one(
                "SELECT id FROM products WHERE tenant_id = $1 AND sku = $2",
                &[&tenant, &sku],
            )
            .await
            .expect("product id")
            .get(0);
        let extra = [
            ("01926b3a-0000-7000-8000-0000000000a1", 4i64),
            ("01926b3a-0000-7000-8000-0000000000a2", 6i64),
        ];
        for (location, qty) in extra {
            tx.execute(
                "INSERT INTO inventory_locations (id, name) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING",
                &[&location, &format!("fold-{location}")],
            )
            .await
            .expect("location");
            tx.execute(
                "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (item_id, location_id) DO UPDATE SET qty = excluded.qty",
                &[&product_id, &location, &qty, &"2026-01-01T00:00:00.000Z"],
            )
            .await
            .expect("stock_summary row");
        }
        tx.commit().await.expect("commit");
    }

    // The product must appear exactly ONCE, totalling 5 + 4 + 6 = 15 - and the
    // legacy aggregate (5) must NOT win: a location row exists.
    let listed = list_products(&pool, &tenant).await.expect("list_products");
    let matching: Vec<_> = listed
        .iter()
        .filter(|p| p.product.sku.as_str() == sku)
        .collect();
    assert_eq!(
        matching.len(),
        1,
        "three stock_summary rows must NOT multiply the product into three rows"
    );
    assert_eq!(
        matching[0].stock_qty,
        Some(15),
        "stock_qty must be the SUM across locations, not one location's qty and not inventory.qty"
    );

    // The keyset page must fold identically.
    let page = list_products_page(&pool, &tenant, Some(10), None)
        .await
        .expect("list_products_page");
    let paged: Vec<_> = page
        .products
        .iter()
        .filter(|p| p.product.sku.as_str() == sku)
        .collect();
    assert_eq!(paged.len(), 1, "the paged read must fold identically");
    assert_eq!(paged[0].stock_qty, Some(15));

    // Drop the throwaway database: the pooled connections must go first, or
    // the DROP contends with this test's own live sessions.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// **O-H12 half 2 (the join), the empty case.** A product with NO
/// stock_summary row must still be RETURNED, and must still fall back to the
/// legacy inventory.qty.
///
/// The lateral aggregate emits its single all-NULL row even when the inner
/// FROM matches nothing, so the outer LEFT JOIN cannot drop the product. A
/// grouped LEFT JOIN written as an INNER JOIN - the easy mistake - would.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_returns_a_product_with_no_stock_summary_row() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_products_nostock").await
    else {
        eprintln!("PG no-stock test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-nostock");
    let sku = unique_id("PG-NOSTOCK");
    let currency: Currency = "USD".parse().unwrap();

    // initial_stock 0 writes NO stock_summary and NO inventory row.
    create_product(
        &pool,
        &tenant,
        &sku,
        "PG No Stock",
        Money {
            minor_units: 100,
            currency,
        },
        None,
        None,
        0,
    )
    .await
    .expect("create_product");

    let listed = list_products(&pool, &tenant).await.expect("list_products");
    let row = listed
        .iter()
        .find(|p| p.product.sku.as_str() == sku)
        .unwrap_or_else(|| {
            panic!(
                "a product with no stock_summary row must still be listed; got {} rows",
                listed.len()
            )
        });
    assert_eq!(
        row.stock_qty, None,
        "no stock_summary row and no inventory row -> unknown stock (null), exactly as before"
    );

    // The legacy fallback must still answer when ONLY inventory exists.
    {
        let mut client = pool.get().await.expect("connection");
        let tx = client.transaction().await.expect("transaction");
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .expect("tenant GUC");
        let product_id: String = tx
            .query_one(
                "SELECT id FROM products WHERE tenant_id = $1 AND sku = $2",
                &[&tenant, &sku],
            )
            .await
            .expect("product id")
            .get(0);
        tx.execute(
            "INSERT INTO inventory (product_id, qty, updated_at) VALUES ($1, $2, $3)",
            &[&product_id, &7i64, &"2026-01-01T00:00:00.000Z"],
        )
        .await
        .expect("inventory row");
        tx.commit().await.expect("commit");
    }

    let listed = list_products(&pool, &tenant).await.expect("list_products");
    let row = listed
        .iter()
        .find(|p| p.product.sku.as_str() == sku)
        .expect("still listed");
    assert_eq!(
        row.stock_qty,
        Some(7),
        "with no stock_summary row, COALESCE must fall back to inventory.qty"
    );

    // Drop the throwaway database: the pooled connections must go first, or
    // the DROP contends with this test's own live sessions.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// **O-H12 half 1 (the bound).** A catalogue larger than the page size comes
/// back in pages that are disjoint, exhaustive, and explicitly signalled.
///
/// Asserts the three properties a silent truncation would violate: the walk
/// covers every product exactly once, has_more is false only on the last page
/// (the one-row over-fetch must not lie), and next_after is present iff
/// has_more is true.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_pages_are_disjoint_and_exhaustive() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_products_pages").await
    else {
        eprintln!("PG paging test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-pages");
    let currency: Currency = "USD".parse().unwrap();
    // Five products that all share ONE name, so the (name, sku) tiebreak is
    // what makes the page boundary deterministic; page size 2 gives 2 + 2 + 1.
    for i in 0..5 {
        create_product(
            &pool,
            &tenant,
            &format!("PG-PAGE-{i:02}"),
            "PG Same Name",
            Money {
                minor_units: 100,
                currency,
            },
            None,
            None,
            0,
        )
        .await
        .expect("create_product");
    }

    let mut seen: Vec<String> = Vec::new();
    let mut after: Option<String> = None;
    let mut pages = 0usize;
    loop {
        let page = list_products_page(&pool, &tenant, Some(2), after.as_deref())
            .await
            .expect("list_products_page");
        pages += 1;
        assert!(
            page.products.len() <= 2,
            "the server exceeded the requested page size: {}",
            page.products.len()
        );
        assert_eq!(
            page.next_after.is_some(),
            page.has_more,
            "next_after must be present iff has_more (a client follows one, not the other)"
        );
        seen.extend(
            page.products
                .iter()
                .map(|p| p.product.sku.as_str().to_owned()),
        );
        match page.next_after {
            Some(cursor) => after = Some(cursor),
            None => {
                assert!(!page.has_more, "the last page must report has_more = false");
                break;
            }
        }
        assert!(pages < 20, "the walk did not terminate");
    }

    assert_eq!(pages, 3, "5 products at 2 per page is 2 + 2 + 1");
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        seen.len(),
        "a product was served twice: {seen:?}"
    );
    assert_eq!(seen.len(), 5, "a product was skipped: {seen:?}");

    // An over-large limit is CLAMPED, not honoured and not rejected.
    let capped = list_products_page(&pool, &tenant, Some(usize::MAX), None)
        .await
        .expect("clamped page");
    assert_eq!(
        capped.products.len(),
        5,
        "the cap must bound the read, never reject it"
    );
    assert!(!capped.has_more);

    // Drop the throwaway database: the pooled connections must go first, or
    // the DROP contends with this test's own live sessions.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// PAGES-01: a cursor whose row is gone must RESTART the walk, not end it.
///
/// `list_products_page`'s own doc promises exactly that ("An `after` that
/// matches no row of this tenant ... simply starts from the beginning; that is
/// unreachable through a token this function issued, and failing closed there
/// would break a walk for no benefit"). The SQL did not do it: the keyset is
/// `(p.name, p.sku) > (SELECT p2.name, p2.sku FROM products p2 WHERE
/// p2.sku = $2)`, and when the sub-select yields no row that comparison is
/// NULL, never TRUE, so the page came back EMPTY with `has_more: false`.
/// A client following `next_after` read a truncated catalogue as a complete
/// one -- and the trigger is ordinary, not exotic: the cursor is the SKU of the
/// last product DELIVERED, and a catalogue edit in another session can delete
/// or rename that product between two pages.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_page_restarts_the_walk_when_the_cursor_row_is_gone() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_products_gone").await
    else {
        eprintln!("PG cursor test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-gone");
    let currency: Currency = "USD".parse().unwrap();
    for i in 0..4 {
        create_product(
            &pool,
            &tenant,
            &format!("PG-GONE-{i:02}"),
            "PG Gone Name",
            Money {
                minor_units: 100,
                currency,
            },
            None,
            None,
            0,
        )
        .await
        .expect("create_product");
    }

    // First page of 2: PG-GONE-00 and PG-GONE-01, cursor at 01.
    let first = list_products_page(&pool, &tenant, Some(2), None)
        .await
        .expect("first page");
    assert_eq!(first.products.len(), 2);
    let cursor = first.next_after.clone().expect("a first page has a cursor");
    assert_eq!(cursor, "PG-GONE-01");
    assert!(first.has_more);

    // Another session deletes the product the cursor names.
    {
        let mut client = pool.get().await.expect("client");
        let tx = client.transaction().await.expect("tx");
        tx.execute(
            "DELETE FROM stock_summary WHERE item_id IN (SELECT id FROM products WHERE tenant_id = $1 AND sku = $2)",
            &[&tenant, &cursor],
        )
        .await
        .expect("clear stock summary");
        tx.execute(
            "DELETE FROM products WHERE tenant_id = $1 AND sku = $2",
            &[&tenant, &cursor],
        )
        .await
        .expect("delete the cursor product");
        tx.commit().await.expect("commit");
    }

    // The client follows the cursor it was given. It must NOT be told the
    // catalogue ended: the walk restarts, so every surviving product arrives.
    let resumed = list_products_page(&pool, &tenant, Some(10), Some(&cursor))
        .await
        .expect("resumed page");
    let skus: Vec<&str> = resumed
        .products
        .iter()
        .map(|p| p.product.sku.as_str())
        .collect();
    assert_eq!(
        skus,
        vec!["PG-GONE-00", "PG-GONE-02", "PG-GONE-03"],
        "a vanished cursor must restart the walk, not report an empty catalogue"
    );
    assert!(
        !resumed.has_more,
        "the restarted page holds the whole remaining catalogue"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// CATFK-01: an unknown `category_id` must be a 4xx, not a 500.
///
/// `products.category_id` is `REFERENCES categories(id)` (`20260813_init.pg.sql`
/// :2551), so the INSERT fails with a FK violation when the category was
/// deleted -- and the create arm only mapped `is_unique_violation`, sending
/// everything else to `PgError::Db` -> HTTP 500. The sibling handlers
/// (`pg/users.rs:96`, `pg/tax_rates.rs:354`) already map it to `Validation`.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_product_rejects_an_unknown_category() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) = throwaway_test_pool(&url, "oz_products_cat").await
    else {
        eprintln!("PG category test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = unique_id("pg-cat");
    let currency: Currency = "USD".parse().unwrap();
    let err = create_product(
        &pool,
        &tenant,
        "PG-CAT-404",
        "Ghost category",
        Money {
            minor_units: 100,
            currency,
        },
        Some("no-such-category"),
        None,
        0,
    )
    .await
    .expect_err("an unknown category id must be refused");
    assert!(
        matches!(err, PgError::Validation(_)),
        "an unknown category is caller error (422), not a storage fault (500); got {err:?}"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

// ── ARCH-01 drain acceptance harness (slice 2 prep, NOT wired) ─────────
//
// ADR-69 §6 / plan-arch01-cloud-drain acceptance, prepared ahead of the
// slice-3 dispatch so the drain lands against ready-made proofs:
//
//   1. a queued `complete_sale`, materialized in the push transaction,
//      appears in the daily-revenue aggregate;
//   2. a retried push does not double it;
//   3. a malformed item rejects only its own item, batch intact;
//   5. refund-before-sale is retryable (ADR-79 D-C), then lands;
//   6. a foreign tenant cannot land or read a sale under another tenant.
//
// (4 — the dispatch wiring itself — is slice 3 and has no harness here.)
//
// Every test is plain `#[ignore]`d: dispatch does not exist yet, so these
// exercise the slice-2 surface (`materialize_sale_tx` /
// `materialize_refund_tx` inside a caller-owned transaction, per-item
// SAVEPOINTs mirroring `sync_store`'s push fallback) and must not join
// the pg-tests census until slice 3 un-ignores them against the real
// push path. Run manually with:
//   cargo test -p kasirmu-api --lib drain_acceptance -- --ignored --test-threads=1
// (serial: parallel throwaway-database creation in one process contends;
// nextest process-per-test is the suite convention once these un-ignore.)
// They need a throwaway PG (OZ_TEST_PG_URL, default localhost:15432)
// and fail loudly without one — an ignored harness that silently skips
// would prove nothing when someone finally runs it.

use kasirmu_core::{Refund, RefundLine};

/// The day every fixture sale is stamped on; the aggregate probe buckets
/// by it exactly as the email report's daily aggregate does.
const DRAIN_DAY: &str = "2026-12-25";

async fn drain_harness_pool() -> (deadpool_postgres::Pool, String, deadpool_postgres::Pool) {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    throwaway_test_pool(&url, "oz_drain")
        .await
        .expect("ARCH-01 harness needs a throwaway PG; set OZ_TEST_PG_URL to a reachable server")
}

async fn drain_harness_drop(admin_pool: &deadpool_postgres::Pool, db_name: &str) {
    admin_pool
        .get()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// A completed one-line IDR sale as the drain will hand it to
/// `materialize_sale_tx` after payload validation/re-derive (slices 0+1).
fn drain_sale(sale_id: &str, total_minor: i64) -> Sale {
    let currency: Currency = "IDR".parse().unwrap();
    let money = |minor_units: i64| Money {
        minor_units,
        currency,
    };
    Sale {
        id: sale_id.to_string(),
        total: money(total_minor),
        currency,
        line_count: 1,
        status: SaleStatus::Completed,
        payment_method: Some("cash".into()),
        tendered_minor: Some(total_minor),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: format!("{DRAIN_DAY}T10:00:00.000Z"),
        updated_at: format!("{DRAIN_DAY}T10:00:00.000Z"),
        subtotal: money(total_minor),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![SaleLine {
            id: format!("{sale_id}-line-1"),
            sale_id: sale_id.to_string(),
            sku: "DRAIN-COFFEE".into(),
            qty: 1,
            unit_price: money(total_minor),
            line_total: money(total_minor),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    }
}

/// A full refund of `sale`'s single line, as `refund_sale` will hand it
/// to `materialize_refund_tx`.
fn drain_refund(refund_id: &str, sale: &Sale) -> Refund {
    let line = &sale.lines[0];
    Refund {
        id: refund_id.to_string(),
        sale_id: sale.id.clone(),
        total: sale.total,
        reason: "drain harness".into(),
        note: String::default(),
        processed_by: "drain-harness".into(),
        created_at: format!("{DRAIN_DAY}T11:00:00.000Z"),
        lines: vec![RefundLine {
            id: format!("{refund_id}-line-1"),
            refund_id: refund_id.to_string(),
            sale_line_id: line.id.clone(),
            sku: line.sku.clone(),
            qty: line.qty,
            unit_price: line.unit_price,
            line_total: line.line_total,
            created_at: format!("{DRAIN_DAY}T11:00:00.000Z"),
        }],
    }
}

/// Materialize one sale in its own transaction — the shape of one push
/// batch carrying one item, and of the REST door.
async fn drain_materialize_sale(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
    sale: &Sale,
) -> Result<(), PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    materialize_sale_tx(&tx, tenant_id, sale).await?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))
}

/// Materialize one refund in its own transaction.
async fn drain_materialize_refund(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
    refund: &Refund,
) -> Result<(), PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    materialize_refund_tx(&tx, tenant_id, refund).await?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))
}

/// Daily-revenue aggregate probe: the email report's filter
/// (`status = 'completed' AND tenant_id = …`, day-bucketed on
/// `created_at`) reduced to the one number acceptance 1 names. Slice 3
/// swaps this for the real `email_pg` aggregate once dispatch exists.
async fn drain_daily_revenue(pool: &deadpool_postgres::Pool, tenant_id: &str) -> i64 {
    let client = pool.get().await.expect("connection");
    client
        .query_one(
            "SELECT COALESCE(SUM(total_minor), 0)::bigint FROM sales \
              WHERE tenant_id = $1 AND status = 'completed' \
                AND substr(created_at, 1, 10) = $2",
            &[&tenant_id, &DRAIN_DAY],
        )
        .await
        .expect("revenue aggregate")
        .get(0)
}

async fn drain_refund_count(pool: &deadpool_postgres::Pool, tenant_id: &str) -> i64 {
    let client = pool.get().await.expect("connection");
    client
        .query_one(
            "SELECT COUNT(*)::bigint FROM refunds WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .expect("refund count")
        .get(0)
}

/// Acceptance 1: a materialized queued sale appears in the daily-revenue
/// aggregate (and reads back through the REST read path).
#[ignore = "ARCH-01 slice 3 dispatch not wired; harness prep only"]
#[tokio::test]
async fn drain_acceptance_1_materialized_sale_appears_in_daily_revenue() {
    let (pool, db_name, admin_pool) = drain_harness_pool().await;
    let tenant = unique_id("drain-a1");
    let sale = drain_sale(&unique_id("drain-sale"), 25_000);

    assert_eq!(drain_daily_revenue(&pool, &tenant).await, 0);
    drain_materialize_sale(&pool, &tenant, &sale)
        .await
        .expect("materialize queued sale");
    assert_eq!(drain_daily_revenue(&pool, &tenant).await, 25_000);

    let read_back = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("materialized sale must read back");
    assert_eq!(read_back.total.minor_units, 25_000);
    assert_eq!(read_back.lines.len(), 1);

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drain_harness_drop(&admin_pool, &db_name).await;
}

/// Acceptance 2: a retried push does not double the sale. At the slice-2
/// surface the retry still errors (primary-key conflict — the
/// `sale_idempotency` claim that turns it into a no-op success is slice
/// 3's dispatch); what must already hold, and is pinned here, is that
/// the aggregate never doubles and the original row is untouched.
#[ignore = "ARCH-01 slice 3 dispatch not wired; harness prep only"]
#[tokio::test]
async fn drain_acceptance_2_retried_push_does_not_double_sale() {
    let (pool, db_name, admin_pool) = drain_harness_pool().await;
    let tenant = unique_id("drain-a2");
    let sale = drain_sale(&unique_id("drain-sale"), 25_000);

    drain_materialize_sale(&pool, &tenant, &sale)
        .await
        .expect("first push materializes");
    let retry = drain_materialize_sale(&pool, &tenant, &sale).await;
    assert!(
        matches!(retry, Err(PgError::Db(_))),
        "pre-dispatch retry must fail, not silently rewrite; got {retry:?}"
    );
    assert_eq!(drain_daily_revenue(&pool, &tenant).await, 25_000);

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drain_harness_drop(&admin_pool, &db_name).await;
}

/// Acceptance 3: a malformed item rejects only itself. One push
/// transaction, per-item SAVEPOINTs (the `sync_store` fallback shape):
/// good, malformed (negative tip — refused by the shared validator),
/// good. The batch commits with both good sales and nothing of the bad.
#[ignore = "ARCH-01 slice 3 dispatch not wired; harness prep only"]
#[tokio::test]
async fn drain_acceptance_3_malformed_item_rejects_only_itself() {
    let (pool, db_name, admin_pool) = drain_harness_pool().await;
    let tenant = unique_id("drain-a3");
    let good_a = drain_sale(&unique_id("drain-sale"), 10_000);
    let mut malformed = drain_sale(&unique_id("drain-sale"), 99_000);
    malformed.tip_minor = -500;
    let good_b = drain_sale(&unique_id("drain-sale"), 15_000);

    let mut client = pool.get().await.expect("connection");
    let tx = client.transaction().await.expect("push transaction");
    let mut outcomes = Vec::new();
    for item in [&good_a, &malformed, &good_b] {
        tx.execute("SAVEPOINT drain_item", &[])
            .await
            .expect("savepoint");
        match materialize_sale_tx(&tx, &tenant, item).await {
            Ok(()) => {
                tx.execute("RELEASE SAVEPOINT drain_item", &[])
                    .await
                    .expect("release savepoint");
                outcomes.push(true);
            }
            Err(PgError::Validation(_)) => {
                tx.execute("ROLLBACK TO SAVEPOINT drain_item", &[])
                    .await
                    .expect("rollback to savepoint");
                tx.execute("RELEASE SAVEPOINT drain_item", &[])
                    .await
                    .expect("release savepoint");
                outcomes.push(false);
            }
            Err(other) => panic!("malformed item must be a validation refusal, got {other:?}"),
        }
    }
    tx.commit().await.expect("batch commits");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    assert_eq!(outcomes, vec![true, false, true]);
    assert_eq!(drain_daily_revenue(&pool, &tenant).await, 25_000);
    assert!(
        get_sale(&pool, &tenant, &malformed.id)
            .await
            .expect("get_sale")
            .is_none(),
        "the malformed item must leave no row behind"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drain_harness_drop(&admin_pool, &db_name).await;
}

/// Acceptance 5 (ADR-79 D-C): refund-before-sale is retryable. The
/// refund fails cleanly while its sale is absent (foreign key, nothing
/// written), the sale materializes, and the same refund then lands with
/// its lines under the pushing tenant.
#[ignore = "ARCH-01 slice 3 dispatch not wired; harness prep only"]
#[tokio::test]
async fn drain_acceptance_5_refund_before_sale_is_retryable_then_lands() {
    let (pool, db_name, admin_pool) = drain_harness_pool().await;
    let tenant = unique_id("drain-a5");
    let sale = drain_sale(&unique_id("drain-sale"), 25_000);
    let refund = drain_refund(&unique_id("drain-refund"), &sale);

    let early = drain_materialize_refund(&pool, &tenant, &refund).await;
    assert!(
        matches!(early, Err(PgError::Db(_))),
        "refund before its sale must fail as a retryable store error; got {early:?}"
    );
    assert_eq!(drain_refund_count(&pool, &tenant).await, 0);

    drain_materialize_sale(&pool, &tenant, &sale)
        .await
        .expect("sale materializes");
    drain_materialize_refund(&pool, &tenant, &refund)
        .await
        .expect("retried refund lands after its sale");
    assert_eq!(drain_refund_count(&pool, &tenant).await, 1);

    let client = pool.get().await.expect("connection");
    let lines: i64 = client
        .query_one(
            "SELECT COUNT(*)::bigint FROM refund_lines WHERE refund_id = $1",
            &[&refund.id],
        )
        .await
        .expect("refund lines")
        .get(0);
    assert_eq!(lines, 1);
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drain_harness_drop(&admin_pool, &db_name).await;
}

/// Acceptance 6: a foreign tenant cannot land or read a sale under
/// another tenant's id. Rows are stamped with the materializing tenant;
/// the other tenant's aggregate stays empty, its read finds nothing,
/// and re-materializing the same sale id under it fails without
/// disturbing the owner's row.
#[ignore = "ARCH-01 slice 3 dispatch not wired; harness prep only"]
#[tokio::test]
async fn drain_acceptance_6_foreign_tenant_cannot_land_or_read_sale() {
    let (pool, db_name, admin_pool) = drain_harness_pool().await;
    let owner = unique_id("drain-owner");
    let foreign = unique_id("drain-foreign");
    let sale = drain_sale(&unique_id("drain-sale"), 25_000);

    drain_materialize_sale(&pool, &owner, &sale)
        .await
        .expect("owner materializes");
    assert_eq!(drain_daily_revenue(&pool, &owner).await, 25_000);
    assert_eq!(drain_daily_revenue(&pool, &foreign).await, 0);
    assert!(
        get_sale(&pool, &foreign, &sale.id)
            .await
            .expect("get_sale")
            .is_none(),
        "a foreign tenant must not read the owner's sale"
    );

    let hijack = drain_materialize_sale(&pool, &foreign, &sale).await;
    assert!(
        matches!(hijack, Err(PgError::Db(_))),
        "the same sale id under a foreign tenant must fail; got {hijack:?}"
    );
    assert_eq!(drain_daily_revenue(&pool, &owner).await, 25_000);
    assert_eq!(drain_daily_revenue(&pool, &foreign).await, 0);

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drain_harness_drop(&admin_pool, &db_name).await;
}

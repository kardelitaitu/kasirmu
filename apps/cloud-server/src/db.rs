/*
last audited 25-07-26 by RSA-Agent (cloud-server slice A: verified; merges prior 19-07-26 stamp)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: clean — sharded token buckets with per-route configs and background cleanup; unwraps carry SAFETY comments on static metric names; panic guards are deliberate pool-type mismatches; sweep found no SQL interpolation. Prior 19-07-26 stamp: 6 unsafe blocks in cfg(test) only (std::env::set_var/remove_var, Rust 2024 edition) with SAFETY comments
next: none | perf: N/A
*/

//! Database abstraction for the cloud server.
//!
//! Supports two backends determined by environment variables:
//!
//! - **SQLite** (default): `OZ_DB_PATH` env var (defaults to `kasir.db`)
//! - **PostgreSQL**: `DATABASE_URL` env var (must start with `postgres://`)
//!
//! # Usage
//!
//! ```no_run
//! let config = CloudServerConfig::from_env()?;
//! let pool = DbPool::from_config(&config).await?;
//! let conn = pool.get().await?;
//! ```

use std::str::FromStr;
use std::sync::Arc;

use crate::config::CloudServerConfig;

use tokio::sync::Mutex;
use tracing::{info, warn};

/// A pooled database connection, either SQLite (behind a Mutex) or
/// PostgreSQL (via deadpool).
///
/// Cluster-wide advisory lock key used to serialize PG_INIT schema apply
/// and cutover role mutations across parallel test processes (and two
/// app instances booting simultaneously). Value = ASCII "OZTESTSQ".
pub(crate) const SCHEMA_LOCK_KEY: i64 = 0x4f5a_5445_5354_5351;

#[derive(Clone, Debug)]
pub enum DbPool {
    /// SQLite connection wrapped in `Arc<Mutex<>>` (compatible with
    /// `CloudServerState` and existing handlers).
    Sqlite(Arc<Mutex<rusqlite::Connection>>),
    /// PostgreSQL connection pool from deadpool-postgres.
    Postgres(deadpool_postgres::Pool),
}

impl DbPool {
    /// Create a new `DbPool` from a [`CloudServerConfig`].
    ///
    /// Resolution order:
    /// 1. If `database_url` starts with `postgres://` or `postgresql://`,
    ///    connect to PostgreSQL.
    /// 2. If it is unset or empty (the docker-compose pass-through
    ///    shape), open SQLite from `db_path`.
    /// 3. Anything else is a configuration refusal: a set-but-not-
    ///    Postgres `DATABASE_URL` (typo'd scheme, uppercase scheme,
    ///    another database entirely) must never silently boot on a
    ///    fresh local SQLite file while health goes green on empty
    ///    tenants and writes split-brain away from the real data.
    pub async fn from_config(config: &CloudServerConfig) -> Result<Self, DbError> {
        Self::from_config_with_retries(config, 5).await
    }

    /// Like [`Self::from_config`] but with a caller-chosen PG retry budget.
    /// Production uses the default (5) via [`Self::from_config`]; tests
    /// asserting a connection failure on a dead port pass `1` to skip the
    /// backoff sleeps.
    pub(crate) async fn from_config_with_retries(
        config: &CloudServerConfig,
        max_attempts: u32,
    ) -> Result<Self, DbError> {
        // Trim first: a padded URL from an env file is the same URL,
        // and empty-after-trim is the compose pass-through shape.
        let database_url = config
            .database_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty());
        if let Some(url) = database_url {
            if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
                // Never echo the URL: it carries the password.
                return Err(DbError::Config(
                    "DATABASE_URL is set but does not start with 'postgres://' or \
                     'postgresql://'; refusing to fall back to SQLite"
                        .into(),
                ));
            }
            return Self::connect_postgres_with_retries(
                url,
                config.require_tls,
                config.db_pool_size,
                config.apply_schema,
                max_attempts,
            )
            .await;
        }
        Self::connect_sqlite(&config.db_path)
    }

    /// Detect paths that are obviously non-Linux: a Windows drive-letter
    /// prefix (`C:/…`, `C:\…`), a bare drive letter (`C:…`), or a
    /// backslash separator. On Unix targets the cloud server can never
    /// legitimately use such a path — the usual cause is Git Bash (MSYS)
    /// path conversion mangling a `docker run -e OZ_DB_PATH=…` argument.
    ///
    /// The detector itself is platform-independent so it can be unit-tested
    /// everywhere; only the rejection in [`Self::connect_sqlite`] is Unix-
    /// gated (Windows native dev runs legitimately use Windows paths).
    fn looks_like_windows_path(path: &str) -> bool {
        let bytes = path.as_bytes();
        let drive_letter = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        drive_letter || path.contains('\\')
    }

    /// Connect to a SQLite database at the given path.
    pub fn connect_sqlite(path: &str) -> Result<Self, DbError> {
        // The cloud server is deployed as a Linux container, so a
        // Windows-style `OZ_DB_PATH` can never be valid there — it is almost
        // always a Git Bash (MSYS) path-conversion artifact from
        // `docker run -e OZ_DB_PATH=/tmp/...` (see
        // docs/operations/docker-deployment.md). Fail fast with an actionable
        // message instead of rusqlite's cryptic `unable to open database
        // file`. No-op on Windows native builds, where Windows paths are
        // legitimate (dev runs and unit tests use them).
        if cfg!(unix) && Self::looks_like_windows_path(path) {
            return Err(DbError::Config(format!(
                "OZ_DB_PATH is set to {path:?}, which looks like a Windows path but the cloud \
                 server runs on Linux. This is usually a Git Bash path-conversion artifact: \
                 prefix the docker run command with `MSYS_NO_PATHCONV=1` or pass a container \
                 path such as /data/kasir.db"
            )));
        }
        // rusqlite will not create a missing parent, so a fresh clone with no
        // var/ would fail to open the database at all. Created here rather than
        // in config so that reading the config stays side-effect free.
        if let Some(parent) = std::path::Path::new(path).parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| {
                DbError::Config(format!("cannot create database directory {parent:?}: {e}"))
            })?;
        }
        let mut conn = rusqlite::Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        kasirmu_core::migrations::run(&mut conn)?;
        info!(db = %path, "SQLite database opened and migrations applied");
        Ok(Self::Sqlite(Arc::new(Mutex::new(conn))))
    }

    /// Create an in-memory SQLite database (for tests).
    pub fn connect_sqlite_in_memory() -> Result<Self, DbError> {
        let mut conn = rusqlite::Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        kasirmu_core::migrations::run(&mut conn)?;
        info!("In-memory SQLite database initialized");
        Ok(Self::Sqlite(Arc::new(Mutex::new(conn))))
    }

    /// Connect to a PostgreSQL database via connection URL.
    ///
    /// When `require_tls` is set, the URL must specify `sslmode=require`;
    /// otherwise startup fails rather than allowing a plaintext fallback.
    /// `pool_size` bounds the deadpool connection pool (max open connections).
    /// `max_attempts` controls the connectivity retry budget (5 for production
    /// to handle PG addon startup; tests asserting a connection failure use 1
    /// to avoid 30+ seconds of backoff sleeps).
    ///
    /// When `apply_schema` is true (the default), the full schema (`PG_INIT`)
    /// is applied at startup. Set it to false (via `OZ_APPLY_SCHEMA=0`) for
    /// the post-cutover deployment shape, where the app runs as the
    /// restricted `oz_app` role that only has DML grants — re-running the DDL
    /// would fail with `permission denied for schema public`. The schema is
    /// then applied once by the migration tool as the table owner.
    ///
    /// This is the production entry point (5-attempt retry budget). The
    /// crate is a binary, so the only callers inside the crate are the test
    /// suite; `connect_postgres_with_retries` exists for tests that assert a
    /// failure without burning the backoff sleeps.
    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn connect_postgres(
        url: &str,
        require_tls: bool,
        pool_size: usize,
        apply_schema: bool,
    ) -> Result<Self, DbError> {
        Self::connect_postgres_with_retries(url, require_tls, pool_size, apply_schema, 5).await
    }

    /// Build the deadpool pool (config parse, TLS policy, rustls roots,
    /// bounded timeouts) without touching the network.
    fn build_pg_pool(
        url: &str,
        require_tls: bool,
        pool_size: usize,
    ) -> Result<deadpool_postgres::Pool, DbError> {
        use deadpool_postgres::{Manager, ManagerConfig, RecyclingMethod};

        let config = tokio_postgres::Config::from_str(url)
            .map_err(|e| DbError::Config(format!("invalid DATABASE_URL: {e}")))?;

        if require_tls && config.get_ssl_mode() != tokio_postgres::config::SslMode::Require {
            return Err(DbError::Config(
                "OZ_DB_REQUIRE_TLS=1 requires DATABASE_URL to set `sslmode=require`; \
                 refusing to connect with a plaintext fallback"
                    .into(),
            ));
        }

        let mgr_config = ManagerConfig {
            recycling_method: RecyclingMethod::Fast,
        };
        // TLS via rustls. tokio-postgres honours the connection string's
        // `sslmode` (`disable` | `prefer` | `require`, default `prefer`), so a
        // local plaintext Postgres keeps working while production sets
        // `sslmode=require` for an encrypted connection. Roots come from the
        // platform trust store (ca-certificates in the container image).
        let mut roots = rustls::RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        if !native.errors.is_empty() {
            warn!(
                errors = ?native.errors,
                "some native root certificates failed to load"
            );
        }
        for cert in native.certs {
            roots
                .add(cert)
                .map_err(|e| DbError::Config(format!("failed to add root certificate: {e}")))?;
        }
        // rustls 0.23.48+ deprecates the ring provider for lacking
        // post-quantum key exchange. Switching crypto providers is a
        // deliberate decision, not a dependabot side effect, so keep
        // ring explicitly until that decision is made.
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let tls_config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| DbError::Config(format!("rustls protocol versions: {e}")))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls_config);

        let manager = Manager::from_config(config, tls, mgr_config);

        let pool = deadpool_postgres::Pool::builder(manager)
            .max_size(pool_size)
            // The timeouts need a runtime to sleep on. deadpool's default
            // `rt_tokio_1` feature provides TokioRuntime; binding it here
            // makes the timeout options actually enforceable.
            .runtime(deadpool_postgres::Runtime::Tokio1)
            // Bound the wait for a pool slot: deadpool defaults to an
            // UNBOUNDED wait, so a stalled DB (slow query holding all
            // connections, PG addon hiccup) would hang every request
            // indefinitely — queue buildup, health-check timeout, container
            // restart. Fail fast after 5s instead (the doc's §7.2 "5-20ms
            // typical wait" becomes an upper bound, not a hope).
            .wait_timeout(Some(std::time::Duration::from_secs(5)))
            // Bound connection establishment: a flaky addon must not let a
            // new-connection attempt hang the requesting handler forever.
            .create_timeout(Some(std::time::Duration::from_secs(10)))
            // Bound the recycle (is_closed) check so a wedged pooled
            // connection can't stall checkout. Note: deadpool 0.12 has no
            // max_lifetime/idle_timeout (added in 0.13+); stale connections
            // closed by the PG addon are already caught reactively by
            // RecyclingMethod::Fast's per-checkout is_closed() probe.
            .recycle_timeout(Some(std::time::Duration::from_secs(5)))
            .build()
            .map_err(|e| DbError::Pool(e.to_string()))?;

        Ok(pool)
    }

    /// Verify connectivity with the retry loop; `Ok` on the first
    /// successful `SELECT 1`, otherwise the last error after the budget.
    async fn verify_pg_connectivity(
        pool: &deadpool_postgres::Pool,
        max_attempts: u32,
    ) -> Result<(), DbError> {
        // Verify connectivity with retry loop.
        // PostgreSQL addon may take 30-60s to become ready after deploy.
        // Retry with exponential backoff: 2s, 4s, 8s, 16s, 30s (max 5 attempts = ~60s total).
        let mut last_err = String::default();
        for attempt in 1..=max_attempts {
            let delay = std::time::Duration::from_secs(match attempt {
                1 => 2,
                2 => 4,
                3 => 8,
                4 => 16,
                _ => 30,
            });
            info!(
                attempt,
                delay_secs = delay.as_secs(),
                "attempting PostgreSQL connection"
            );

            match tokio::time::timeout(std::time::Duration::from_secs(10), pool.get()).await {
                Ok(Ok(client)) => {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        client.execute("SELECT 1", &[]),
                    )
                    .await
                    {
                        Ok(Ok(_)) => {
                            info!(attempt, "PostgreSQL connection verified");
                            return Ok(());
                        }
                        Ok(Err(e)) => {
                            last_err = format!("SELECT 1 failed: {e}");
                            warn!(attempt, %last_err, "connection test failed");
                        }
                        Err(_) => {
                            last_err = "SELECT 1 timed out after 5s".into();
                            warn!(attempt, "connection test timed out");
                        }
                    }
                }
                Ok(Err(e)) => {
                    last_err = format!("pool.get() failed: {e}");
                    warn!(attempt, %last_err, "failed to get connection from pool");
                }
                Err(_) => {
                    last_err = "pool.get() timed out after 10s".into();
                    warn!(attempt, "connection attempt timed out");
                }
            }

            if attempt < max_attempts {
                info!(
                    attempt,
                    delay_secs = delay.as_secs(),
                    "retrying after delay"
                );
                tokio::time::sleep(delay).await;
            }
        }

        Err(DbError::Connection(format!(
            "failed to connect to PostgreSQL after {max_attempts} attempts: {last_err}"
        )))
    }

    /// Apply the full schema under the cluster-wide advisory lock.
    async fn apply_pg_schema(pool: &deadpool_postgres::Pool) -> Result<(), DbError> {
        // Get a fresh client for schema migration.
        let migrate_client = tokio::time::timeout(std::time::Duration::from_secs(10), pool.get())
            .await
            .map_err(|_| DbError::Migration("failed to get client for migration: timeout".into()))?
            .map_err(|e| DbError::Migration(format!("failed to get client for migration: {e}")))?;

        // Schema migration can take 10-30s on first boot. Timeout at 60s
        // to prevent indefinite hang if the migration script has issues.
        // Serialize the DDL with a cluster-wide advisory lock: under
        // nextest every PG integration test runs in its own process and
        // several apply PG_INIT to the SAME base DB concurrently, which
        // raced catalog DDL (the recurring flake); the same race exists
        // between two app instances booting at once. The lock is
        // session-scoped, so a crashed process releases it automatically.
        migrate_client
            .batch_execute(&format!("SELECT pg_advisory_lock({SCHEMA_LOCK_KEY});"))
            .await
            .map_err(|e| DbError::Migration(format!("failed to take schema lock: {e}")))?;
        let apply = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            migrate_client.batch_execute(kasirmu_core::migrations::PG_INIT),
        )
        .await
        .map_err(|_| DbError::Migration("schema migration timed out after 60s".into()))?
        .map_err(|e| DbError::Migration(describe_pg_error(&e)));
        let _ = migrate_client
            .batch_execute(&format!("SELECT pg_advisory_unlock({SCHEMA_LOCK_KEY});"))
            .await;
        apply?;
        info!("PostgreSQL database connected and full schema applied");
        Ok(())
    }

    /// Like [`Self::connect_postgres`] but with a caller-chosen retry budget.
    /// Tests that assert a connection failure should pass `max_attempts: 1`
    /// to avoid the 30+ seconds of backoff sleeps the production retry loop
    /// burns on a dead port.
    pub(crate) async fn connect_postgres_with_retries(
        url: &str,
        require_tls: bool,
        pool_size: usize,
        apply_schema: bool,
        max_attempts: u32,
    ) -> Result<Self, DbError> {
        let pool = Self::build_pg_pool(url, require_tls, pool_size)?;
        Self::verify_pg_connectivity(&pool, max_attempts).await?;

        // Apply the full schema — the Postgres port of the SQLite init
        // migration (93 tables, indexes, triggers, seed rows). `batch_execute`
        // sends the whole script as one simple-query message, which Postgres
        // executes in a single implicit transaction, so the migration is
        // atomic as well as idempotent (`IF NOT EXISTS` / `ON CONFLICT DO
        // NOTHING` / `CREATE OR REPLACE`). Skipped when `apply_schema` is
        // false — the post-cutover restricted role (`oz_app`) only has DML
        // grants, so the DDL re-apply would fail; the migration tool applies
        // the schema once as the owner instead.
        if apply_schema {
            Self::apply_pg_schema(&pool).await?;
        } else {
            info!("PostgreSQL database connected (schema application skipped: OZ_APPLY_SCHEMA=0)");
        }
        Ok(Self::Postgres(pool))
    }

    /// Get a raw SQLite connection reference, if this is a SQLite pool.
    /// Panics if called on a PostgreSQL pool.
    pub fn sqlite_conn(&self) -> Arc<Mutex<rusqlite::Connection>> {
        match self {
            Self::Sqlite(conn) => Arc::clone(conn),
            Self::Postgres(_) => {
                panic!("called sqlite_conn() on a PostgreSQL pool")
            }
        }
    }

    /// Get a PostgreSQL client from the pool, if this is a PG pool.
    /// Panics if called on a SQLite pool.
    #[allow(dead_code)]
    pub async fn pg_client(&self) -> Result<deadpool_postgres::Client, DbError> {
        match self {
            Self::Postgres(pool) => pool
                .get()
                .await
                .map_err(|e| DbError::Connection(e.to_string())),
            Self::Sqlite(_) => {
                panic!("called pg_client() on a SQLite pool")
            }
        }
    }

    /// Returns `true` if this is a PostgreSQL pool.
    #[allow(dead_code)]
    pub fn is_postgres(&self) -> bool {
        matches!(self, Self::Postgres(_))
    }

    /// Returns `true` if this is a SQLite pool.
    #[allow(dead_code)]
    pub fn is_sqlite(&self) -> bool {
        matches!(self, Self::Sqlite(_))
    }
}

/// Render a `tokio_postgres` failure with everything the server actually said.
///
/// `tokio_postgres::Error`'s `Display` is the literal string `db error` for a
/// server-side failure, so rendering it with `to_string()` throws away the
/// message, the SQLSTATE, the failing statement and the object the server
/// blamed. That is why the 2026-09-18 outage read as
/// `failed to initialise database: Migration error: db error` on every boot
/// and could not be pinpointed from the logs; it was reproduced offline and
/// turned out to be `column "legal_entity_id" does not exist`. `as_db_error()`
/// carries the real detail, so use it whenever the server answered.
fn describe_pg_error(e: &tokio_postgres::Error) -> String {
    let Some(db) = e.as_db_error() else {
        return e.to_string();
    };
    let sqlstate = db.code().code();
    let mut parts = vec![format!("{} (SQLSTATE {sqlstate})", db.message())];
    for (label, value) in [
        ("constraint", db.constraint()),
        ("table", db.table()),
        ("column", db.column()),
        ("detail", db.detail()),
        ("hint", db.hint()),
        ("where", db.where_()),
    ] {
        if let Some(v) = value {
            parts.push(format!("{label}={v}"));
        }
    }
    parts.join("; ")
}

// ── Tenant isolation (RLS) posture ─────────────────────────────────────────

/// Exact tenant-table policy set generated by `generate-pg-migration.py`.
/// `db_rls_tests.rs` pins this list against the generator to catch drift.
pub(crate) const EXPECTED_RLS_TABLES: &[&str] = &[
    "bundle_items",
    "edc_terminals",
    "entity_index_cursors",
    "entity_index_tombstones",
    "image_refs",
    "memo_locations",
    "memo_recipients",
    "memos",
    "midtrans_transactions",
    "offline_queue",
    "product_activity",
    "product_bundles",
    "product_taxes",
    "product_variants",
    "products",
    "receipt_number_counters",
    "refunds",
    "sale_idempotency",
    "sale_lines",
    "sales",
    "sent_reports",
    "snapshot_versions",
    "stripe_customers",
    "sync_conflicts",
    "sync_entity_vectors",
    "sync_terminals",
    "tax_rates",
    "tenant_plans",
    "tenant_subscription",
    "users",
    "locations",
    "webhook_endpoints",
];

/// The facts that decide whether row-level security is actually in force on a
/// connection.
///
/// Gathered from the live schema by [`rls_facts`]; the decision itself is
/// [`RlsPosture::from_facts`], which is pure and therefore testable without a
/// database.
///
/// Why this exists: the generated schema
/// (`crates/kasirmu-core/migrations/20260813_init.pg.sql`) enables row-level
/// security and creates a `tenant_isolation` policy on every protected tenant
/// table, but it never sets `FORCE ROW LEVEL SECURITY`. Two roles therefore
/// bypass those policies entirely - a superuser (always, even where FORCE is
/// set) and the table owner (unless FORCE is set). Nothing at runtime said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RlsFacts {
    /// The effective role of the connection (`current_user`).
    pub role: String,
    /// Whether that role has the superuser attribute (`pg_roles.rolsuper`).
    pub is_superuser: bool,
    /// Whether that role has `BYPASSRLS` (`pg_roles.rolbypassrls`).
    pub can_bypass_rls: bool,
    /// How many protected tenant tables have both RLS enabled and FORCE set.
    pub forced_tables: u32,
    /// How many tables carry the `tenant_isolation` policy at all.
    pub protected_tables: u32,
    /// How many expected RLS tables exist and carry the named policy.
    pub expected_tables_present: u32,
    /// How many expected tables have the exact tenant-scoped ALL policy, pinned
    /// to `PERMISSIVE` on the `public` role, as the table's ONLY policy.
    pub tenant_scoped_policy_tables: u32,
    /// How many expected RLS tables have row-level security enabled.
    pub rls_enabled_tables: u32,
    /// How many expected RLS tables the connection's role can actually read
    /// (`has_table_privilege(..., 'SELECT')`). A cutover that FORCEs RLS but
    /// forgets a `GRANT` fails closed at request time; counting it here keeps
    /// the boot verdict from calling that state `enforced`.
    pub granted_tables: u32,
}

/// Verdict on whether tenant isolation is in force for a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RlsPosture {
    /// No table in this database carries the `tenant_isolation` policy; production
    /// treats this as missing evidence, not as an acceptable isolated posture.
    NoProtectedTables,
    /// Every expected table has the tenant policy, RLS and FORCE, and the role
    /// is neither a superuser nor a BYPASSRLS role.
    Enforced {
        /// Number of protected tables covered.
        tables: u32,
    },
    /// The connection role has PostgreSQL's BYPASSRLS attribute.
    BypassedByRoleAttribute {
        /// Number of protected tables whose policies are bypassed.
        tables: u32,
    },
    /// The live tenant policy set does not exactly match the generated set.
    IncompletePolicySet {
        /// Number of expected tenant tables carrying the policy.
        present: u32,
        /// Total tables carrying a tenant policy, including unexpected tables.
        actual: u32,
        /// Number of tenant tables required by the generated schema.
        expected: u32,
    },
    /// The role is a PostgreSQL superuser, which bypasses row-level security
    /// even on FORCEd tables.
    BypassedBySuperuser {
        /// Number of protected tables whose policies are therefore inert.
        tables: u32,
    },
    /// No protected table is FORCEd, so a role that owns them bypasses its own
    /// policies.
    BypassedByOwnerRole {
        /// Number of protected tables left bypassable.
        total: u32,
    },
    /// Some protected tables are FORCEd and some are not.
    PartiallyEnforced {
        /// Protected tables with FORCE set.
        forced: u32,
        /// Protected tables in total.
        total: u32,
    },
}

impl RlsPosture {
    /// Decide the posture from gathered facts. Pure - no database, no I/O.
    pub fn from_facts(facts: &RlsFacts) -> Self {
        let total = facts.protected_tables;
        let expected = EXPECTED_RLS_TABLES.len() as u32;
        if total == 0 {
            return Self::NoProtectedTables;
        }
        if facts.is_superuser {
            return Self::BypassedBySuperuser { tables: total };
        }
        if facts.can_bypass_rls {
            return Self::BypassedByRoleAttribute { tables: total };
        }
        if facts.expected_tables_present != expected
            || total != expected
            || facts.rls_enabled_tables != expected
            || facts.tenant_scoped_policy_tables != expected
            || facts.granted_tables != expected
        {
            return Self::IncompletePolicySet {
                present: facts.expected_tables_present,
                actual: total,
                expected,
            };
        }
        if facts.forced_tables >= total {
            Self::Enforced { tables: total }
        } else if facts.forced_tables == 0 {
            Self::BypassedByOwnerRole { total }
        } else {
            Self::PartiallyEnforced {
                forced: facts.forced_tables,
                total,
            }
        }
    }

    /// Whether tenant isolation actually applies to this connection.
    pub fn is_enforced(&self) -> bool {
        matches!(self, Self::Enforced { .. })
    }

    /// Stable lowercase identifier for the verdict, as published on `/health`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NoProtectedTables => "no_protected_tables",
            Self::IncompletePolicySet { .. } => "incomplete_policy_set",
            Self::BypassedByRoleAttribute { .. } => "bypassed_by_role_attribute",
            Self::Enforced { .. } => "enforced",
            Self::BypassedBySuperuser { .. } => "bypassed_by_superuser",
            Self::BypassedByOwnerRole { .. } => "bypassed_by_owner_role",
            Self::PartiallyEnforced { .. } => "partially_enforced",
        }
    }

    /// Operator-facing explanation, naming the role and the counts.
    pub fn message(&self, role: &str) -> String {
        match self {
            Self::NoProtectedTables => "tenant isolation: no table in this database carries the \
                 tenant_isolation policy - the generated schema is not applied here, so there \
                 is nothing to enforce"
                .to_string(),
            Self::IncompletePolicySet {
                present,
                actual,
                expected,
            } => format!(
                "tenant isolation policy set is incomplete: {present} of {expected} expected \
                 tenant tables carry the policy; {actual} tenant-policy tables are present — \
                 check the policy set, RLS/FORCE, and the connection role's table grants"
            ),
            Self::BypassedByRoleAttribute { tables } => format!(
                "tenant isolation BYPASSED: role {role:?} has BYPASSRLS and can bypass all \
                 {tables} tenant_isolation policies even on FORCEd tables"
            ),
            Self::Enforced { tables } => format!(
                "tenant isolation ENFORCED: all {tables} protected tenant tables have FORCE ROW \
                 LEVEL SECURITY and role {role:?} is not a superuser"
            ),
            Self::BypassedBySuperuser { tables } => format!(
                "tenant isolation BYPASSED: role {role:?} is a PostgreSQL superuser - superusers \
                 bypass row-level security even on FORCEd tables, so all {tables} tenant_isolation \
                 policies are inert"
            ),
            Self::BypassedByOwnerRole { total } => format!(
                "tenant isolation NOT ENFORCED: none of the {total} protected tenant tables has \
                 FORCE ROW LEVEL SECURITY, so role {role:?} bypasses its own policies wherever it \
                 owns the table - run scripts/db/rls-cutover.sql"
            ),
            Self::PartiallyEnforced { forced, total } => format!(
                "tenant isolation PARTIALLY ENFORCED: only {forced} of {total} protected tenant \
                 tables have FORCE ROW LEVEL SECURITY - the remaining {} stay bypassable by their \
                 owner",
                total.saturating_sub(*forced)
            ),
        }
    }
}

/// SQL that gathers the [`RlsFacts`] for the connection it runs on.
///
/// One round trip, one row, always. It returns role bypass attributes, named
/// policy count, exact tenant-scoped policy count, and enabled/FORCE coverage of
/// the expected generated tenant-table list.
///
/// The per-table policy count is deliberately pinned to exactly one: PostgreSQL
/// ORs permissive policies together, so an extra `USING (true)` policy on a
/// protected table would widen access while every other count still passed.
const RLS_FACTS_SQL: &str = "\
SELECT
    current_user::text,
    COALESCE((SELECT rolsuper FROM pg_roles WHERE rolname = current_user), false),
    COALESCE((SELECT rolbypassrls FROM pg_roles WHERE rolname = current_user), false),
    (SELECT COUNT(*) FROM pg_class ec
     JOIN pg_namespace en ON en.oid = ec.relnamespace
     WHERE en.nspname = 'public' AND ec.relkind = 'r'
       AND ec.relname = ANY($1) AND ec.relrowsecurity AND ec.relforcerowsecurity),
    (SELECT COUNT(*) FROM pg_policies p
     WHERE p.schemaname = 'public' AND p.policyname = 'tenant_isolation'),
    (SELECT COUNT(DISTINCT p.tablename) FROM pg_policies p
     WHERE p.schemaname = 'public' AND p.policyname = 'tenant_isolation'
       AND p.tablename = ANY($1)
       AND p.cmd = 'ALL'
       AND p.permissive = 'PERMISSIVE'
       AND p.roles = ARRAY['public']::name[]
       AND (SELECT COUNT(*) FROM pg_policies extra
            WHERE extra.schemaname = p.schemaname
              AND extra.tablename = p.tablename) = 1
       AND p.qual ~* '^\\(?[[:space:]]*tenant_id[[:space:]]*=[[:space:]]*current_setting\\(''oz\\.tenant_id''(::text)?[[:space:]]*,[[:space:]]*true\\)[[:space:]]*\\)?$'
       AND p.with_check ~* '^\\(?[[:space:]]*tenant_id[[:space:]]*=[[:space:]]*current_setting\\(''oz\\.tenant_id''(::text)?[[:space:]]*,[[:space:]]*true\\)[[:space:]]*\\)?$'),
    (SELECT COUNT(DISTINCT ec.relname) FROM pg_class ec
     JOIN pg_namespace en ON en.oid = ec.relnamespace
     WHERE en.nspname = 'public' AND ec.relkind = 'r'
       AND ec.relname = ANY($1)
       AND EXISTS (SELECT 1 FROM pg_policies p
                   WHERE p.schemaname = en.nspname
                     AND p.tablename = ec.relname
                     AND p.policyname = 'tenant_isolation')),
    (SELECT COUNT(*) FROM pg_class ec
     JOIN pg_namespace en ON en.oid = ec.relnamespace
     WHERE en.nspname = 'public' AND ec.relkind = 'r'
       AND ec.relname = ANY($1) AND ec.relrowsecurity),
    (SELECT COUNT(*) FROM pg_class ec
     JOIN pg_namespace en ON en.oid = ec.relnamespace
     WHERE en.nspname = 'public' AND ec.relkind = 'r'
       AND ec.relname = ANY($1)
       AND has_table_privilege(current_user, ec.oid, 'SELECT'))
";

/// Read the tenant-isolation facts from the live schema on `client`.
///
/// The caller supplies the client so a path that already holds one (the health
/// handler) does not take a second connection from the pool.
pub async fn rls_facts(client: &deadpool_postgres::Client) -> Result<RlsFacts, DbError> {
    let expected_tables = EXPECTED_RLS_TABLES.to_vec();
    let row = client
        .query_one(RLS_FACTS_SQL, &[&expected_tables])
        .await
        .map_err(|e| DbError::Connection(describe_pg_error(&e)))?;
    Ok(RlsFacts {
        role: row.get(0),
        is_superuser: row.get(1),
        can_bypass_rls: row.get(2),
        forced_tables: u32::try_from(row.get::<_, i64>(3)).unwrap_or(0),
        protected_tables: u32::try_from(row.get::<_, i64>(4)).unwrap_or(0),
        expected_tables_present: u32::try_from(row.get::<_, i64>(6)).unwrap_or(0),
        tenant_scoped_policy_tables: u32::try_from(row.get::<_, i64>(5)).unwrap_or(0),
        rls_enabled_tables: u32::try_from(row.get::<_, i64>(7)).unwrap_or(0),
        granted_tables: u32::try_from(row.get::<_, i64>(8)).unwrap_or(0),
    })
}

/// Errors that can occur during database setup.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// A SQLite-specific error occurred.
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// An error from the `kasirmu-core` crate.
    #[error("Core error: {0}")]
    Core(#[from] kasirmu_core::error::CoreError),

    /// Invalid or missing configuration.
    #[error("Configuration error: {0}")]
    Config(String),

    /// Failed to create or configure the connection pool.
    #[error("Pool creation error: {0}")]
    Pool(String),

    /// Failed to establish a database connection.
    #[error("Connection error: {0}")]
    Connection(String),

    /// A database migration step failed.
    #[error("Migration error: {0}")]
    Migration(String),
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "db_rls_tests.rs"]
mod rls_tests;

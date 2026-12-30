// P2-6: `std::env::set_var` / `remove_var` are `unsafe` as of Rust 2024
// because mutating the environment is unsound against concurrent readers.
// These calls are TEST-ONLY and serialised by `serial_test::serial`, so the
// crate-level `#![deny(unsafe_code)]` in `main.rs` holds for every shipping
// path — the same file-scoped opt-out the repo uses at
// `kasirmu-security/src/windows.rs:13`.
#![allow(unsafe_code)]

use super::*;
use serial_test::serial;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";
const OZ_RLS_CUTOVER_ACCEPTANCE_ENV: &str = "OZ_RLS_CUTOVER_ACCEPTANCE";

#[test]
fn sqlite_in_memory_creates_db() {
    let pool = DbPool::connect_sqlite_in_memory().unwrap();
    assert!(pool.is_sqlite());
    assert!(!pool.is_postgres());
}

/// The cutover script's own PROSE counts must match its own ARRAY.
///
/// WHY THIS EXISTS. `scripts/db/rls-cutover.sql` FORCEs a 24-table array in step 3,
/// but its rollback note claimed "all **19** tables" — three behind, exactly the
/// drift `db_tests.rs`'s pg test records having found and fixed in ITS copy of the
/// same list ("Was 19: the list here had drifted three tables behind the script it
/// counts"). The number was corrected there and left stale HERE, in the file that
/// test reads. Nothing checked it: the pg test counts TABLES IN A DATABASE, not
/// the comment's arithmetic.
///
/// Runs WITHOUT PostgreSQL on purpose. The pg-gated test is the one that competes
/// against a real cluster, so a documentation drift in the same file could only be
/// caught on a machine that has one — this assertion needs neither a database nor
/// a network, which is why it lives here.
#[test]
fn rls_cutover_prose_counts_match_its_own_arrays() {
    const CUTOVER: &str = include_str!("../../../scripts/db/rls-cutover.sql");

    // Step 2 (grants) also opens with a FOREACH, so anchor on the step-3
    // banner first: the array this test grades is the one under `-- 3. FORCE`.
    let step3 = CUTOVER
        .find("-- 3. FORCE ROW LEVEL SECURITY")
        .expect("rls-cutover.sql must keep its step-3 banner");
    let start = CUTOVER[step3..]
        .find("FOREACH t IN ARRAY ARRAY[")
        .map(|i| step3 + i)
        .expect("rls-cutover.sql must keep its step-3 FOREACH array");
    let rest = &CUTOVER[start..];
    let end = rest.find(']').expect("the FOREACH array must be closed");
    let arr = &rest[..end];

    // Split on the single-quote delimiter and keep the ODD fragments: each name sits
    // between two quotes, so the fragments separating them are the even ones.
    let forced: Vec<&str> = arr
        .split('\'')
        .enumerate()
        .filter(|(i, frag)| i % 2 == 1 && !frag.trim().is_empty())
        .map(|(_, frag)| frag.trim())
        .collect();

    assert!(
        forced.len() >= 15,
        "expected the FORCE array to hold the tenant tables; parsed {} — if the file's \
         shape changed, fix THIS parse rather than the script",
        forced.len()
    );

    // The rollback note's number must equal what step 3 actually FORCEs.
    let claim = format!("NO FORCE ROW LEVEL SECURITY  (all {} tables", forced.len());
    assert!(
        CUTOVER.contains(&claim),
        "the rollback note in rls-cutover.sql must say `all {} tables`, matching step 3. \
         A stale count sends an operator reversing a cutover to the wrong set, which is \
         the drift db_tests.rs's pg test records fixing in its own copy of the list.",
        forced.len()
    );
}

/// The cutover's GRANT set must cover every table the generator protects.
///
/// WHY THIS EXISTS. The documented post-cutover role (`oz_app`, see
/// `scripts/db/rls-cutover.sql`) is a NON-owner: it reaches a table only when a
/// GRANT names it. The protected set is the generator's curated RLS_TABLES
/// (32 tables, pinned against the generator by
/// `db_rls_tests.rs::rls_table_reference_count_is_pinned_against_the_generator_list`),
/// and `rls-cutover.sql` step 2 claims in its own comment to grant "DML on
/// every tenant-scoped table (same list as RLS_SQL in
/// scripts/db/generate-pg-migration.py — keep them in sync)".
///
/// MEASURED 2026-12-10, that claim is false by SIX tables: the step-2 array holds
/// 22 names, step 2b adds six (`sale_lines` and the five non-tenant tables the
/// REST layer touches) and step 2e two (`processed_webhooks`, `payments`) —
/// and of the 29 protected tables at the time, `sale_idempotency`, `locations`,
/// `edc_terminals`, `receipt_number_counters`, `entity_index_cursors` and
/// `entity_index_tombstones` appear in NO grant at all. The completion script
/// (`scripts/db/rls-cutover-force-remaining.sql`) FORCEs those same tables but
/// issues no grants — its header says the cutover runs FIRST precisely because
/// "it creates the roles and the grants".
///
/// WHY IT MATTERS ON THE MONEY PATH. The cloud server mounts the full
/// `kasirmu_api` router (`main.rs:1103` `build_router_with_plan_cache`;
/// `crates/kasirmu-api/src/lib.rs:475` mounts `POST /api/v1/sales`). On the PG
/// branch its handler claims idempotency FIRST (`routes/sales.rs:385`
/// `claim_sale_idempotency` → `pg/sales.rs:613`
/// `INSERT INTO sale_idempotency ...`), so an idempotent PG sale write needs a
/// GRANT the cutover never issues: after the documented cutover, a retried
/// `POST /api/v1/sales` with an idempotency key fails with `permission denied
/// for table sale_idempotency` instead of returning the original receipt.
/// Nothing else catches this — the pg-gated tests execute the script verbatim
/// and prove RLS BINDS a non-owner, and the prose-count test only checks step 3's
/// FORCE array against the rollback note, so a grant-set drift is silent.
///
/// Runs WITHOUT PostgreSQL: it reads the two scripts and the generator from
/// disk, so the invariant holds on a machine with no cluster — the same
/// deliberate choice as the prose-count test above.
#[test]
fn rls_cutover_grants_cover_every_protected_table() {
    const GENERATOR: &str = include_str!("../../../scripts/db/generate-pg-migration.py");
    const CUTOVER: &str = include_str!("../../../scripts/db/rls-cutover.sql");
    const COMPLETION: &str = include_str!("../../../scripts/db/rls-cutover-force-remaining.sql");

    /// The curated protected set: RLS_TABLES in the generator. Its entries are
    /// DOUBLE-quoted (Python source), one per line.
    fn protected_tables(generator: &str) -> Vec<String> {
        const MARKER: &str = "RLS_TABLES = [";
        let start = generator
            .find(MARKER)
            .expect("the generator must keep its curated RLS_TABLES list");
        let body_start = start + MARKER.len();
        let body_end = generator[body_start..]
            .find(']')
            .expect("RLS_TABLES must be closed")
            + body_start;
        generator[body_start..body_end]
            .split('"')
            .enumerate()
            .filter(|(i, frag)| i % 2 == 1 && !frag.trim().is_empty())
            .map(|(_, frag)| frag.trim().to_string())
            .collect()
    }

    /// Every table a script grants DML on to `oz_app`, gathered from the
    /// `FOREACH t IN ARRAY ARRAY[...]` / `EXECUTE format('GRANT ... TO oz_app', t)`
    /// shape. Only that role matters: `oz_app` is what the app connects as after
    /// the cutover, and the `oz_webhook_resolver` / `oz_email_discovery`
    /// grants are BYPASSRLS memberships, not the REST role's own reach.
    fn granted_to_oz_app(sql: &str) -> Vec<String> {
        const ARRAY: &str = "FOREACH t IN ARRAY ARRAY[";
        let mut tables: Vec<String> = Vec::new();
        let mut cursor = 0usize;
        while let Some(rel) = sql[cursor..].find(ARRAY) {
            let arr_start = cursor + rel + ARRAY.len();
            let arr_end = sql[arr_start..]
                .find(']')
                .expect("a FOREACH array must be closed")
                + arr_start;
            // The EXECUTE sits between this array and its END LOOP; if it grants
            // to oz_app, the array's names are names oz_app can use.
            let after = &sql[arr_end..];
            let loop_end = after.find("END LOOP;").unwrap_or(after.len()); // skipcq: RS-W1031 -- len() is O(1); clippy::unnecessary_lazy_evaluations prefers unwrap_or here
            if after[..loop_end].contains("TO oz_app") {
                tables.extend(
                    sql[arr_start..arr_end]
                        .split('\'')
                        .enumerate()
                        .filter(|(i, frag)| i % 2 == 1 && !frag.trim().is_empty())
                        .map(|(_, frag)| frag.trim().to_string()),
                );
            }
            cursor = arr_end;
        }
        tables
    }

    let protected = protected_tables(GENERATOR);
    assert!(
        protected.len() >= 20,
        "expected the curated RLS_TABLES to hold the tenant tables; parsed {} — if the \
         generator reformatted the list, fix THIS parse rather than the list",
        protected.len()
    );

    let mut granted = granted_to_oz_app(CUTOVER);
    granted.extend(granted_to_oz_app(COMPLETION));

    let missing: Vec<&str> = protected
        .iter()
        .map(String::as_str)
        .filter(|t| !granted.iter().any(|g| g == t))
        .collect();

    assert!(
        missing.is_empty(),
        "RLS_TABLES names {} protected tables, but the documented cutover sequence \
         (rls-cutover.sql, then rls-cutover-force-remaining.sql) grants oz_app DML on \
         only {} of them — MISSING: {:?}. The post-cutover role cannot read or write \
         a table it has no grant on, so the fail-closed RLS story cannot bind a role \
         that cannot reach the table at all. Add the missing names to a \
         `GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO oz_app` array in \
         rls-cutover.sql (grants belong there, not in the completion script: its header \
         records that the cutover runs FIRST because it creates the roles and the \
         grants). The sale_idempotency entry is the money path: \
         crates/kasirmu-api/src/routes/sales.rs:311 claims idempotency before any sale \
         row is written.",
        protected.len(),
        protected.len() - missing.len(),
        missing
    );
}

#[test]
fn sqlite_conn_returns_connection() {
    let pool = DbPool::connect_sqlite_in_memory().unwrap();
    let conn = pool.sqlite_conn();
    let guard = conn.blocking_lock();
    let result: i64 = guard.query_row("SELECT 1", [], |row| row.get(0)).unwrap();
    assert_eq!(result, 1);
}

#[test]
fn sqlite_migrations_run() {
    let pool = DbPool::connect_sqlite_in_memory().unwrap();
    let conn = pool.sqlite_conn();
    let guard = conn.blocking_lock();
    // Verify a core table exists after migrations
    let count: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='settings'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "settings table should exist after migrations");
}

#[test]
fn windows_style_paths_are_detected() {
    // Windows drive-letter prefixes (forward or backslash).
    assert!(DbPool::looks_like_windows_path(
        "C:/Users/User/AppData/Local/Temp/test.db"
    ));
    assert!(DbPool::looks_like_windows_path("C:\\Users\\User\\test.db"));
    assert!(DbPool::looks_like_windows_path("c:/data/db.sqlite"));
    // Bare drive letters and backslash separators.
    assert!(DbPool::looks_like_windows_path("C:relative.db"));
    assert!(DbPool::looks_like_windows_path("/data/oz\\pos.db"));
    // Legitimate Linux/container paths must NOT be flagged.
    assert!(!DbPool::looks_like_windows_path("/data/kasir.db"));
    assert!(!DbPool::looks_like_windows_path("kasir.db"));
    assert!(!DbPool::looks_like_windows_path(":memory:"));
}

#[cfg(unix)]
#[test]
fn connect_sqlite_rejects_windows_path_on_unix() {
    let err = DbPool::connect_sqlite("C:/Users/User/AppData/Local/Temp/test.db")
        .expect_err("Windows-style path must be rejected on Unix");
    let msg = err.to_string();
    assert!(
        msg.contains("MSYS_NO_PATHCONV"),
        "message should hint the fix: {msg}"
    );
    assert!(
        msg.contains("Windows path"),
        "message should name the path kind: {msg}"
    );
}

#[test]
fn sqlite_from_path_creates_db() {
    let dir = kasirmu_test_support::ScratchDir::new("cloud-db");
    let path = dir.path().join("test.db");
    let path_str = path.to_str().unwrap();
    let pool = DbPool::connect_sqlite(path_str).unwrap();
    assert!(pool.is_sqlite());
    assert!(path.exists(), "database file should exist");
}

/// The default OZ_DB_PATH is now var/kasir.db, and rusqlite will not create a
/// missing parent directory. Without this test the migration would pass CI, where
/// the default is never opened, and fail on a fresh clone that has no var/.
#[test]
fn sqlite_creates_a_missing_parent_directory() {
    let dir = kasirmu_test_support::ScratchDir::new("cloud-db");
    let nested = dir.path().join("var").join("nested").join("kasir.db");
    assert!(
        !nested.parent().unwrap().exists(),
        "precondition: parent is absent"
    );
    let pool = DbPool::connect_sqlite(nested.to_str().unwrap()).unwrap();
    assert!(pool.is_sqlite());
    assert!(nested.exists(), "database file should exist");
    assert!(
        dir.path().join("var").is_dir(),
        "the parent directory should have been created"
    );
}

/// A bare filename has an empty Path::parent(); create_dir_all("") fails, so the
/// guard has to hold or every such open dies.
///
/// O-T12: this used to call `std::env::set_current_dir` — another process-global
/// mutation — with NO serialisation at all, so a test running beside it could
/// create its own relative-path database inside this test's scratch directory
/// and race the `set_current_dir` back. Not any more: `CWD_LOCK` is held for the
/// duration, so no other test in this binary can resolve a relative path while
/// the process CWD is moved, and knowing which directory `"bare.db"` lands in
/// is what makes the assertion below meaningful again — without the lock it
/// passed only because no other test happened to need a relative path during
/// the window.
#[test]
fn sqlite_accepts_a_bare_filename_with_no_parent() {
    let _cwd = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = kasirmu_test_support::ScratchDir::new("cloud-db");
    let bare = dir.path().join("bare.db");
    let cwd = std::env::current_dir().unwrap();
    // `CWD_LOCK` is held for the whole window and restored below.
    std::env::set_current_dir(dir.path()).unwrap();
    // The RELATIVE spelling is what the original test exercised: with no
    // component before the filename, `Path::parent()` is `Some("")` and
    // `create_dir_all("")` would fail — the guard at `db.rs` `connect_sqlite`
    // is what keeps this open alive. The connection is dropped before the
    // directory is inspected: WAL leaves `bare.db-wal`/`-shm` behind, and
    // `ScratchDir::drop` refuses to remove a non-empty directory (that refusal
    // is why this test cleans up by hand).
    let relative = DbPool::connect_sqlite("bare.db");
    // The CWD is restored before `CWD_LOCK` is released.
    std::env::set_current_dir(&cwd).unwrap();
    let relative = relative.unwrap();
    assert!(relative.is_sqlite());
    drop(relative); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(
        bare.exists(),
        "a bare filename must still create the database in the current directory"
    );
    std::fs::remove_file(&bare).unwrap();
}

#[tokio::test]
async fn postgres_url_parsing_rejects_bad_url() {
    let result = DbPool::connect_postgres("not-a-url", false, 20, true).await;
    // This should fail because Config::from_str will reject invalid URLs
    assert!(result.is_err());
}

#[tokio::test]
async fn postgres_url_parsing_accepts_valid_url() {
    // This won't connect, but the URL parsing should succeed.
    // max_attempts=1 skips the 30+ seconds of production retry backoff
    // on a dead port — the test only asserts parsing + connection failure.
    let result = DbPool::connect_postgres_with_retries(
        "postgresql://localhost:5432/test",
        false,
        20,
        true,
        1,
    )
    .await;
    // Will fail at connection, not parsing
    let err = result.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("Connection") || msg.contains("connection"),
        "expected connection error, got: {msg}"
    );
}

#[tokio::test]
async fn require_tls_rejects_url_without_sslmode_require() {
    // No sslmode → defaults to `prefer`, which could fall back to
    // plaintext, so the TLS requirement must fail before connecting.
    let err = DbPool::connect_postgres("postgresql://localhost:5432/test", true, 20, true)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("sslmode=require"),
        "expected an sslmode=require error, got: {err}"
    );
}

#[tokio::test]
async fn require_tls_accepts_sslmode_require_and_fails_on_connection() {
    // sslmode=require passes the check; it then fails because no server
    // is listening — a Connection error, not a config error. max_attempts=1
    // skips the 30+ seconds of production retry backoff on a dead port.
    let err = DbPool::connect_postgres_with_retries(
        "postgresql://localhost:5432/test?sslmode=require",
        true,
        20,
        true,
        1,
    )
    .await
    .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("Connection") || msg.contains("connection"),
        "expected connection error, got: {msg}"
    );
}

/// Serialises the ONE test that moves the process working directory.
///
/// The process CWD is global like the environment is, so any test that
/// resolves a relative path while another is `set_current_dir`-ing observes
/// the wrong directory. A plain `std::sync::Mutex` is enough — this guard is
/// never held across an `await` — and unlike `#[serial]` it is specific to the
/// resource being shared.
static CWD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A `CloudServerConfig::from_lookup` stand-in for the process environment.
///
/// Values are read from `vars`; every other name — and every name mapped to
/// `None` — reads as UNSET, exactly like a variable that is not exported.
fn fake_env(
    vars: &'static [(&'static str, Option<&'static str>)],
) -> impl Fn(&str) -> Option<String> {
    move |name| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| *v)
            .map(str::to_string)
    }
}

/// No `DATABASE_URL` means SQLite; `OZ_DB_PATH` picks the file.
///
/// O-T12: this used to `set_var` the two process-global variables under BOTH
/// a `tokio::sync::Mutex` and `#[serial]`, because a concurrent test in this
/// binary could otherwise observe the transient value. `from_lookup` replaces
/// the environment with a local value, so there is nothing left to race on and
/// no lock to hold; the assertions are the ones this test always made.
#[serial(pg_rls_cutover)]
#[tokio::test]
async fn from_env_defaults_to_sqlite() {
    // ADR-83: a boot needs a posture. This fixture is about DB routing, so it
    // names a key rather than waiving the mint.
    let lookup = fake_env(&[
        ("DATABASE_URL", None),
        ("OZ_DB_PATH", Some(":memory:")),
        ("OZ_ADMIN_KEY", Some("test-admin-key")),
    ]);
    let config = CloudServerConfig::from_lookup(lookup).expect("config should parse");
    // The detection rule itself: no DATABASE_URL is SQLite, not Postgres.
    assert!(config.database_url.is_none());
    assert_eq!(config.db_path, ":memory:");
    let pool = DbPool::from_config(&config).await.unwrap();
    assert!(pool.is_sqlite());
}

/// A `postgres://` `DATABASE_URL` is routed to PostgreSQL, not SQLite.
///
/// O-T12: same injection as [`from_env_defaults_to_sqlite`] — see the note
/// there. The assertions are unchanged from the `set_var` version.
#[serial(pg_rls_cutover)]
#[tokio::test]
async fn from_env_detects_postgres_url() {
    let lookup = fake_env(&[
        ("DATABASE_URL", Some("postgresql://localhost:5432/test")),
        ("OZ_ADMIN_KEY", Some("test-admin-key")),
    ]);
    let config = CloudServerConfig::from_lookup(lookup).expect("config should parse");
    assert_eq!(
        config.database_url.as_deref(),
        Some("postgresql://localhost:5432/test"),
        "DATABASE_URL must survive into the config verbatim"
    );
    // max_attempts=1 skips the 30+ seconds of production retry backoff on a
    // dead port — the test only asserts the URL is routed to PostgreSQL.
    let pool = DbPool::from_config_with_retries(&config, 1).await;
    // Should attempt connection but fail
    assert!(pool.is_err());
    let msg = pool.unwrap_err().to_string();
    assert!(
        msg.contains("Connection") || msg.contains("connection"),
        "expected connection error, got: {msg}"
    );
}

/// A `DATABASE_URL` that is set but is not a Postgres URL must refuse
/// the boot, never silently fall back to a fresh local SQLite file:
/// health would go green on empty tenants while writes split-brain
/// away from the real Postgres. Empty/whitespace is the
/// docker-compose pass-through shape and still means SQLite (cf.
/// `OZ_ADMIN_KEY`); a padded Postgres URL is trimmed and routed.
/// The refusal must never echo the URL -- it carries the password.
#[serial(pg_rls_cutover)]
#[tokio::test]
async fn non_postgres_database_url_refuses_instead_of_sqlite_fallback() {
    let lookup = fake_env(&[
        ("DATABASE_URL", None),
        ("OZ_DB_PATH", Some(":memory:")),
        ("OZ_ADMIN_KEY", Some("test-admin-key")),
    ]);
    let base = CloudServerConfig::from_lookup(lookup).expect("config should parse");

    for url in [
        "mysql://user:secret@localhost/db",
        "POSTGRES://localhost/db",
        "postgres:/localhost",
        "sqlite:///data/kasir.db",
    ] {
        let mut config = base.clone();
        config.database_url = Some(url.to_string());
        let err = DbPool::from_config_with_retries(&config, 1)
            .await
            .expect_err("a non-Postgres DATABASE_URL must refuse, not boot on SQLite");
        let msg = err.to_string();
        assert!(
            msg.contains("DATABASE_URL"),
            "refusal must name DATABASE_URL for {url:?}: {msg}"
        );
        assert!(
            !msg.contains("secret"),
            "refusal must never echo the URL credentials: {msg}"
        );
    }

    for url in ["", "   "] {
        let mut config = base.clone();
        config.database_url = Some(url.to_string());
        let pool = DbPool::from_config_with_retries(&config, 1)
            .await
            .expect("empty DATABASE_URL is the compose pass-through shape: SQLite");
        assert!(pool.is_sqlite());
    }

    // Padded Postgres URL: trimmed, then routed to PG (dead port,
    // one attempt) -- not a config refusal and not SQLite.
    let mut config = base.clone();
    config.database_url = Some(" postgresql://127.0.0.1:1/db ".to_string());
    let err = DbPool::from_config_with_retries(&config, 1)
        .await
        .expect_err("padded Postgres URL must route to PG and fail to connect");
    let msg = err.to_string();
    assert!(
        msg.contains("Connection") || msg.contains("connection"),
        "expected connection error, got: {msg}"
    );
}

#[test]
fn db_error_sqlite_display() {
    let err = DbError::Sqlite(rusqlite::Error::InvalidColumnName("x".into()));
    let msg = err.to_string();
    assert!(msg.contains("SQLite error"));
}

#[test]
fn db_error_config_display() {
    let err = DbError::Config("missing host".into());
    assert_eq!(err.to_string(), "Configuration error: missing host");
}

#[test]
fn db_error_connection_display() {
    let err = DbError::Connection("refused".into());
    assert_eq!(err.to_string(), "Connection error: refused");
}

#[test]
fn db_error_pool_display() {
    let err = DbError::Pool("no connections available".into());
    assert_eq!(
        err.to_string(),
        "Pool creation error: no connections available"
    );
}

#[test]
fn db_error_migration_display() {
    let err = DbError::Migration("syntax error".into());
    assert_eq!(err.to_string(), "Migration error: syntax error");
}

#[test]
fn db_error_debug() {
    let err = DbError::Config("test".into());
    assert_ne!(format!("{err:?}"), "");
}

#[test]
fn db_error_from_core_error() {
    let core_err = kasirmu_core::CoreError::NotFound {
        entity: "table",
        id: "x".into(),
    };
    let db_err: DbError = core_err.into();
    assert!(db_err.to_string().contains("not found"));
}

/// Integration test: connect to a real PostgreSQL instance.
///
/// Uses `OZ_TEST_PG_URL` (set by CI's Postgres service), falling back
/// to the local dev container on port 15432. Skipped when Postgres is
/// not reachable.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_connect_and_create_tables() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    assert!(pool.is_postgres());

    // Verify we can get a client and query
    let client = pool.pg_client().await.expect("pg_client should succeed");
    let row = client
        .query_one("SELECT COUNT(*) FROM processed_webhooks", &[])
        .await
        .expect("query should succeed");
    let count: i64 = row.get(0);
    assert!(
        count >= 0,
        "processed_webhooks table should exist and be queryable"
    );

    // Verify offline_queue table exists too
    let row = client
        .query_one("SELECT COUNT(*) FROM offline_queue", &[])
        .await
        .expect("offline_queue query should succeed");
    let count: i64 = row.get(0);
    assert!(count >= 0, "offline_queue table should exist");

    // The full Postgres migration (not the old 2-table stub) must have
    // applied: 92 base tables and the 4 rewritten triggers. `>=` tolerates
    // a shared dev database with extra objects.
    let table_count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM information_schema.tables
             WHERE table_schema = 'public' AND table_type = 'BASE TABLE'",
            &[],
        )
        .await
        .expect("information_schema query should succeed")
        .get(0);
    assert!(
        table_count >= 92,
        "expected the full 92-table schema, found {table_count} tables"
    );
    let trigger_count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM pg_trigger WHERE NOT tgisinternal",
            &[],
        )
        .await
        .expect("pg_trigger query should succeed")
        .get(0);
    assert!(
        trigger_count >= 4,
        "expected the 4 rewritten triggers, found {trigger_count}"
    );
}

/// Integration test: a fully-exhausted pool must FAIL FAST instead of
/// hanging request threads forever.
///
/// The pool is built with `max_size(1)` + the 5s `wait_timeout` from
/// `connect_postgres`. Holding the only connection and then asking for a
/// second one must return `PoolError::Timeout` in ~5s (not block
/// indefinitely). This is the SOTA guarantee behind Finding D: a stalled
/// DB can no longer wedge every request.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_pool_get_fails_fast_when_exhausted() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 1, false).await {
        Ok(DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG pool-timeout integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // Exhaust the pool: take the single connection and keep it.
    let held = pool.get().await.expect("first get should succeed");

    // A second get must time out (deadpool `wait_timeout` = 5s) rather
    // than wait forever. Wrap in an outer guard so a regression that
    // removes the timeout FAILS the test instead of hanging the suite.
    //
    // O-T12: the guard and the bound are the same number on purpose. They
    // used to be 15s and 12s, which let a pool that ignores `wait_timeout`
    // burn 12s of the suite before failing — 2.4x the deadline under test
    // for no added information. The bounded work here is one
    // `wait_timeout(5s)` (`db.rs`, the pool builder), so anything beyond
    // 5s + ~1s of scheduler and CI noise is already a lost timeout; 6s is
    // that budget with the guard expressed as `elapsed` itself, plus a
    // half-time floor so a get that fails instantly is not mistaken for a
    // wait.
    const WAIT_TIMEOUT_LIMIT: std::time::Duration = std::time::Duration::from_secs(6);
    let start = std::time::Instant::now();
    let result = tokio::time::timeout(WAIT_TIMEOUT_LIMIT, pool.get()).await;

    let elapsed = start.elapsed();
    let err = match result {
        Err(_) => panic!(
            "pool.get() blocked beyond {WAIT_TIMEOUT_LIMIT:?} (wait_timeout is 5s) — wait_timeout lost"
        ),
        Ok(Err(e)) => e,
        Ok(Ok(_)) => panic!("second get succeeded despite max_size(1) — pool not exhausted"),
    };
    let msg = err.to_string();
    assert!(
        msg.contains("Timeout") || msg.contains("waiting for a slot"),
        "expected a wait timeout, got: {msg}"
    );
    // The error must be the TIMEOUT, not a fast failure of some other kind:
    // it has to have waited at least half the 5s deadline. This restores the
    // lower half of what the old 12s bound could still catch.
    assert!(
        elapsed >= std::time::Duration::from_millis(2500),
        "the wait should last ~5s (wait_timeout), but it returned in {elapsed:?}"
    );
    assert!(
        elapsed < WAIT_TIMEOUT_LIMIT,
        "wait timeout took too long: {elapsed:?}"
    );

    // Dropping the held connection must free the slot immediately.
    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let _ = pool.get().await.expect("get after drop should succeed");
}

/// Integration test: `OZ_APPLY_SCHEMA=0` skips the `PG_INIT` re-apply.
///
/// `connect_postgres` applies the full schema at startup by default —
/// fine while the app connects as the table owner, but a hard failure
/// once the RLS cutover (`scripts/db/rls-cutover.sql`) points the app at the
/// restricted `oz_app` role, which only has DML grants (the DDL re-apply
/// hits `permission denied for schema public`). This test proves the
/// escape hatch on a throwaway database:
///
/// * `apply_schema = false` connects cleanly and leaves the database
///   EMPTY (no `PG_INIT` ran);
/// * `apply_schema = true` on the same database applies the full
///   93-table schema — the flag is the only difference;
/// * the throwaway database is dropped afterwards.
///
/// Skips when Postgres is unreachable or the URL role lacks `CREATE
/// DATABASE` (matching the established skip-if-unreachable pattern).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_apply_schema_can_be_skipped() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection is raw (apply_schema = false): it only drops /
    // creates the throwaway database, so it must not re-apply PG_INIT to
    // the shared base DB (concurrent catalog DDL across parallel PG test
    // binaries is a flake source).
    let pool = match DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = pool.pg_client().await.expect("pg_client should succeed");

    let db_name = format!("oz_apply_schema_{}", std::process::id());
    // CREATE DATABASE cannot run inside a transaction; execute() uses
    // autocommit. The name is process-unique; drop any stale leftover
    // from a crashed previous run first.
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop stale database should succeed");
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG integration test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }

    // Build the URL for the new database by swapping the path segment,
    // preserving any query string (e.g. `?sslmode=require`).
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

    // 1. apply_schema = false: connects, but no PG_INIT ran.
    let pool_no_schema = DbPool::connect_postgres(&db_url, false, 20, false)
        .await
        .expect("connecting with apply_schema=false must succeed");
    let client = pool_no_schema
        .pg_client()
        .await
        .expect("pg_client should succeed");
    let tables: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public'",
            &[],
        )
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        tables, 0,
        "apply_schema=false must skip PG_INIT entirely (found {tables} tables)"
    );
    drop(pool_no_schema); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // 2. apply_schema = true on the same database: full schema appears.
    let pool_with_schema = DbPool::connect_postgres(&db_url, false, 20, true)
        .await
        .expect("connecting with apply_schema=true must succeed");
    let client = pool_with_schema
        .pg_client()
        .await
        .expect("pg_client should succeed");
    let tables: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public'",
            &[],
        )
        .await
        .expect("count should succeed")
        .get(0);
    assert!(
        tables >= 93,
        "apply_schema=true must apply the full schema (found {tables} tables)"
    );
    drop(pool_with_schema); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // 3. Cleanup the throwaway database (terminate lingering connections).
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// Integration test: Row-Level Security fails closed for non-owner roles.
///
/// The schema enables RLS on every tenant-scoped table (see
/// `scripts/db/generate-pg-migration.py`) with a `tenant_isolation` policy
/// keyed on the `oz.tenant_id` session GUC. The table owner — today's app
/// role — bypasses RLS, so this test proves the guarantee for a real
/// non-owner role:
///
/// * without `oz.tenant_id` set, reads see nothing and writes are
///   rejected (a missed `WHERE tenant_id = ?` fails closed);
/// * with it set, only that tenant's rows are visible and writable, and
///   writing a row for another tenant is rejected by the WITH CHECK.
///
/// Privileges are granted in full so RLS alone is the barrier. The probe
/// runs on a dedicated connection (`SET ROLE` never touches the shared
/// pool), rows are namespaced per process for shared dev databases, and
/// the test skips when Postgres is unreachable.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_rls_fails_closed() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: this test queries `products` while the cutover test
    // (`pg_integration_rls_force_blocks_owner`) runs FORCE RLS on the
    // shared base tables inside an open transaction — a concurrent query
    // there surfaces as a spurious RLS denial. The throwaway DB isolates
    // this test from that window entirely.
    // Admin connection is raw (apply_schema = false): it only creates /
    // drops the throwaway database.
    let admin_pool = match DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool
        .pg_client()
        .await
        .expect("pg_client should succeed");
    let db_name = format!("oz_rls_closed_{}", std::process::id());
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop stale database should succeed");
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG integration test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
    let pool = match DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client should succeed");

    // Namespace every row/role for this run so a shared dev database
    // (or a crashed previous run) can't interfere.
    let ns = format!("rls-{}", std::process::id());
    let alpha = format!("{ns}-alpha");
    let beta = format!("{ns}-beta");
    let sku = format!("{ns}-sku");
    // Per-process role name: under nextest each test runs in its own
    // process, and a FIXED name would race a concurrent test session
    // (another agent's run) doing DROP OWNED BY on the same role →
    // "tuple concurrently updated". A pid-suffixed role can never collide.
    let probe_role = format!("oz_rls_probe_{}", std::process::id());

    // Set up the non-owner role (idempotent) and clear prior rows. A
    // previous run's role persists WITH its grants (this test
    // intentionally leaves them for the probe connection), so DROP OWNED
    // BY must run first — DROP ROLE IF EXISTS alone fails on the
    // dependent privileges.
    client
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{probe_role}') THEN
                    EXECUTE 'DROP OWNED BY {probe_role}';
                    EXECUTE 'DROP ROLE {probe_role}';
                END IF;
             END $$;
             CREATE ROLE {probe_role};
             GRANT USAGE ON SCHEMA public TO {probe_role};
             GRANT SELECT, INSERT, UPDATE, DELETE ON products TO {probe_role};
             DELETE FROM products WHERE tenant_id LIKE '{ns}%';"
        ))
        .await
        .expect("probe role setup should succeed");

    // Seed two tenants that share one SKU (the natural-key collision RLS
    // must keep apart), with different prices to tell them apart.
    client
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ($1, $2, 'Alpha', 1000, 'USD', $3)",
            &[&format!("{ns}-p-a"), &sku, &alpha],
        )
        .await
        .expect("seed alpha product should succeed");
    client
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ($1, $2, 'Beta', 9000, 'USD', $3)",
            &[&format!("{ns}-p-b"), &sku, &beta],
        )
        .await
        .expect("seed beta product should succeed");

    // A dedicated connection for the probe role — SET ROLE must never
    // leak onto a pooled connection another test might reuse. Connects to
    // the THROWAWAY database (the probe role's grants live there).
    let (probe, conn) = tokio_postgres::connect(&db_url, tokio_postgres::NoTls)
        .await
        .expect("dedicated probe connection should succeed");
    tokio::spawn(async move {
        let _ = conn.await;
    });
    probe
        .execute(&format!("SET ROLE {probe_role}"), &[])
        .await
        .expect("SET ROLE should succeed");

    // 1. Without the GUC: RLS fails closed — nothing visible, writes
    //    rejected. Privileges are granted, so RLS alone is the barrier.
    let visible: i64 = probe
        .query_one("SELECT COUNT(*) FROM products", &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        visible, 0,
        "RLS must hide every row when oz.tenant_id is unset"
    );

    let insert_err = probe
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ($1, $2, 'Intruder', 500, 'USD', $3)",
            &[&format!("{ns}-p-x"), &sku, &alpha],
        )
        .await
        .expect_err("RLS must reject the write when oz.tenant_id is unset");
    // tokio_postgres renders every DB error as the terse "db error"; the
    // real message lives in the DbError payload (SQLSTATE 42501,
    // insufficient_privilege). Check it directly so a genuine RLS
    // rejection is recognized even when the Display text is opaque.
    let is_rls = insert_err
        .as_db_error()
        .is_some_and(|db| db.message().contains("row-level security"));
    assert!(is_rls, "expected an RLS violation, got: {insert_err}");

    // 2. With the GUC set: only that tenant's row is visible, and the
    //    shared SKU resolves to the right tenant's price.
    probe
        .execute("SELECT set_config('oz.tenant_id', $1, false)", &[&alpha])
        .await
        .expect("set_config should succeed");
    let visible: i64 = probe
        .query_one("SELECT COUNT(*) FROM products", &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(visible, 1, "only the alpha row must be visible");
    let price: i64 = probe
        .query_one("SELECT price_minor FROM products WHERE sku = $1", &[&sku])
        .await
        .expect("sku lookup should succeed")
        .get(0);
    assert_eq!(price, 1000, "the visible row must be alpha's (shared SKU)");

    // 3. Writing a row for the *other* tenant is rejected by WITH CHECK.
    let wrong_tenant = probe
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ($1, $2, 'Intruder', 500, 'USD', $3)",
            &[&format!("{ns}-p-y"), &sku, &beta],
        )
        .await
        .expect_err("RLS must reject writing another tenant's row");
    // Same opaque-Display caveat as the first rejection above.
    let is_rls = wrong_tenant
        .as_db_error()
        .is_some_and(|db| db.message().contains("row-level security"));
    assert!(is_rls, "expected an RLS violation, got: {wrong_tenant}");

    // 4. An UPDATE on the visible row succeeds (normal app workflow).
    probe
        .execute(
            "UPDATE products SET name = 'Alpha2' WHERE id = $1",
            &[&format!("{ns}-p-a")],
        )
        .await
        .expect("update of the visible row should succeed");

    // Cleanup: drop the throwaway database.
    drop(probe); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin_pool
        .pg_client()
        .await
        .expect("cleanup admin client")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
}

/// Integration test: the deployment cutover script
/// (`scripts/db/rls-cutover.sql`) ends the owner bypass with
/// `FORCE ROW LEVEL SECURITY`.
///
/// The test above proves NON-owner roles are isolated, but today's app
/// role is the table owner, which bypasses RLS entirely — the policies
/// ship inert. The cutover script closes that gap: it creates the
/// restricted `oz_app` role, grants DML on the tenant tables, and sets
/// `FORCE ROW LEVEL SECURITY` so the owner is isolated too.
///
/// Two proofs, both on a dedicated connection (never the shared pool):
///
/// 1. **The shipped script executes.** Run verbatim (via `include_str!`)
///    inside a transaction, twice (idempotency), and assert all 19
///    tenant-scoped tables are FORCEd; the rollback leaves the shared
///    schema untouched.
/// 2. **FORCE blocks the table owner.** A dedicated NON-superuser role
///    owns a dedicated table (superusers bypass RLS even with FORCE, so
///    the proof must use a real non-superuser owner): with the GUC unset
///    the owner sees zero rows and writes are rejected; with the GUC set
///    (the sync data layer's per-request `SET LOCAL`) the owner's rows
///    are visible again. This is exactly the mechanism the cutover
///    relies on for a non-superuser deployment role.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_rls_force_blocks_owner() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Run in a throwaway database, not in the shared base one.
    //
    // This test passes `apply_schema = true` (4th arg, `db.rs:169`-`:174`), so it
    // applies the full 123-table PG_INIT on connect, and it then runs the real
    // production cutover script twice over that schema -- cluster-wide
    // `ALTER TABLE … FORCE ROW LEVEL SECURITY` DDL. Two processes doing that in
    // one database deadlock, which was not theoretical: this test failed with
    // `E40P01 deadlock detected … AccessExclusiveLock … of database 5` (5 =
    // `postgres`, per `SELECT oid, datname FROM pg_database`), rescued silently
    // by CI's `retries = 2`.
    //
    // The `#[serial(pg_rls_cutover)]` above does not cover this. It is an
    // in-process lock and CI runs nextest, which forks a process per test -- as a
    // peer already recorded at `prune_tests.rs:443`-`:445`: "nextest runs each
    // test in its own process, so #[serial(pg_rls_cutover)] never serialized".
    // 13 sites carry that guard across 4 files.
    let db_name = format!("oz_rls_force_{}", std::process::id());
    {
        // Admin connection with apply_schema = false, for the same reason
        // `:377`-`:380` gives: it must not re-apply PG_INIT to the shared base DB.
        let admin_pool = match DbPool::connect_postgres(&url, false, 20, false).await {
            Ok(p) => p,
            Err(e) => {
                eprintln!("PG integration test skipped: {e}");
                #[cfg(not(feature = "pg-tests"))]
                return;
                #[cfg(feature = "pg-tests")]
                panic!(
                    "PG test enabled but the resource is unreachable - see the skip message above"
                );
            }
        };
        let admin = admin_pool
            .pg_client()
            .await
            .expect("pg_client should succeed");
        // Sweep every stale throwaway from an earlier crashed run, not just this
        // process's. This is required, not tidy: the role this test creates is
        // cluster-global while the tables it owns live inside the throwaway, so a
        // leftover `oz_rls_force_<pid>` makes the run-start sweep at `:838` die on
        // `E2BP01 role "oz_rls_owner_<pid>" cannot be dropped because some objects
        // depend on it -- 2 objects in database oz_rls_force_<pid>`, which then
        // fails every subsequent run, not just the crashed one. Measured here: two
        // databases left by an interrupted earlier version of this change turned
        // the next three runs red at a line none of them had touched. Same shape
        // as the stale sweep in `sync_store_tests.rs:25`-`:40`, which this block
        // originally omitted.
        // TWO filters, the same shape as `throwaway_pool` (sync_store_tests):
        //   1. no live session (`pg_stat_activity`), and
        //   2. this process's own throwaway is never a sweep candidate.
        // `datallowconn` is NOT a live-session signal — it is a catalog flag
        // that reads true for every ordinary database — so filtering on it
        // alone would drop a sibling test's database mid-init.
        let own_name = format!("oz_rls_force_{}", std::process::id());
        let stale: Vec<String> = admin
            .query(
                "SELECT d.datname FROM pg_database d
                 WHERE d.datname LIKE 'oz_rls_force_%'
                   AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a
                                   WHERE a.datname = d.datname)",
                &[],
            )
            .await
            .unwrap_or_default()
            .iter()
            .map(|r| r.get::<_, String>(0))
            .filter(|name| name != &own_name)
            .collect();
        for d in &stale {
            let _ = admin
                .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
                .await;
        }
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
            .await
            .expect("drop stale database should succeed");
        if let Err(e) = admin
            .execute(&format!("CREATE DATABASE {db_name}"), &[])
            .await
        {
            eprintln!("PG integration test skipped: cannot CREATE DATABASE ({e})");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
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
    let pool = match DbPool::connect_postgres(&db_url, false, 20, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client should succeed");
    // PG_INIT is applied here, explicitly, rather than by passing
    // `apply_schema = true` on the connect above. Measured, not inferred: the
    // first version of this change did pass it, and the test then reported
    // `1 passed` in 80.09s after printing `failed to connect to PostgreSQL after
    // 5 attempts: pool.get() failed: Timeout occurred while creating a new
    // object` -- on this machine, at that moment, the schema path exceeded that
    // helper's own connect budget on a freshly created database, so the error arm
    // fired, the test returned, and 220 lines of assertions silently did not run.
    //
    // Phrased that way deliberately, because the general form is NOT true: two
    // siblings in `email_pg_tests.rs` (`:920`, `:1067`) pass `apply_schema = true`
    // against a throwaway database and run green, and `pg_daily_revenue_...` in that
    // file now does the same. What is established is the 80.09s vacuous PASS, twice,
    // which is enough to prefer an explicit apply here and not enough to call the
    // helper broken. Same shape as
    // `pg_ddl_guard`'s continue-unserialized fallback at
    // `crates/kasirmu-api/src/pg_tests.rs:78`-`:82`: an error path that yields a PASS
    // is worse than one that yields a failure. `expect` here fails loudly.
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT should apply to the throwaway database");
    let ns = format!("rls-force-{}", std::process::id());
    let tenant = format!("{ns}-alpha");
    let table = format!("rls_force_probe_{}", std::process::id());
    let owner_role = format!("oz_rls_owner_{}", std::process::id());

    // Clear any probe leftovers from a crashed previous run.
    client
        .batch_execute(
            "DO $$ DECLARE r record; BEGIN
                -- A crashed run leaves FORCE RLS applied to the shared
                -- tenant tables (FORCE is non-transactional). NO FORCE
                -- them so the Proof-1 rollback assertion starts clean.
                FOR r IN
                    SELECT relname FROM pg_class
                    WHERE relkind = 'r' AND relforcerowsecurity
                      AND relname IN ('bundle_items','memo_locations','memo_recipients',
                                      'memos','offline_queue','product_activity',
                                      'product_bundles','product_taxes','product_variants',
                                      'products','refunds','sales','sent_reports','stripe_customers',
                                      'sync_terminals','tax_rates','tenant_plans',
                                      'tenant_subscription','users')
                LOOP
                    EXECUTE format('ALTER TABLE %I NO FORCE ROW LEVEL SECURITY', r.relname);
                END LOOP;
                FOR r IN
                    SELECT relname FROM pg_class
                    WHERE relkind = 'r' AND relname LIKE 'rls_force_probe_%'
                LOOP
                    EXECUTE format('DROP TABLE IF EXISTS %I', r.relname);
                END LOOP;
                FOR r IN
                    SELECT rolname FROM pg_roles WHERE rolname LIKE 'oz_rls_owner_%'
                LOOP
                    EXECUTE format('REVOKE ALL ON SCHEMA public FROM %I', r.rolname);
                    EXECUTE format('DROP ROLE IF EXISTS %I', r.rolname);
                END LOOP;
            END $$;",
        )
        .await
        .expect("probe leftovers cleanup should succeed");

    // ── Proof 1: the real cutover script executes and is idempotent. ──
    // Runs inside a transaction that ROLLBACKs below; the assertion after
    // rollback (`forced == 0`) proves FORCE RLS is transactional here.
    const CUTOVER: &str = include_str!("../../../scripts/db/rls-cutover.sql");
    client
        .batch_execute("BEGIN")
        .await
        .expect("begin should succeed");
    client
        .batch_execute(CUTOVER)
        .await
        .expect("cutover script should execute cleanly");
    client
        .batch_execute(CUTOVER)
        .await
        .expect("cutover script must be idempotent");
    // Count FORCEd tables among the 25 tables THIS script FORCEs (its step-3
    // loop, verbatim) only — a stray probe table must not skew the proof.
    //
    // Was 19: the list here had drifted three tables behind the script it
    // counts, so it silently ignored midtrans_transactions, sync_conflicts and
    // sync_entity_vectors — three tables the script does FORCE. The assertion
    // passed because it was measuring a subset of its own subject. It then
    // drifted again by one when image_refs joined the protected set and step 3
    // grew to 25. Now it names all 25.
    //
    // NOT 32: the generator's RLS_TABLES list is 32, but this test executes
    // rls-cutover.sql ALONE (include_str! above). The remaining 7 are forced by
    // scripts/db/rls-cutover-force-remaining.sql, which this test does not run.
    let forced: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class c
             JOIN unnest(ARRAY['bundle_items','image_refs','memo_locations','memo_recipients',
                               'memos','midtrans_transactions','offline_queue','product_activity',
                               'product_bundles','product_taxes','product_variants',
                               'products','refunds','sales','sent_reports','stripe_customers',
                               'sync_conflicts','sync_entity_vectors','sync_terminals','tax_rates',
                               'tenant_plans','tenant_subscription','users','snapshot_versions','webhook_endpoints']) AS t(name)
               ON c.relname = t.name
             WHERE c.relforcerowsecurity",
            &[],
        )
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        forced, 25,
        "the cutover must FORCE every tenant-scoped table"
    );
    client
        .batch_execute("ROLLBACK")
        .await
        .expect("rollback should succeed");
    let forced: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class c
             JOIN unnest(ARRAY['bundle_items','image_refs','memo_locations','memo_recipients',
                               'memos','midtrans_transactions','offline_queue','product_activity',
                               'product_bundles','product_taxes','product_variants',
                               'products','refunds','sales','sent_reports','stripe_customers',
                               'sync_conflicts','sync_entity_vectors','sync_terminals','tax_rates',
                               'tenant_plans','tenant_subscription','users','snapshot_versions','webhook_endpoints']) AS t(name)
               ON c.relname = t.name
             WHERE c.relforcerowsecurity",
            &[],
        )
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        forced, 0,
        "the rollback must leave the shared schema untouched"
    );

    // ── Proof 2: FORCE blocks a non-superuser table owner. ──
    // The dev connection is a superuser (superusers bypass RLS even with
    // FORCE), so this proof uses a dedicated non-superuser role that OWNS
    // a dedicated table — the same ownership relationship the cutover
    // assumes between the migration role and the app role.
    client
        .batch_execute(&format!(
            "DROP TABLE IF EXISTS {table};
             DROP ROLE IF EXISTS {owner_role};
             CREATE ROLE {owner_role} NOLOGIN;
             GRANT USAGE ON SCHEMA public TO {owner_role};
             CREATE TABLE {table} (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL);
             ALTER TABLE {table} OWNER TO {owner_role};
             ALTER TABLE {table} ENABLE ROW LEVEL SECURITY;
             ALTER TABLE {table} FORCE ROW LEVEL SECURITY;
             CREATE POLICY tenant_isolation ON {table}
               USING (tenant_id = current_setting('oz.tenant_id', true))
               WITH CHECK (tenant_id = current_setting('oz.tenant_id', true));"
        ))
        .await
        .expect("probe table setup should succeed");

    // Act as the owner on a dedicated connection so SET ROLE never leaks
    // onto a pooled connection another test might reuse.
    //
    // `db_url`, not `url`: the role this session assumes owns a table that now
    // lives in the throwaway database, and roles are cluster-global while
    // relations are not. Pointing this at the base URL made the owner's INSERT
    // fail with `E42P01 relation "rls_force_probe_<pid>" does not exist` -- the
    // table was real, the owner was simply standing in the other database. `url`
    // remains only as the administrative endpoint for CREATE / DROP DATABASE.
    let (owner, conn) = tokio_postgres::connect(&db_url, tokio_postgres::NoTls)
        .await
        .expect("dedicated owner connection should succeed");
    tokio::spawn(async move {
        let _ = conn.await;
    });
    owner
        .execute(&format!("SET ROLE {owner_role}"), &[])
        .await
        .expect("SET ROLE should succeed");
    // Seed the owner's row WITH the GUC set (WITH CHECK requires it).
    owner
        .execute("SELECT set_config('oz.tenant_id', $1, false)", &[&tenant])
        .await
        .expect("set_config should succeed");
    owner
        .execute(
            &format!("INSERT INTO {table} (id, tenant_id) VALUES ($1, $2)"),
            &[&format!("{ns}-row"), &tenant],
        )
        .await
        .expect("owner seed should succeed");
    // Clear the GUC — from here on the owner runs WITHOUT it.
    owner
        .execute("RESET oz.tenant_id", &[])
        .await
        .expect("reset should succeed");

    // Without the GUC, FORCE applies to the OWNER: nothing visible,
    // writes rejected — a missed `WHERE tenant_id = ?` fails closed.
    let visible: i64 = owner
        .query_one(&format!("SELECT count(*) FROM {table}"), &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        visible, 0,
        "FORCE must isolate the table owner when oz.tenant_id is unset"
    );
    let insert_err = owner
        .execute(
            &format!("INSERT INTO {table} (id, tenant_id) VALUES ($1, $2)"),
            &[&format!("{ns}-intruder"), &tenant],
        )
        .await
        .expect_err("FORCE must reject the owner's write when oz.tenant_id is unset");
    let detail = insert_err
        .as_db_error()
        .map(|d| d.message().to_string())
        .unwrap_or_default();
    assert!(
        detail.contains("row-level security"),
        "expected an RLS violation, got: {detail}"
    );

    // With the GUC set, the owner sees only that tenant's rows again.
    owner
        .execute("SELECT set_config('oz.tenant_id', $1, false)", &[&tenant])
        .await
        .expect("set_config should succeed");
    let visible: i64 = owner
        .query_one(&format!("SELECT count(*) FROM {table}"), &[])
        .await
        .expect("count should succeed")
        .get(0);
    assert_eq!(
        visible, 1,
        "the seeded row must be visible with the GUC set"
    );

    // Cleanup: drop the owner role and its table unconditionally.
    owner
        .execute("RESET ROLE", &[])
        .await
        .expect("reset role should succeed");
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    client
        .batch_execute(&format!(
            "DROP TABLE IF EXISTS {table};
             REVOKE ALL ON SCHEMA public FROM {owner_role};
             DROP ROLE IF EXISTS {owner_role};"
        ))
        .await
        .expect("probe cleanup should succeed");

    // Release the database. The role was dropped above (roles are cluster-global,
    // so that part had to stay); the tables never left this database.
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin_pool = match DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(p) => p,
        Err(_) => return,
    };
    if let Ok(admin) = admin_pool.pg_client().await {
        let _ = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
            .await;
    }
}

/// A connection killed server-side (PG addon idle-timeout, restart,
/// `pg_terminate_backend`) must be recycled — the next `pool.get()`
/// returns a WORKING connection, not the stale socket.
///
/// This is the behavior `RecyclingMethod::Fast`'s `is_closed()` probe
/// relies on (SOTA finding F): deadpool 0.12 has no max_lifetime, so
/// server-closed connections are detected reactively on checkout.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_stale_connection_recycled() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG stale-connection integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // Take one connection and find its backend PID.
    let client = pool.get().await.expect("get should succeed");
    let pid: i32 = client
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .expect("pg_backend_pid should work")
        .get(0);

    // Kill it server-side, simulating the PG addon dropping the session.
    let killer = pool.get().await.expect("second get should succeed");
    killer
        .execute("SELECT pg_terminate_backend($1)", &[&pid])
        .await
        .expect("pg_terminate_backend should succeed");
    drop(killer); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The next query on the killed client must fail — proving it really
    // is dead (not a false-positive scenario).
    let query_after_kill = client.query_one("SELECT 1", &[]).await;
    assert!(
        query_after_kill.is_err(),
        "the terminated connection must fail its next query"
    );
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The pool must recycle it: a fresh get() gives a working connection.
    let fresh = pool
        .get()
        .await
        .expect("pool must hand out a new connection");
    let row = fresh
        .query_one("SELECT 1", &[])
        .await
        .expect("fresh connection must serve queries after recycle");
    assert_eq!(row.get::<_, i32>(0), 1);
}

// ── C7 live verification: RLS posture against a real PostgreSQL ──────────────

/// A `CloudServerConfig` for the live HTTP test, built field-by-field so no
/// stray environment variable can steer it.
fn test_cloud_config() -> crate::config::CloudServerConfig {
    crate::config::CloudServerConfig {
        db_path: ":memory:".into(),
        database_url: None,
        require_tls: false,
        db_pool_size: 4,
        apply_schema: false,
        port: 3099,
        admin_key: None,
        // ADR-83: no admin key here, so the fixture is a waived boot — the
        // shape config loading actually permits.
        allow_open_mint: true,
        allow_rls_unenforced: false,
        master_key_posture: crate::config::MasterKeyPosture::Absent,
        enforce_plans: false,
        sync_min_app_version: None,
        production: false,
        log_format: crate::config::LogFormat::Plain,
        redirect_only: false,
        sync_redirect_url: None,
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
        api_secret: None,
        redis_url: None,
        admin_email: "test-admin@kasir.mu".into(),
        smtp_host: None,
        smtp_port: 587,
        smtp_user: None,
        smtp_password: None,
        smtp_from: "no-reply@kasir.mu".into(),
    }
}

/// C7 live verification: `rls_facts` against a real PostgreSQL server, and the
/// verdict it produces for the dev container as it stands.
///
/// Commit `e7aec886c` shipped the posture logic with its SQL code-review-covered
/// only. This is the executed form.
///
/// Three things, in the order that makes a failure informative:
///
/// 1. The facts the query returns are corroborated against an INDEPENDENT
///    catalog read (role, superuser flag, policy count), so the query is
///    compared against the server rather than against itself.
/// 2. The verdict for the dev container AS IT STANDS is asserted and printed.
/// 3. A negative control — in-process AND live — so a posture function that
///    always returned one variant could not pass.
///
/// Read-only: no DDL, no role creation, and it does not run
/// `scripts/db/rls-cutover.sql`. The live control uses `SET ROLE` on this test's
/// own session (restored with `RESET ROLE`), which changes nothing in the
/// shared schema.
///
/// Self-skips when Postgres is unreachable (the crate's established pattern),
/// printing `PG integration test skipped: ...` so a skip is never mistaken for
/// a pass.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_rls_posture_matches_the_live_server() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 4, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client should succeed");

    // ── 1. The facts, corroborated against an independent catalog read. ──
    let facts = rls_facts(&client)
        .await
        .expect("rls_facts must succeed against a live schema");

    let expected_role: String = client
        .query_one("SELECT current_user::text", &[])
        .await
        .expect("current_user read should succeed")
        .get(0);
    let expected_super: bool = client
        .query_one(
            "SELECT COALESCE((SELECT rolsuper FROM pg_roles WHERE rolname = current_user), false)",
            &[],
        )
        .await
        .expect("rolsuper read should succeed")
        .get(0);
    let expected_bypass: bool = client
        .query_one(
            "SELECT COALESCE((SELECT rolbypassrls FROM pg_roles WHERE rolname = current_user), false)",
            &[],
        )
        .await
        .expect("rolbypassrls read should succeed")
        .get(0);
    // Each protected table carries exactly one `tenant_isolation` policy, so on
    // this schema the policy count and the protected-table count must agree.
    let policy_count: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_policies \
             WHERE schemaname = 'public' AND policyname = 'tenant_isolation'",
            &[],
        )
        .await
        .expect("policy count should succeed")
        .get(0);
    let expected_policy_count = EXPECTED_RLS_TABLES.len() as i64;
    let expected_names: Vec<&str> = EXPECTED_RLS_TABLES.to_vec();
    let expected_names_present: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND c.relkind = 'r' \
               AND c.relname = ANY($1) \
               AND EXISTS (SELECT 1 FROM pg_policies p \
                           WHERE p.schemaname = n.nspname \
                             AND p.tablename = c.relname \
                             AND p.policyname = 'tenant_isolation')",
            &[&expected_names],
        )
        .await
        .expect("expected tenant policy coverage query should succeed")
        .get(0);
    let scoped_policy_count: i64 = client
        .query_one(
            "SELECT count(DISTINCT p.tablename) FROM pg_policies p \
             WHERE p.schemaname = 'public' AND p.policyname = 'tenant_isolation' \
               AND p.tablename = ANY($1) AND p.cmd = 'ALL' \
               AND p.qual LIKE '%tenant_id%oz.tenant_id%' \
               AND p.with_check LIKE '%tenant_id%oz.tenant_id%'",
            &[&expected_names],
        )
        .await
        .expect("tenant-scoped policy shape query should succeed")
        .get(0);
    let rls_enabled_count: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND c.relkind = 'r' \
               AND c.relname = ANY($1) AND c.relrowsecurity",
            &[&expected_names],
        )
        .await
        .expect("expected RLS-enabled table count should succeed")
        .get(0);
    let forced_count: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND c.relkind = 'r' \
               AND c.relname = ANY($1) AND c.relrowsecurity AND c.relforcerowsecurity",
            &[&expected_names],
        )
        .await
        .expect("expected FORCE count should succeed")
        .get(0);

    assert_eq!(
        facts.role, expected_role,
        "role must be the connection's own"
    );
    assert_eq!(
        facts.is_superuser, expected_super,
        "superuser flag must match pg_roles"
    );
    assert_eq!(
        facts.can_bypass_rls, expected_bypass,
        "BYPASSRLS flag must match pg_roles"
    );
    // ── 1b. Policy-set completeness. This is the post-cutover shape: the dev
    //        container connects as a superuser until the FORCE cutover runs, so
    //        demanding a complete FORCEd set here would fail before it could
    //        exercise the verdict mapping below. The dedicated acceptance test
    //        `pg_integration_rls_cutover_is_complete` demands it unconditionally.
    let restricted_role = !facts.is_superuser && !facts.can_bypass_rls;
    if restricted_role {
        assert_eq!(
            i64::from(facts.protected_tables),
            policy_count,
            "protected_tables must equal the tenant_isolation policy count"
        );
        assert_eq!(
            policy_count, expected_policy_count,
            "all expected tables need policies"
        );
        assert_eq!(
            expected_names_present, expected_policy_count,
            "every expected tenant table must carry tenant_isolation"
        );
        assert_eq!(
            rls_enabled_count, expected_policy_count,
            "RLS must be enabled everywhere"
        );
        assert_eq!(
            forced_count, expected_policy_count,
            "FORCE must be enabled everywhere"
        );
        assert_eq!(
            scoped_policy_count, expected_policy_count,
            "every expected policy must scope USING and WITH CHECK to the tenant"
        );
        assert_eq!(facts.expected_tables_present as i64, expected_policy_count);
        assert_eq!(
            facts.tenant_scoped_policy_tables as i64,
            expected_policy_count
        );
        assert_eq!(facts.rls_enabled_tables as i64, expected_policy_count);
        assert_eq!(
            facts.granted_tables as i64, expected_policy_count,
            "the connection role must hold SELECT on every protected table"
        );
        assert_eq!(facts.forced_tables as i64, expected_policy_count);
        assert!(
            facts.forced_tables <= facts.protected_tables,
            "forced ({}) cannot exceed protected ({})",
            facts.forced_tables,
            facts.protected_tables
        );
    } else {
        eprintln!(
            "C7 cutover completeness not asserted: role={} superuser={} bypassrls={}",
            facts.role, facts.is_superuser, facts.can_bypass_rls
        );
    }

    // ── 2. The verdict for the dev container as it stands. ──
    let posture = RlsPosture::from_facts(&facts);
    println!(
        "C7 live RLS posture: url={url} role={} superuser={} forced={} protected={} verdict={}",
        facts.role,
        facts.is_superuser,
        facts.forced_tables,
        facts.protected_tables,
        posture.as_str()
    );
    println!("C7 live RLS message: {}", posture.message(&facts.role));

    // The verdict must follow from the live facts — the mapping the review
    // predicted, confirmed against a real catalog.
    let expected = if facts.protected_tables == 0 {
        RlsPosture::NoProtectedTables
    } else if facts.is_superuser {
        RlsPosture::BypassedBySuperuser {
            tables: facts.protected_tables,
        }
    } else if facts.can_bypass_rls {
        RlsPosture::BypassedByRoleAttribute {
            tables: facts.protected_tables,
        }
    } else if facts.expected_tables_present != EXPECTED_RLS_TABLES.len() as u32
        || facts.protected_tables != EXPECTED_RLS_TABLES.len() as u32
        || facts.tenant_scoped_policy_tables != EXPECTED_RLS_TABLES.len() as u32
        || facts.rls_enabled_tables != EXPECTED_RLS_TABLES.len() as u32
        || facts.granted_tables != EXPECTED_RLS_TABLES.len() as u32
        || facts.forced_tables != EXPECTED_RLS_TABLES.len() as u32
    {
        RlsPosture::IncompletePolicySet {
            present: facts.expected_tables_present,
            actual: facts.protected_tables,
            expected: EXPECTED_RLS_TABLES.len() as u32,
        }
    } else if facts.forced_tables >= facts.protected_tables {
        RlsPosture::Enforced {
            tables: facts.protected_tables,
        }
    } else if facts.forced_tables == 0 {
        RlsPosture::BypassedByOwnerRole {
            total: facts.protected_tables,
        }
    } else {
        RlsPosture::PartiallyEnforced {
            forced: facts.forced_tables,
            total: facts.protected_tables,
        }
    };
    assert_eq!(posture, expected, "verdict must follow from the live facts");

    // The documented blocker, asserted only while the container is in that
    // state (another session may legitimately change it): a superuser bypasses
    // RLS even where FORCE is set, and no migration sets FORCE, so the shipped
    // schema's policies are inert on this connection.
    if facts.is_superuser {
        assert!(
            !posture.is_enforced(),
            "a superuser connection must never report Enforced, got {posture:?}"
        );
        if facts.protected_tables > 0 {
            assert_eq!(
                posture,
                RlsPosture::BypassedBySuperuser {
                    tables: facts.protected_tables
                },
                "the dev container connects as a superuser: the documented bypass"
            );
        }
    }

    // ── 3a. Negative control (in-process): the verdict must CHANGE. ──
    // The probe's table count is DERIVED from the same pinned expected set
    // the verdict reads, never a literal: hardcoded 31s read
    // IncompletePolicySet { present: 31, actual: 31, expected: 32 } once the
    // set grew to 32, failing deterministically on a fresh Postgres service
    // (CI coverage-floors included) for a fixture reason, not a schema one.
    let probe_total = EXPECTED_RLS_TABLES.len() as u32;
    let probe = |is_superuser: bool, can_bypass_rls: bool, forced: u32| RlsFacts {
        role: "probe".into(),
        is_superuser,
        can_bypass_rls,
        forced_tables: forced,
        protected_tables: probe_total,
        expected_tables_present: probe_total,
        tenant_scoped_policy_tables: probe_total,
        rls_enabled_tables: probe_total,
        granted_tables: probe_total,
    };
    let superuser_verdict = RlsPosture::from_facts(&probe(true, false, probe_total));
    let bypassrls_verdict = RlsPosture::from_facts(&probe(false, true, probe_total));
    let owner_verdict = RlsPosture::from_facts(&probe(false, false, 0));
    let enforced_verdict = RlsPosture::from_facts(&probe(false, false, probe_total));
    let empty_verdict = RlsPosture::from_facts(&RlsFacts {
        role: "probe".into(),
        is_superuser: false,
        can_bypass_rls: false,
        forced_tables: 0,
        protected_tables: 0,
        expected_tables_present: 0,
        tenant_scoped_policy_tables: 0,
        rls_enabled_tables: 0,
        granted_tables: 0,
    });
    assert_eq!(
        superuser_verdict,
        RlsPosture::BypassedBySuperuser {
            tables: probe_total
        }
    );
    assert_eq!(
        bypassrls_verdict,
        RlsPosture::BypassedByRoleAttribute {
            tables: probe_total
        }
    );
    assert_eq!(
        owner_verdict,
        RlsPosture::BypassedByOwnerRole { total: probe_total }
    );
    assert_eq!(
        enforced_verdict,
        RlsPosture::Enforced {
            tables: probe_total
        }
    );
    assert_eq!(empty_verdict, RlsPosture::NoProtectedTables);
    assert_ne!(
        superuser_verdict, owner_verdict,
        "verdict must vary with the facts"
    );
    assert_ne!(
        owner_verdict, enforced_verdict,
        "verdict must vary with the facts"
    );

    // ── 3b. Negative control (LIVE): change the connection's role and watch
    //        the query report it. `SET ROLE` is session-scoped on this test's
    //        own client; `RESET ROLE` restores it.
    //
    //        The probe role depends on where the test connected from: against
    //        the superuser fixture it switches INTO `oz_app`; when the URL
    //        already connects as `oz_app` (the post-cutover shape) `SET ROLE
    //        oz_app` is a no-op, so it switches into the BYPASSRLS resolver
    //        role instead — still a role change, still a verdict change. ──
    let (probe_role, probe_is_superuser, probe_bypasses) = if facts.role == "oz_app" {
        ("oz_webhook_resolver", false, true)
    } else {
        ("oz_app", false, false)
    };
    match client.execute(&format!("SET ROLE {probe_role}"), &[]).await {
        Ok(_) => {
            // Capture the result BEFORE asserting: a panic between SET ROLE and
            // RESET ROLE would return this pooled connection to the pool still
            // wearing the probe role, leaking it into another test.
            let as_probe_result = rls_facts(&client).await;
            let _ = client.execute("RESET ROLE", &[]).await;
            let as_probe = as_probe_result.expect("rls_facts must succeed after SET ROLE");

            assert_eq!(
                as_probe.role, probe_role,
                "the query must report the switched role"
            );
            assert_eq!(
                as_probe.is_superuser, probe_is_superuser,
                "superuser flag must follow the probe role"
            );
            assert_eq!(
                as_probe.can_bypass_rls, probe_bypasses,
                "BYPASSRLS flag must follow the probe role"
            );
            assert_ne!(
                as_probe.role, facts.role,
                "the live control must actually change the role"
            );
            if facts.protected_tables > 0 {
                assert_ne!(
                    RlsPosture::from_facts(&as_probe),
                    posture,
                    "the verdict must change when the connection's role changes — a \
                     posture function that always returned one variant would fail here"
                );
            }
        }
        Err(e) => {
            println!(
                "C7 live role control not run: SET ROLE {probe_role} rejected ({e}); the \
                 in-process control above still proves the verdict varies"
            );
        }
    }
}

/// Post-cutover acceptance gate (`pg-tests` feature only, opt-in).
///
/// Demands the documented finished state: a role that cannot bypass RLS, every
/// expected tenant table carrying exactly one tenant-scoped policy, RLS + FORCE
/// everywhere, and the verdict `enforced`.
///
/// OPT-IN because CI's Postgres service is a fresh, un-cutovered database and a
/// fresh service would fail this before the cutover is even relevant. Set
/// `OZ_RLS_CUTOVER_ACCEPTANCE=1` and point `OZ_TEST_PG_URL` at the app role after
/// running `scripts/db/rls-cutover.sql` + `rls-cutover-force-remaining.sql`.
/// `pg_integration_rls_posture_matches_the_live_server` is the ungated test that
/// must pass in both states.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_rls_cutover_is_complete() {
    if std::env::var(OZ_RLS_CUTOVER_ACCEPTANCE_ENV).as_deref() != Ok("1") {
        eprintln!(
            "cutover acceptance skipped: set OZ_RLS_CUTOVER_ACCEPTANCE=1 and OZ_TEST_PG_URL \
             to the app role to run it"
        );
        return;
    }
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 4, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client should succeed");
    let facts = rls_facts(&client).await.expect("rls_facts must succeed");
    let expected = EXPECTED_RLS_TABLES.len() as u32;

    assert!(
        !facts.is_superuser,
        "cutover acceptance requires a non-superuser role, got {}",
        facts.role
    );
    assert!(
        !facts.can_bypass_rls,
        "cutover acceptance requires a role without BYPASSRLS, got {}",
        facts.role
    );
    assert_eq!(facts.protected_tables, expected, "policy set incomplete");
    assert_eq!(
        facts.expected_tables_present, expected,
        "an expected table is missing its tenant_isolation policy"
    );
    assert_eq!(
        facts.tenant_scoped_policy_tables, expected,
        "a policy does not uniquely and exactly scope to the tenant"
    );
    assert_eq!(
        facts.rls_enabled_tables, expected,
        "RLS must be enabled on every expected table"
    );
    assert_eq!(
        facts.forced_tables, expected,
        "FORCE ROW LEVEL SECURITY must be set on every expected table"
    );
    assert_eq!(
        RlsPosture::from_facts(&facts),
        RlsPosture::Enforced { tables: expected },
        "the finished cutover must report an enforced posture"
    );
}

/// C7 live verification, end to end: `/health` carries the live RLS verdict.
///
/// The boot wiring logs the verdict at ERROR when it is not Enforced, and the
/// health handler reads the same catalog through the same pool. This proves the
/// field on the wire equals what the live query says, so the published field
/// cannot silently drift from the query behind it.
///
/// Built with the crate's own router (`build_router`) and the same
/// `CloudServerState` shape the PG branch uses in `main.rs`: a real PG pool plus
/// the in-memory SQLite fallback that the PG branch never reads.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_health_reports_the_live_rls_posture() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // `connect_postgres` returns the pool enum; the PG branch is what we want.
    let pool = match DbPool::connect_postgres(&url, false, 4, false).await {
        Ok(DbPool::Postgres(p)) => p,
        Ok(DbPool::Sqlite(_)) => {
            eprintln!("PG integration test skipped: URL resolved to SQLite");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // The verdict the live query produces, read on a client of the same pool.
    let client = pool.get().await.expect("pool.get should succeed");
    let facts = rls_facts(&client).await.expect("rls_facts must succeed");
    let expected = RlsPosture::from_facts(&facts).as_str();

    // Release the client and pre-warm the pool BEFORE the request. The health
    // handler bounds its own pool checkout to 2s (a deliberate fail-fast for the
    // Docker healthcheck), and on a loaded container establishing a fresh
    // connection can exceed that — which would report a degraded "unknown"
    // posture for a reason unrelated to the posture itself. An idle connection
    // makes that 2s bound measure the catalog query instead.
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let warm = pool.get().await.expect("pool warm-up should succeed");
    drop(warm); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let state = crate::CloudServerState {
        db: std::sync::Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: Some(pool.clone()),
        started_at: std::time::Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = crate::build_router(
        state,
        crate::rate_limit::RateLimiterState::new(),
        &test_cloud_config(),
        Some(pool),
    );

    use tower::ServiceExt;
    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/health")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .expect("health request should complete");
    assert_eq!(resp.status(), 200, "health always returns 200");

    use http_body_util::BodyExt;
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

    let field = json["rls_posture"]
        .as_str()
        .expect("rls_posture must be a string on /health");
    assert_eq!(
        field, expected,
        "the published rls_posture must equal the live query's verdict"
    );
    assert_ne!(
        field, "unknown",
        "the health path could not read the catalog"
    );
    assert_ne!(
        field, "not_applicable",
        "the PG branch must report a real verdict, not the SQLite placeholder"
    );
    println!("C7 live /health rls_posture = {field}");
}

/// CI cutover acceptance: build a throwaway database from the generated
/// Postgres schema, apply BOTH shipped cutover scripts, log in as the
/// application role they create, and require `Enforced`.
///
/// This is the default-run twin of `pg_integration_rls_cutover_is_complete`,
/// which is opt-in (`OZ_RLS_CUTOVER_ACCEPTANCE`) because it needs an operator-
/// cutover database it does not own. Here the test performs the cutover itself:
/// a schema change, a script edit, or a missing GRANT that breaks cutover turns
/// CI red without anyone remembering to run the manual acceptance.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_rls_cutover_acceptance_builds_a_cluster_from_scripts() {
    const CUTOVER: &str = include_str!("../../../scripts/db/rls-cutover.sql");
    const COMPLETION: &str = include_str!("../../../scripts/db/rls-cutover-force-remaining.sql");

    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let db_name = format!("oz_cut_ci_{}", std::process::id());

    let admin_pool = match DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG cutover-acceptance test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool.pg_client().await.expect("admin client");

    // Same two-filter sweep as `throwaway_pool`: no live session, and never
    // this process's own database. `datallowconn` is a catalog flag, not a
    // liveness signal.
    let stale: Vec<String> = admin
        .query(
            "SELECT d.datname FROM pg_database d
             WHERE d.datname LIKE 'oz_cut_ci_%'
               AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a
                               WHERE a.datname = d.datname)",
            &[],
        )
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|name| name != &db_name)
        .collect();
    for d in &stale {
        let _ = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await;
    }
    let _ = admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
    admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
        .expect("create the cutover-acceptance database");

    // Point the same URL at the throwaway database, preserving any query.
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

    let pool = DbPool::connect_postgres(&db_url, false, 20, false)
        .await
        .expect("connect to the fresh database");
    let client = pool
        .pg_client()
        .await
        .expect("client on the fresh database");
    client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
        .expect("PG_INIT must apply to a fresh database");
    client
        .batch_execute(CUTOVER)
        .await
        .expect("rls-cutover.sql must apply to the generated schema");
    client
        .batch_execute(COMPLETION)
        .await
        .expect("rls-cutover-force-remaining.sql must apply after the base cutover");

    // The scripts create the role NOLOGIN; acceptance needs to log in as it.
    client
        .batch_execute("ALTER ROLE oz_app LOGIN PASSWORD 'oz_ci_acceptance_pw'")
        .await
        .expect("enable login for the cutover role");

    let (_scheme, rest) = db_url.split_once("://").expect("URL must carry a scheme");
    let (_userinfo, host_and_db) = rest
        .split_once('@')
        .expect("URL must carry credentials for the admin role");
    let role_url = format!("postgres://oz_app:oz_ci_acceptance_pw@{host_and_db}");

    let role_pool = DbPool::connect_postgres(&role_url, false, 4, false)
        .await
        .expect("the cutover role must be able to log in");
    let role_client = role_pool.pg_client().await.expect("role client");
    let facts = rls_facts(&role_client).await.expect("rls_facts as oz_app");
    let expected = EXPECTED_RLS_TABLES.len() as u32;
    assert_eq!(
        RlsPosture::from_facts(&facts),
        RlsPosture::Enforced { tables: expected },
        "a fresh schema + both cutover scripts, read as the application role, must be enforced \
         (facts: forced={} protected={} granted={} policies={})",
        facts.forced_tables,
        facts.protected_tables,
        facts.granted_tables,
        facts.tenant_scoped_policy_tables
    );
    assert_eq!(
        facts.granted_tables, expected,
        "every protected table must be granted to the cutover role"
    );

    // Best-effort cleanup; the sweep above collects a crashed run's leftover.
    drop(role_client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(role_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    println!(
        "cutover acceptance: enforced {}/{} protected tables, {} granted, as {}",
        facts.forced_tables, facts.protected_tables, facts.granted_tables, facts.role
    );
    let _ = admin
        .batch_execute("ALTER ROLE oz_app NOLOGIN PASSWORD NULL")
        .await;
    let _ = admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// `describe_pg_error` is the only thing standing between an
/// operator and the literal string `db error` when a migration or
/// RLS read fails (the 2026-09-18 outage shape). A server-raised
/// error carrying every diagnostic field must render all of them —
/// message, SQLSTATE, constraint, table, column, detail, hint —
/// and a failure where the server never answered (connection
/// refused) must fall back to the transport error's own message
/// without inventing a SQLSTATE.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_describe_pg_error_renders_server_detail_not_db_error() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match DbPool::connect_postgres(&url, false, 1, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client");
    let err = client
        .batch_execute(
            "DO $$ BEGIN \
               RAISE EXCEPTION 'probe migration failure' \
                 USING ERRCODE = '42P01', \
                       DETAIL = 'probe detail', \
                       HINT = 'probe hint', \
                       COLUMN = 'probe_column', \
                       CONSTRAINT = 'probe_constraint', \
                       TABLE = 'probe_table'; \
             END $$",
        )
        .await
        .expect_err("the raised exception must surface as an error");
    assert_eq!(
        err.to_string(),
        "db error",
        "precondition: the bare Display really is the useless string"
    );
    let rendered = describe_pg_error(&err);
    for needle in [
        "probe migration failure",
        "SQLSTATE 42P01",
        "constraint=probe_constraint",
        "table=probe_table",
        "column=probe_column",
        "detail=probe detail",
        "hint=probe hint",
    ] {
        assert!(
            rendered.contains(needle),
            "rendered error must carry {needle:?}: {rendered}"
        );
    }

    // No server answer: no DbError fields exist, so the transport
    // message is rendered as-is.
    let refused = tokio_postgres::connect(
        "host=127.0.0.1 port=1 user=postgres dbname=postgres connect_timeout=2",
        tokio_postgres::NoTls,
    )
    .await;
    let Err(refused) = refused else {
        panic!("connecting to port 1 must be refused");
    };
    assert!(
        refused.as_db_error().is_none(),
        "precondition: a refused connect has no server error: {refused}"
    );
    let rendered = describe_pg_error(&refused);
    assert_eq!(rendered, refused.to_string());
    assert!(
        !rendered.contains("SQLSTATE"),
        "no SQLSTATE may be invented for a transport failure: {rendered}"
    );
}

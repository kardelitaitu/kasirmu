use std::path::Path;
use std::time::Duration;

use super::*;

#[test]
fn resolve_session_returns_context_for_valid_token() {
    let state = AppState::for_test();
    let ctx = SessionContext::new(
        "u1".into(),
        "r1".into(),
        "t1".into(),
        "s1".into(),
        "i1".into(),
        "type1".into(),
        None,
        0,
    );
    state
        .session_store
        .write()
        .unwrap()
        .insert("tok-abc".into(), ctx.clone());

    let resolved = state.resolve_session("tok-abc").unwrap();
    assert_eq!(resolved.store_id, "s1");
    assert_eq!(resolved.user_id, "u1");
}

#[test]
fn resolve_session_returns_error_for_unknown_token() {
    let state = AppState::for_test();
    let result = state.resolve_session("nonexistent");
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[test]
fn resolve_session_with_empty_token() {
    let state = AppState::for_test();
    let result = state.resolve_session("");
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[test]
fn resolve_session_rejects_and_removes_expired_token() {
    let state = AppState::for_test();
    let expired = SessionContext::new(
        "u-expired".into(),
        "r1".into(),
        "t1".into(),
        "store-expired".into(),
        "i1".into(),
        "pos".into(),
        Some(1),
        0,
    );
    state
        .session_store
        .write()
        .unwrap()
        .insert("expired-token".into(), expired);

    assert!(matches!(
        state.resolve_session("expired-token"),
        Err(AppError::InvalidSession)
    ));
    assert!(
        !state
            .session_store
            .read()
            .unwrap()
            .contains_key("expired-token")
    );
}

#[test]
fn resolve_scope_isolates_store_databases() {
    let temp_dir = kasirmu_test_support::tempdir();
    let manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    let state = AppState::for_test_with_db_manager(manager);
    for (token, store_id) in [("token-a", "store-a"), ("token-b", "store-b")] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-1".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    let (_, store_a) = state.resolve_scope("token-a").unwrap();
    let conn_a = store_a.lock().unwrap();
    conn_a
        .execute_batch(
            "CREATE TABLE scope_probe (value TEXT NOT NULL); INSERT INTO scope_probe VALUES ('A');",
        )
        .unwrap();
    drop(conn_a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let (_, store_b) = state.resolve_scope("token-b").unwrap();
    let conn_b = store_b.lock().unwrap();
    let table_count: i64 = conn_b
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'scope_probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 0, "store B must not see store A data");
}

#[test]
fn resolve_session_returns_full_context() {
    let state = AppState::for_test();
    let ctx = SessionContext::new(
        "user-full".into(),
        "role-manager".into(),
        "term-kitchen".into(),
        "store-main".into(),
        "instance-1".into(),
        "kds".into(),
        None,
        0,
    );
    state
        .session_store
        .write()
        .unwrap()
        .insert("tok-full".into(), ctx);

    let resolved = state.resolve_session("tok-full").unwrap();
    assert_eq!(resolved.user_id, "user-full");
    assert_eq!(resolved.role_id, "role-manager");
    assert_eq!(resolved.terminal_id, "term-kitchen");
    assert_eq!(resolved.store_id, "store-main");
    assert_eq!(resolved.instance_id, "instance-1");
    assert_eq!(resolved.type_key, "kds");
}

#[test]
fn resolve_session_clone_preserves_all_fields() {
    let state = AppState::for_test();
    let ctx = SessionContext::new(
        "u1".into(),
        "r1".into(),
        "t1".into(),
        "s1".into(),
        "i1".into(),
        "type1".into(),
        None,
        0,
    );
    state
        .session_store
        .write()
        .unwrap()
        .insert("tok".into(), ctx.clone());

    let resolved = state.resolve_session("tok").unwrap();
    // Clone should produce identical values
    let cloned = resolved.clone();
    assert_eq!(cloned.store_id, "s1");
    assert_eq!(cloned.user_id, "u1");
    assert_eq!(cloned.type_key, "type1");
}

#[tokio::test]
async fn store_with_tid_creates_store_with_cache() {
    let state = AppState::for_test();
    let tid = state.terminal_id.lock().await.clone();
    let conn = state.db.lock().await;
    let store = state.store_with_tid(&conn, tid);
    let _ = store;
}

#[test]
fn for_test_creates_valid_state() {
    let state = AppState::for_test();
    assert_eq!(state.db_path.to_str(), Some(":memory:"));
    assert!(state.app.is_none());
    assert!(state.plugin_watcher.is_none());
    assert_eq!(state.plugin_change_refused.load(Ordering::SeqCst), 0);
}

// ── C2: an unverified plugin change is refused, never hot-swapped ──

/// Write a minimal valid plugin directory for integration tests.
fn write_plugin_dir(root: &Path, script: &str) {
    let plugin_dir = root.join("test-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        r#"[plugin]
name = "test-plugin"
version = "1.0.0"

[capabilities]
scripts = ["main.lua"]

[permissions]
required_permissions = ["cart:read", "cart:write"]
"#,
    )
    .unwrap();
    std::fs::write(plugin_dir.join("main.lua"), script).unwrap();
    // Approve what the manifest declares: the operator grant gate (C2) refuses
    // an unapproved permission, and this fixture exists to exercise the WATCHER,
    // not the gate. Written first so the test can then prove that editing the
    // script (not the grant) is what gets refused.
    std::fs::write(
        root.join("plugin-grants.json"),
        r#"{"schema_version":1,"grants":{"test-plugin":["cart:read","cart:write"]}}"#,
    )
    .unwrap();
}

/// The watcher observes a change and REFUSES it: the live manager keeps serving
/// the exact plugin set it was loaded with, and the loaded content hash is
/// unchanged.
///
/// This is the regression test for the silent hot-swap. The old wiring rebuilt
/// the manager from disk on any file event, so writing one `.lua` file into the
/// plugins directory bought in-process execution about a second later, with no
/// verification of the bytes at all. If that behaviour returns, the new plugin
/// becomes live and this test fails on both the hash and the discount.
#[tokio::test]
async fn plugin_change_is_refused_and_live_set_survives() {
    let tmp = kasirmu_test_support::tempdir();
    write_plugin_dir(tmp.path(), "oz.apply_discount(\"cart\", 10)\n");

    // The live runtime, built exactly as AppState builds it at startup.
    // The fixture is unsigned, and signing is required by default (G8.1). State
    // the policy in code rather than inheriting KASIRMU_PLUGIN_DEV_MODE, which a
    // parallel test could clear underneath this one.
    let plugins: Arc<Mutex<Option<PluginManager>>> = Arc::new(Mutex::new(Some(
        PluginManager::new_with_signing_policy(
            tmp.path(),
            kasirmu_plugin::SigningPolicy::AllowUnsignedDevMode,
        )
        .unwrap(),
    )));
    let loaded_hash = plugins
        .lock()
        .await
        .as_ref()
        .expect("a plugin dir loads")
        .content_hash();

    let refused = Arc::new(AtomicU64::new(0));
    let watcher = start_plugin_watcher(refused.clone(), tmp.path().to_path_buf())
        .expect("watcher starts on an existing plugins directory");

    // Change the existing script and drop in a brand-new plugin — the exact
    // two shapes the old watcher turned into in-process execution.
    std::fs::write(
        tmp.path().join("test-plugin/main.lua"),
        "oz.apply_discount(\"cart\", 99)\n",
    )
    .unwrap();
    let extra = tmp.path().join("evil-plugin");
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(
        extra.join("plugin.toml"),
        r#"[plugin]
name = "evil-plugin"
version = "1.0.0"

[permissions]
required_permissions = ["cart:read"]
"#,
    )
    .unwrap();

    // The new plugin must also be approved, or the non-vacuity re-load below
    // would fail on the grant gate rather than on the change this test is
    // about. Granting it here keeps that re-load a measure of "the set changed",
    // which is what the assertion needs.
    std::fs::write(
        tmp.path().join("plugin-grants.json"),
        r#"{"schema_version":1,"grants":{"test-plugin":["cart:read","cart:write"],"evil-plugin":["cart:read"]}}"#,
    )
    .unwrap();

    // notify delivers asynchronously: wait for the refusal to be recorded.
    let mut observed = 0u64;
    for _ in 0..100 {
        observed = refused.load(Ordering::SeqCst);
        if observed > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        observed > 0,
        "the watcher must observe the change and record a refusal"
    );
    drop(watcher); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Non-vacuity: the on-disk set really did change, so a hot-swap would have
    // been observable. Without this the assertions below would also pass if the
    // edits had simply failed to land.
    let changed_hash = PluginManager::new_with_signing_policy(
        tmp.path(),
        kasirmu_plugin::SigningPolicy::AllowUnsignedDevMode,
    )
    .expect("the changed set is still loadable")
    .content_hash();
    assert_ne!(
        changed_hash, loaded_hash,
        "the edited plugin set must hash differently, or this test proves nothing"
    );

    // The live manager is untouched — same hash, same set, same behaviour.
    let guard = plugins.lock().await;
    let mgr = guard
        .as_ref()
        .expect("a refused change must not clear the live runtime");
    assert_eq!(
        mgr.content_hash(),
        loaded_hash,
        "a refused change must not alter the loaded plugin set"
    );
    let d = mgr.drain_pending_discounts();
    assert_eq!(d.len(), 1, "the old set is still the live one");
    assert_eq!(
        d[0].percent, 10,
        "the OLD script must still be live: a hot-swap would have produced 99"
    );
}

/// Nothing in the shell rebuilds the manager from disk after startup: the only
/// remaining call site is the startup load. A restart is the explicit operator
/// action that picks up a changed set.
#[test]
fn plugin_manager_is_only_built_at_startup() {
    let src = include_str!("state.rs");
    assert_eq!(
        src.matches("PluginManager::load_or_degraded").count(),
        1,
        "only the startup load may build a manager; a second call site means an automatic reload path is back"
    );
}

/// `AppState::new` decides whether to run `PRAGMA journal_mode=WAL` from the
/// raw SQLite file header, so the byte offsets the helper reads have to be
/// right. Getting them wrong is silent in both directions: a false negative
/// makes every launch pay a write-like pragma it does not need, and a false
/// positive would leave a new store without WAL at all.
///
/// Both real cases are cross-checked against SQLite's own answer rather than
/// against a hard-coded expectation, so this fails when the offsets drift and
/// not when SQLite changes how it spells a mode.
#[test]
fn sqlite_header_uses_wal_matches_sqlites_own_answer() {
    let dir = kasirmu_test_support::tempdir();

    // (1) A database explicitly switched to WAL.
    let wal_path = dir.path().join("wal.db");
    {
        let conn = Connection::open(&wal_path).expect("open wal db");
        conn.pragma_update(None, "journal_mode", "WAL")
            .expect("enable wal");
        conn.execute_batch("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (1);")
            .expect("seed wal db");
    }
    let reported: String = Connection::open(&wal_path)
        .expect("reopen wal db")
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .expect("read journal_mode");
    assert_eq!(
        reported, "wal",
        "precondition: this database really is in WAL mode"
    );
    assert!(
        sqlite_header_uses_wal(&wal_path),
        "a WAL database must be recognised from its header"
    );

    // (2) A database left on the default rollback journal.
    let rollback_path = dir.path().join("rollback.db");
    {
        let conn = Connection::open(&rollback_path).expect("open rollback db");
        conn.execute_batch("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (1);")
            .expect("seed rollback db");
    }
    let reported: String = Connection::open(&rollback_path)
        .expect("reopen rollback db")
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .expect("read journal_mode");
    assert_eq!(
        reported, "delete",
        "precondition: this database is not in WAL mode"
    );
    assert!(
        !sqlite_header_uses_wal(&rollback_path),
        "a rollback-journal database must not be reported as WAL"
    );

    // (3) Anything that is not a readable SQLite header must answer "not WAL"
    //     so the caller falls through to the pragma and lets SQLite report the
    //     real problem, instead of the startup path failing on a header read.
    assert!(
        !sqlite_header_uses_wal(&dir.path().join("missing.db")),
        "a missing file is not WAL"
    );
    let junk = dir.path().join("junk.db");
    std::fs::write(&junk, b"not a database at all").expect("write junk");
    assert!(
        !sqlite_header_uses_wal(&junk),
        "a non-SQLite file is not WAL"
    );
}

/// The SQLCipher retirement must stay recorded in the module header, and it
/// must not be read as pending work: the module is the one a reader opens to
/// ask "is the local DB encrypted". This pins that the header names the
/// retired plan, the ADR that already carries the correction, and the real
/// residual exposure (a plaintext snapshot), so the dangerous half cannot be
/// silently dropped while the plan name survives.
#[test]
fn state_header_records_that_sqlcipher_is_retired_not_pending() {
    let header = include_str!("state.rs");
    assert!(
        header.contains("SQLCipher: RETIRED 2026-10-04"),
        "the header must date the retirement, not leave 'next: SQLCipher' implying live work"
    );
    assert!(
        header.contains("docs/archived/sqlcipher-migration-plan.md"),
        "the retired plan must be named so the reader can check its status itself"
    );
    assert!(
        header.contains("PLAINTEXT") && header.contains("Store::backup"),
        "the residual exposure (a plaintext .db / .backup.db snapshot) must stay stated"
    );
    assert!(
        !header.contains("next: SQLCipher"),
        "the marker must no longer advertise SQLCipher as next work"
    );
}

#[test]
fn shm_path_appends_to_full_file_name() {
    assert_eq!(
        shm_path_for(Path::new("/data/store.db")),
        Path::new("/data/store.db-shm")
    );
    // Non-UTF-8 names (legal on Linux) must keep every byte: collapsing
    // to a bare "-shm" would delete an unrelated file on retry.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let raw = std::ffi::OsStr::from_bytes(b"bad-\xff.db");
        let path = Path::new("/data").join(raw);
        let shm = shm_path_for(&path);
        assert_eq!(
            shm.file_name().unwrap().as_bytes(),
            b"bad-\xff.db-shm".as_slice()
        );
    }
}

#[test]
fn open_store_connection_creates_wal_db_with_foreign_keys() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("store.db");
    {
        let conn = open_store_connection(&path).expect("fresh open");
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1, "foreign_keys must be ON");
        conn.execute_batch("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (7);")
            .unwrap();
    }
    assert!(sqlite_header_uses_wal(&path), "fresh db must be WAL");
    let conn = open_store_connection(&path).expect("reopen");
    let x: i64 = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(x, 7);
}

#[test]
fn open_store_connection_refuses_non_database_file() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("junk.db");
    std::fs::write(&path, b"not a database at all, plain text padding....").unwrap();
    let err = open_store_connection(&path).expect_err("junk must refuse");
    assert!(matches!(err, AppError::Internal(_)), "got {err:?}");
}

#[test]
fn seed_primary_store_seeds_promotes_and_respects_existing_primary() {
    // Empty table: default seeded as primary.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute("DELETE FROM locations", []).unwrap();
    seed_primary_store(&mut conn).unwrap();
    let primary: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(primary, "default");

    // Migration-seeded default (is_primary = 0) is promoted.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    seed_primary_store(&mut conn).unwrap();
    let flag: i64 = conn
        .query_row(
            "SELECT is_primary FROM locations WHERE id = 'default'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(flag, 1);

    // Another store already primary: default must not steal it
    // (unique partial index allows exactly one).
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "UPDATE locations SET is_primary = 0;
         INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 1, 'x', 'x');",
    )
    .unwrap();
    seed_primary_store(&mut conn).unwrap();
    let primary: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(primary, "store-b");
}

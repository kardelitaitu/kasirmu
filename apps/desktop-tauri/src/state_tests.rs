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

#[test]
fn for_test_creates_valid_state() {
    let state = AppState::for_test();
    assert_eq!(state.db_path.to_str(), Some(":memory:"));
    assert!(state.app.is_none());
    assert!(state.plugin_watcher.is_none());
    assert!(
        !state.plugin_watcher_failed,
        "no watcher was attempted in the test state, so none failed"
    );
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
    let (watcher, watcher_failed) = start_plugin_watcher(refused.clone(), tmp.path().to_path_buf());
    assert!(!watcher_failed, "a started watcher must not report failure");
    let watcher = watcher.expect("watcher starts on an existing plugins directory");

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

    // Migration-seeded default (is_primary = 0) is promoted. (fresh_db
    // ships no locations row, so seed the placeholder explicitly --
    // an UPDATE over the empty table would silently test the insert.)
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('default', 'Main Store', '', '', 'USD', 'UTC', 0, '2026-01-01', '2026-01-01')",
        [],
    )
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

#[test]
fn seed_primary_store_promotes_sole_location_when_no_primary_and_no_default() {
    // Locations exist but none is primary and there is no 'default' row
    // to promote (placeholder deleted while secondary, restored/cloud
    // copy with every flag forced to 0, ...). Seeding must still leave
    // exactly one primary: booting with none makes
    // get_primary_location() return None for the life of the process.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "DELETE FROM locations;
         INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    seed_primary_store(&mut conn).unwrap();
    let primary: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .expect("exactly one primary must exist after seeding");
    assert_eq!(primary, "store-b");
}

#[test]
fn seed_primary_store_prefers_merchant_location_over_placeholder() {
    // Zero primaries with the untouched install placeholder beside a
    // merchant location: promoting the placeholder boots into an empty
    // store that owns no workspaces (the 2026-12-14 incident the repair
    // migration exists for). The merchant location must win.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "DELETE FROM locations;
         INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('default', 'Main Store', '', '', 'USD', 'UTC', 0, '2026-01-01', '2026-01-01'),
                ('merchant', 'Merchant', '', '', 'USD', 'UTC', 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    seed_primary_store(&mut conn).unwrap();
    let primary: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .expect("exactly one primary must exist after seeding");
    assert_eq!(primary, "merchant");
}

#[test]
fn seed_primary_store_ambiguous_zero_primary_picks_workspace_owner() {
    // Several non-default locations, none primary: the repair choice is
    // the location that owns workspaces (same ordering as the
    // 20261214 repair migration), not merely the oldest row, so the
    // boot fallback lands on a store that can mint a session.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "DELETE FROM locations;
         INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-old', 'Old', '', '', 'USD', 'UTC', 0, '2026-01-01', '2026-01-01'),
                ('store-live', 'Live', '', '', 'USD', 'UTC', 0, '2026-02-01', '2026-02-01');
         INSERT INTO workspace_instances (id, type_key, location_id, name)
         VALUES ('ws-live', 'store-pos', 'store-live', 'Live POS');",
    )
    .unwrap();
    seed_primary_store(&mut conn).unwrap();
    let primary: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .expect("exactly one primary must exist after seeding");
    assert_eq!(primary, "store-live");
}

// ── Session lifecycle: logout / PIN rotation / prune / poison ──────

fn ctx_for(user: &str, expires_at: Option<i64>) -> SessionContext {
    SessionContext::new(
        user.into(),
        "role-1".into(),
        "term-1".into(),
        "store-1".into(),
        "instance-1".into(),
        "pos".into(),
        expires_at,
        0,
    )
}

fn insert_session(state: &AppState, token: &str, ctx: SessionContext) {
    state
        .session_store
        .write()
        .unwrap()
        .insert(token.into(), ctx);
}

#[test]
fn invalidate_user_sessions_except_keeps_caller_and_other_users() {
    let state = AppState::for_test();
    insert_session(&state, "keep", ctx_for("u1", None));
    insert_session(&state, "stale-1", ctx_for("u1", None));
    insert_session(&state, "stale-2", ctx_for("u1", None));
    insert_session(&state, "other-user", ctx_for("u2", None));

    assert_eq!(state.invalidate_user_sessions_except("u1", "keep"), 2);
    assert!(state.resolve_session("keep").is_ok());
    assert!(matches!(
        state.resolve_session("stale-1"),
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        state.resolve_session("stale-2"),
        Err(AppError::InvalidSession)
    ));
    assert!(state.resolve_session("other-user").is_ok());
    // Idempotent: a repeat sweep removes nothing.
    assert_eq!(state.invalidate_user_sessions_except("u1", "keep"), 0);
}

#[test]
fn invalidate_user_sessions_except_empty_keep_removes_all_for_user() {
    let state = AppState::for_test();
    insert_session(&state, "a", ctx_for("u1", None));
    insert_session(&state, "b", ctx_for("u1", None));
    insert_session(&state, "c", ctx_for("u2", None));
    // An empty keep-token must not accidentally preserve a session whose
    // token happens to be empty, nor spare the target user at all.
    insert_session(&state, "", ctx_for("u1", None));

    assert_eq!(state.invalidate_user_sessions_except("u1", ""), 3);
    assert!(state.resolve_session("c").is_ok());
    assert_eq!(state.session_store.read().unwrap().len(), 1);
}

#[test]
fn prune_expired_sessions_removes_only_expired() {
    let state = AppState::for_test();
    insert_session(&state, "expired-1", ctx_for("u1", Some(1)));
    insert_session(&state, "expired-2", ctx_for("u2", Some(2)));
    insert_session(&state, "live", ctx_for("u1", Some(i64::MAX)));
    insert_session(&state, "no-expiry", ctx_for("u1", None));

    assert_eq!(state.prune_expired_sessions(), 2);
    assert!(state.resolve_session("live").is_ok());
    assert!(state.resolve_session("no-expiry").is_ok());
    assert_eq!(state.prune_expired_sessions(), 0, "second sweep is a no-op");
}

fn poison_session_store(state: &AppState) {
    let store = state.session_store.clone();
    let handle = std::thread::spawn(move || {
        let _guard = store.write().unwrap();
        panic!("deliberate poison for state test");
    });
    assert!(handle.join().is_err(), "poisoning thread must panic");
    assert!(state.session_store.read().is_err(), "lock is poisoned");
}

#[test]
fn poisoned_session_store_resolve_fails_closed_removal_recovers() {
    let state = AppState::for_test();
    insert_session(&state, "tok-a", ctx_for("u1", None));
    insert_session(&state, "tok-b", ctx_for("u1", None));
    insert_session(&state, "expired", ctx_for("u2", Some(1)));
    poison_session_store(&state);

    // Resolution must NOT recover: no door hands out a session from a
    // poisoned store.
    assert!(matches!(
        state.resolve_session("tok-a"),
        Err(AppError::Internal(_))
    ));
    assert!(matches!(
        state.resolve_scope("tok-a"),
        Err(AppError::Internal(_))
    ));

    // Removal MUST recover: returning 0/false on poison left old-PIN
    // sessions live after rotation and broke invalidate-then-mint,
    // silently. Removal cannot grant access, so draining proceeds.
    assert_eq!(state.prune_expired_sessions(), 1);
    assert_eq!(state.invalidate_user_sessions_except("u1", "tok-b"), 1);
    assert_eq!(state.invalidate_user_sessions_except("u1", ""), 1);

    // Recovery does not clear the poison: resolution stays closed.
    assert!(matches!(
        state.resolve_session("tok-b"),
        Err(AppError::Internal(_))
    ));
}

#[test]
fn for_test_state_has_no_implicit_session_or_identity() {
    let state = AppState::for_test();
    assert!(
        state.session_store.read().unwrap().is_empty(),
        "no implicit admin/workspace session"
    );
    assert_eq!(state.session_ttl_seconds, 86400);
    assert!(
        state.terminal_id.blocking_lock().is_none(),
        "no implicit terminal identity"
    );
    assert!(!state.picker_ticket_secret.is_empty());
    assert!(matches!(
        state.resolve_session("admin"),
        Err(AppError::InvalidSession)
    ));
}

// ── resolve_scope restaurant-POS routing ───────────────────────────

fn scoped_state(bound: Option<Option<&str>>) -> AppState {
    let conn = kasirmu_core::migrations::fresh_db();
    if let Some(bound) = bound {
        // Plant the row exactly as a legacy/corrupt global DB could hold
        // it, including bindings the FK would reject today.
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, bound_location_id)
             VALUES ('resto-1', 'Resto', 'dev-1', ?1)",
            rusqlite::params![bound],
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    insert_session(
        &state,
        "tok",
        SessionContext::new_with_restaurant_pos(
            "u1".into(),
            "role-1".into(),
            "term-1".into(),
            "session-store".into(),
            "instance-1".into(),
            "kds".into(),
            None,
            0,
            Some("resto-1".into()),
        ),
    );
    // Probe table exists ONLY in the session store: its presence in the
    // resolved connection proves fallback, its absence proves routing
    // to the bound store.
    let session_conn = state.db_manager.open_store("session-store").unwrap();
    session_conn
        .lock()
        .unwrap()
        .execute_batch("CREATE TABLE scope_probe (value TEXT NOT NULL);")
        .unwrap();
    state
}

fn resolved_has_probe(state: &AppState) -> bool {
    let (_, conn) = state.resolve_scope("tok").unwrap();
    let guard = conn.lock().unwrap();
    let count: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'scope_probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    count > 0
}

#[test]
fn resolve_scope_routes_to_bound_store() {
    let state = scoped_state(Some(Some("default")));
    assert!(
        !resolved_has_probe(&state),
        "bound store ('default') must win over session.store_id"
    );
}

#[test]
fn resolve_scope_falls_back_when_terminal_missing_or_unbound() {
    for bound in [None, Some(None)] {
        let state = scoped_state(bound);
        assert!(
            resolved_has_probe(&state),
            "missing/unbound terminal (bound={bound:?}) falls back to session store"
        );
    }
}

#[test]
fn resolve_scope_falls_back_when_binding_is_empty() {
    // A legacy row with an empty/blank binding is "no binding", exactly
    // like NULL: it must not reach open_store("") and hard-fail a till
    // whose session store is perfectly usable.
    for bound in ["", "   "] {
        let state = scoped_state(Some(Some(bound)));
        assert!(
            resolved_has_probe(&state),
            "blank binding {bound:?} falls back to session store"
        );
    }
}

#[test]
fn resolve_scope_trims_a_padded_binding_to_the_bound_store() {
    // A legacy row whose binding carries padding names the bound store
    // with stray whitespace, not a distinct store: routing must reach
    // 'default', not hand the padded string to open_store, whose
    // safe-id gate rejects it and hard-fails every scoped command.
    let state = scoped_state(Some(Some(" default ")));
    assert!(
        !resolved_has_probe(&state),
        "padded binding routes to the bound store, trimmed"
    );
}

#[test]
fn resolve_scope_falls_back_when_binding_is_not_a_safe_store_id() {
    // A corrupt binding that can never name a store database (path
    // traversal, separators, embedded spaces) is "no usable binding",
    // exactly like NULL/blank: fall back to the session store instead
    // of surfacing open_store's safe-id refusal as a hard Internal
    // error on every scoped command.
    for bound in ["../evil", "a/b", "store id", ".."] {
        let state = scoped_state(Some(Some(bound)));
        assert!(
            resolved_has_probe(&state),
            "unsafe binding {bound:?} falls back to session store"
        );
    }
}

#[test]
fn resolve_scope_falls_back_when_global_db_busy() {
    let state = scoped_state(Some(Some("default")));
    let guard = state.db.blocking_lock();
    assert!(
        resolved_has_probe(&state),
        "busy global DB degrades to session store, never panics"
    );
    drop(guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(
        !resolved_has_probe(&state),
        "once the DB frees up, bound routing resumes"
    );
}

#[test]
fn resolve_scope_refuses_when_bound_store_db_is_unreadable() {
    // The fallback covers a missing/unusable BINDING, not a bound
    // store that fails to open: once routing has selected the bound
    // store, an unreadable database there must refuse the command,
    // never silently reroute its writes to the session store.
    let state = scoped_state(Some(Some("default")));
    let bound_path = state.db_manager.store_db_path("default");
    assert!(
        !bound_path.exists(),
        "bound store must not be opened before the probe is planted"
    );
    std::fs::write(&bound_path, b"not a sqlite database".repeat(64)).unwrap();
    assert!(
        matches!(state.resolve_scope("tok"), Err(AppError::Internal(_))),
        "unreadable bound store refuses instead of falling back"
    );
    assert!(
        matches!(state.resolve_store("tok"), Err(AppError::Internal(_))),
        "the refusal is stable, not a one-shot that then reroutes"
    );
}

#[test]
fn resolve_scope_refuses_unsafe_session_store_id() {
    // With no restaurant binding in play, the session's own store is
    // the selected store: a blank or unsafe id (corrupt/legacy mint)
    // must refuse, never fall back to some default store whose data
    // the session was not scoped to.
    for store_id in ["", "   ", "../evil", "store id"] {
        let state = AppState::for_test();
        let mut ctx = ctx_for("u1", None);
        ctx.store_id = store_id.into();
        insert_session(&state, "tok", ctx);
        assert!(
            matches!(state.resolve_scope("tok"), Err(AppError::Internal(_))),
            "unsafe session store_id {store_id:?} must refuse"
        );
    }
}

#[test]
fn resolve_scope_rejects_unknown_and_expired_tokens() {
    let state = AppState::for_test();
    insert_session(&state, "expired", ctx_for("u1", Some(1)));
    assert!(matches!(
        state.resolve_scope("nope"),
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        state.resolve_scope("expired"),
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        state.resolve_store("nope"),
        Err(AppError::InvalidSession)
    ));
}

#[test]
fn plugin_watcher_on_missing_dir_is_none_not_panic() {
    let refused = Arc::new(AtomicU64::new(0));
    let missing = Path::new("/nonexistent-kasirmu-state-test/plugins");
    let (watcher, watcher_failed) = start_plugin_watcher(refused.clone(), missing.to_path_buf());
    assert!(watcher.is_none());
    // A watcher that failed to start must be distinguishable from a
    // healthy watcher with no refusals and from no plugins directory
    // at all: with a dead watcher a plugin change goes unobserved,
    // so neither the refusal counter nor the absent watcher
    // alone may be the only signal.
    assert!(
        watcher_failed,
        "watcher-start failure must surface, not read as healthy"
    );
    assert_eq!(
        refused.load(Ordering::SeqCst),
        0,
        "a failed start is not a refused change and must not count as one"
    );
}

#[test]
fn plugin_watcher_on_existing_dir_starts_and_reports_not_failed() {
    let tmp = kasirmu_test_support::tempdir();
    let refused = Arc::new(AtomicU64::new(0));
    let (watcher, watcher_failed) = start_plugin_watcher(refused, tmp.path().to_path_buf());
    assert!(watcher.is_some());
    assert!(!watcher_failed);
}

#[test]
fn plugin_watcher_at_boot_creates_absent_dir_and_refuses_later_drop() {
    // Fresh install: no plugins/ at boot, so the manager loads the
    // healthy empty set. If the operator (or anything else) creates
    // the directory and drops a plugin in mid-session, that change
    // must be observed and refused like a change to a directory that
    // existed at boot — otherwise the first plugin install is the
    // one change that goes entirely uncounted, with no signal that
    // a restart is what loads it. Nothing may load mid-session
    // either way; this pins the visibility half of the contract.
    let tmp = kasirmu_test_support::tempdir();
    let plugins_dir = tmp.path().join("plugins");
    assert!(!plugins_dir.exists());
    let refused = Arc::new(AtomicU64::new(0));
    let (watcher, watcher_failed) =
        start_plugin_watcher_at_boot(refused.clone(), Some(&plugins_dir));
    assert!(
        !watcher_failed,
        "an absent plugins dir at boot is not a watcher failure"
    );
    let watcher = watcher.expect("boot must watch the plugins dir it will load from");
    assert!(plugins_dir.is_dir(), "boot creates the plugins dir");

    std::fs::write(
        plugins_dir.join("dropped.lua"),
        "oz.apply_discount(\"cart\", 99)\n",
    )
    .unwrap();
    let mut observed = 0u64;
    for _ in 0..100 {
        observed = refused.load(Ordering::SeqCst);
        if observed > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        observed > 0,
        "a plugin dropped into a dir created after boot must be refused, not unobserved"
    );
    drop(watcher); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

#[test]
fn plugin_watcher_at_boot_file_in_place_of_dir_surfaces_failure() {
    // A regular file where plugins/ belongs can never be watched as
    // a plugin set, and a plugin dropped "into" it later is
    // impossible: that is a failed watcher, not the healthy
    // no-plugins state, and it is not a refused change either.
    let tmp = kasirmu_test_support::tempdir();
    let plugins_dir = tmp.path().join("plugins");
    std::fs::write(&plugins_dir, b"not a directory").unwrap();
    let refused = Arc::new(AtomicU64::new(0));
    let (watcher, watcher_failed) =
        start_plugin_watcher_at_boot(refused.clone(), Some(&plugins_dir));
    assert!(watcher.is_none());
    assert!(
        watcher_failed,
        "an unwatchable plugins path must surface as watcher failure"
    );
    assert_eq!(refused.load(Ordering::SeqCst), 0);
}

#[test]
fn plugin_watcher_at_boot_refused_root_watches_nothing_and_did_not_fail() {
    // None is the refused-root case: the degraded manager already
    // carries the refusal, so no watcher was attempted and none
    // failed — the same distinction the field doc records.
    let refused = Arc::new(AtomicU64::new(0));
    let (watcher, watcher_failed) = start_plugin_watcher_at_boot(refused, None);
    assert!(watcher.is_none());
    assert!(!watcher_failed);
}

#[test]
fn plugin_watch_errors_and_reads_are_not_refused_changes() {
    use notify::event::{
        AccessKind, AccessMode, CreateKind, DataChange, EventKind, ModifyKind, RemoveKind,
    };

    let refused = AtomicU64::new(0);
    let dir = Path::new("/plugins");

    // A watcher error (queue overflow, vanished directory) is not a
    // plugin change that was refused: counting it as one claims the
    // change was seen and held back when it may never have been seen.
    record_plugin_watch_event(
        &refused,
        dir,
        Err(notify::Error::generic("watch queue overflow")),
    );
    assert_eq!(
        refused.load(Ordering::SeqCst),
        0,
        "watcher error must not count as a refused plugin change"
    );

    // Reading a plugin file mutates nothing; platforms that report
    // access events must not trip the refusal counter (or its error
    // log) for a plain read.
    for kind in [
        EventKind::Access(AccessKind::Open(AccessMode::Read)),
        EventKind::Access(AccessKind::Close(AccessMode::Read)),
    ] {
        record_plugin_watch_event(&refused, dir, Ok(notify::Event::new(kind)));
    }
    assert_eq!(
        refused.load(Ordering::SeqCst),
        0,
        "non-mutating access must not count as a refused plugin change"
    );

    // Anything that may have changed the set still counts, including
    // the unknown/imprecise kind: an unclassifiable delivery fails
    // loud rather than passing as no change.
    for kind in [
        EventKind::Create(CreateKind::File),
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        EventKind::Remove(RemoveKind::File),
        EventKind::Any,
    ] {
        record_plugin_watch_event(&refused, dir, Ok(notify::Event::new(kind)));
    }
    assert_eq!(refused.load(Ordering::SeqCst), 4);
}

#[test]
fn seed_primary_store_errors_without_locations_table() {
    let mut conn = Connection::open_in_memory().unwrap();
    assert!(
        seed_primary_store(&mut conn).is_err(),
        "persistence failure must surface, not seed silently"
    );
}

// ── Extracted pure inners ──────────────────────────────────────────

#[test]
fn parse_session_ttl_defaults_closed_and_clamps_absurd() {
    assert_eq!(parse_session_ttl_seconds(None), 86_400, "missing = 24h");
    assert_eq!(parse_session_ttl_seconds(Some("")), 86_400);
    assert_eq!(parse_session_ttl_seconds(Some("not-a-number")), 86_400);
    assert_eq!(parse_session_ttl_seconds(Some("3600")), 3600);
    assert_eq!(parse_session_ttl_seconds(Some(" 3600 ")), 3600);
    // No value disables expiry: 0 and negatives alike fall back to
    // 24h instead of silently making every session immortal.
    assert_eq!(parse_session_ttl_seconds(Some("0")), 86_400);
    assert_eq!(parse_session_ttl_seconds(Some("-5")), 86_400);
    assert_eq!(
        parse_session_ttl_seconds(Some("-9223372036854775808")),
        86_400
    );
    // Absurd values clamp instead of overflowing `now + ttl` at mint.
    assert_eq!(
        parse_session_ttl_seconds(Some("9223372036854775807")),
        MAX_SESSION_TTL_SECONDS
    );
    assert_eq!(
        parse_session_ttl_seconds(Some("999999999")),
        MAX_SESSION_TTL_SECONDS
    );
}

#[test]
fn resolve_session_locked_honours_refreshed_live_entry() {
    // The refresh race: fast path saw an expired entry, another thread
    // replaced it with a live one before the write lock. The locked
    // decision must return the live session, not reject it.
    let mut store: HashMap<String, SessionContext> = HashMap::new();
    store.insert("tok".into(), ctx_for("u1", None));
    let resolved = resolve_session_locked(&mut store, "tok").unwrap();
    assert_eq!(resolved.user_id, "u1");
    assert!(store.contains_key("tok"), "live entry must not be removed");

    store.insert("old".into(), ctx_for("u1", Some(1)));
    assert!(matches!(
        resolve_session_locked(&mut store, "old"),
        Err(AppError::InvalidSession)
    ));
    assert!(!store.contains_key("old"), "expired entry is removed");

    assert!(matches!(
        resolve_session_locked(&mut store, "missing"),
        Err(AppError::InvalidSession)
    ));
}

#[test]
fn reconcile_default_tenant_subscription_copies_newest_only_when_missing() {
    // No rows at all: no-op, nothing invented.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    assert!(!reconcile_default_tenant_subscription(&conn).unwrap());
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM tenant_subscription", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);

    // Server-assigned rows only: newest wins, copied to 'default'.
    conn.execute_batch(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, updated_at)
         VALUES ('tenant-old', 'free', 'active', 1, 1, '[]', 'sig-old', '2026-01-01T00:00:00Z');
         INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, updated_at)
         VALUES ('tenant-new', 'pro', 'active', 5, 5, '[]', 'sig-new', '2026-02-01T00:00:00Z');",
    )
    .unwrap();
    assert!(reconcile_default_tenant_subscription(&conn).unwrap());
    let tier: String = conn
        .query_row(
            "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tier, "pro");

    // 'default' now exists: never overwritten by a later reconcile.
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = 'bundle' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    assert!(!reconcile_default_tenant_subscription(&conn).unwrap());
    let tier: String = conn
        .query_row(
            "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tier, "bundle");
}

#[test]
fn reconcile_default_tenant_subscription_surfaces_db_errors() {
    let conn = Connection::open_in_memory().unwrap();
    assert!(
        reconcile_default_tenant_subscription(&conn).is_err(),
        "missing table must error so boot can log it, not fail silently"
    );
}

#[test]
fn reconcile_default_tenant_subscription_does_not_copy_the_cleartext_api_key() {
    // The live licence key is sealed into the `license.api_key` settings
    // row and nowhere else; `tenant_subscription` carries quota facts
    // only, and activation deliberately leaves its `api_key` column at
    // the empty default rather than writing a second, cleartext copy
    // for no reader. A legacy server-keyed row may still carry that
    // cleartext key, so the boot reconcile must not propagate it into
    // the freshly copied 'default' row -- while the signed entitlement
    // material quota readers verify (signature + signed_payload) must
    // still come across.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
         VALUES ('tenant-server', 'pro', 'active', 5, 5, '[]', 'sig-server', 'payload-server', 'legacy-cleartext-key', '2026-02-01T00:00:00Z')",
        [],
    )
    .unwrap();
    assert!(reconcile_default_tenant_subscription(&conn).unwrap());
    let (tier, signature, signed_payload, api_key): (String, String, String, String) = conn
        .query_row(
            "SELECT tier_key, signature, signed_payload, api_key \
             FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(tier, "pro");
    assert_eq!(signature, "sig-server");
    assert_eq!(signed_payload, "payload-server");
    assert!(
        api_key.is_empty(),
        "reconcile must not duplicate the cleartext api_key into 'default'"
    );
}

#[test]
fn retry_bounded_stops_at_first_success_and_at_the_bound() {
    let mut calls = 0;
    let got = retry_bounded(5, Duration::from_millis(0), || {
        calls += 1;
        (calls >= 3).then_some("acquired")
    });
    assert_eq!(got, Some("acquired"));
    assert_eq!(calls, 3, "no polling after success");

    let mut calls = 0;
    let got: Option<()> = retry_bounded(4, Duration::from_millis(0), || {
        calls += 1;
        None
    });
    assert_eq!(got, None);
    assert_eq!(calls, 4, "exactly the bound, never unbounded");

    let got: Option<()> = retry_bounded(0, Duration::from_millis(0), || Some(()));
    assert_eq!(got, None, "zero retries attempts nothing");
}

#[test]
fn store_db_dir_absolute_db_path_uses_its_directory() {
    // The normal shape: resolve_db_path joins kasir.db onto the
    // absolute app data dir, and store-<id>.sqlite files live beside it.
    let dir = std::env::temp_dir().join("kasirmu-store-db-dir");
    assert!(dir.is_absolute());
    assert_eq!(store_db_dir(&dir.join("kasir.db")).unwrap(), dir);
}

#[test]
fn store_db_dir_relative_db_path_is_refused() {
    // A relative parent would make StoreDatabaseManager create and
    // read store-<id>.sqlite relative to the launch directory, where
    // a planted file would be opened as that store's data and a
    // different launch directory would split the store across files.
    // Bare "kasir.db" has parent "", "./kasir.db" has parent "." --
    // both are the same hazard as an explicit "." fallback.
    for db_path in [
        "kasir.db",
        "./kasir.db",
        "data/kasir.db",
        "../kasir.db",
        ":memory:",
    ] {
        assert!(
            store_db_dir(Path::new(db_path)).is_err(),
            "relative db path {db_path:?} must not yield a store db dir"
        );
    }
}

#[test]
fn store_db_dir_parentless_db_path_is_refused() {
    // No parent at all used to fall back to ".", placing store
    // databases in the launch directory. Refuse instead.
    for db_path in ["", "/"] {
        assert!(
            store_db_dir(Path::new(db_path)).is_err(),
            "parentless db path {db_path:?} must not yield a store db dir"
        );
    }
}

#[test]
fn startup_device_id_blank_computername_does_not_shadow_hostname() {
    // A present-but-blank COMPUTERNAME (an environment exporting it
    // empty) used to win over HOSTNAME, so the startup terminal
    // lookup never ran and a bound terminal stayed unpinned.
    assert_eq!(
        startup_device_id(Some(String::default()), Some("pos-host".into())),
        Some("pos-host".to_string())
    );
    // Whitespace-only is blank too, and padding on the winning name
    // is trimmed so the exact-match terminal row is found.
    assert_eq!(
        startup_device_id(Some("   ".into()), Some("  pos-host\n".into())),
        Some("pos-host".to_string())
    );
    // A control-carrying name is garbled material, not an identity:
    // it falls through instead of missing every terminal row.
    assert_eq!(
        startup_device_id(Some("pos\u{7}host".into()), Some("pos-host".into())),
        Some("pos-host".to_string())
    );
    // COMPUTERNAME still wins when it actually names a machine.
    assert_eq!(
        startup_device_id(Some("  pos-computer ".into()), Some("pos-host".into())),
        Some("pos-computer".to_string())
    );
    // Neither name naming a machine is no id, never a shared blank one.
    assert_eq!(startup_device_id(None, None), None);
    assert_eq!(
        startup_device_id(Some("  ".into()), Some("\u{7}".into())),
        None
    );
}

#[test]
fn media_cache_dir_missing_handle_is_none() {
    assert_eq!(
        resolve_media_cache_dir::<&str>(None),
        None,
        "no AppHandle must inject no media root"
    );
}

#[test]
fn media_cache_dir_resolution_failure_is_none() {
    assert_eq!(
        resolve_media_cache_dir::<&str>(Some(Err("no cache dir"))),
        None,
        "a failed app_cache_dir() must inject no media root"
    );
}

#[test]
fn media_cache_dir_relative_path_is_refused() {
    // A relative root would make bridge media doors read, write and
    // evict under the launch CWD instead of the app cache.
    for dir in [".", "", "images", "../cache"] {
        assert_eq!(
            resolve_media_cache_dir::<&str>(Some(Ok(PathBuf::from(dir)))),
            None,
            "relative media cache dir {dir:?} must be refused"
        );
    }
}

#[test]
fn media_cache_dir_absolute_path_is_kept() {
    let dir = std::env::temp_dir().join("kasirmu-media-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_media_cache_dir::<&str>(Some(Ok(dir.clone()))),
        Some(dir)
    );
}

#[test]
fn app_data_dir_relative_path_is_refused() {
    // A relative app data dir would put the live database (and the
    // legacy-DB migration copy) under the launch CWD instead of the
    // per-user app data directory.
    for dir in [".", "", "data", "../data"] {
        let err = resolve_app_data_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative app data dir must be refused");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn app_data_dir_resolution_failure_is_refused() {
    let err = resolve_app_data_dir::<&str>(Err("no data dir"))
        .expect_err("a failed app_data_dir() must be refused");
    assert!(
        err.contains("no data dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn app_data_dir_absolute_path_is_kept() {
    let dir = std::env::temp_dir().join("kasirmu-app-data");
    assert!(dir.is_absolute());
    assert_eq!(resolve_app_data_dir::<&str>(Ok(dir.clone())), Ok(dir));
}

#[test]
fn log_dir_relative_path_is_refused() {
    // A relative log dir would write rolling logs and crash
    // telemetry under the launch CWD, and the diagnostics export
    // would read whatever log-shaped files sit there into the
    // support bundle. Every other app_*_dir resolution in this
    // shell refuses a non-absolute answer; the log dir must too,
    // degrading to stdout/stderr-only logging instead.
    for dir in [".", "", "logs", "../logs"] {
        let err = resolve_log_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative log dir must be refused");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn log_dir_resolution_failure_is_refused() {
    let err = resolve_log_dir::<&str>(Err("no log dir"))
        .expect_err("a failed app_log_dir() must be refused");
    assert!(
        err.contains("no log dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn log_dir_absolute_path_is_kept() {
    let dir = std::env::temp_dir().join("kasirmu-logs");
    assert!(dir.is_absolute());
    assert_eq!(resolve_log_dir::<&str>(Ok(dir.clone())), Ok(dir));
}

#[test]
fn plugins_dir_relative_app_data_is_refused() {
    // Plugins are executable code (Lua/WASM): a relative root would
    // load and watch a plugin set planted under the launch CWD.
    for dir in [".", "", "data", "../data"] {
        let err = resolve_plugins_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative app data dir must load no plugins");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn plugins_dir_resolution_failure_loads_no_plugins() {
    let err = resolve_plugins_dir::<&str>(Err("no data dir"))
        .expect_err("a failed app_data_dir() must load no plugins");
    assert!(
        err.contains("no data dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn plugins_dir_absolute_app_data_joins_plugins() {
    let dir = std::env::temp_dir().join("kasirmu-app-data");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_plugins_dir::<&str>(Ok(dir.clone())),
        Ok(dir.join("plugins"))
    );
}

#[test]
fn plugin_manager_relative_app_data_is_degraded_not_absent() {
    // A refused plugins root must not map to the same "no manager"
    // state as a healthy no-plugin install: bridge checkout/preview
    // doors skip validate_order entirely when the manager is absent,
    // so merchant rules would silently stop applying. The degraded
    // manager fails validate_order closed and keeps the reason.
    let (dir, mgr) = resolve_plugin_manager::<&str>(Ok(PathBuf::from("data")));
    assert_eq!(dir, None, "a refused root must not be watched");
    let load_error = mgr
        .load_error()
        .expect("refused plugin resolution must be operator-visible");
    assert!(
        load_error.contains("not absolute"),
        "degraded reason must name the cause, got: {load_error}"
    );
    let err = mgr
        .validate_order(&[], 0, "IDR")
        .expect_err("validate_order must fail closed when plugin resolution was refused");
    assert!(
        err.to_string().contains("not absolute"),
        "validate_order refusal must carry the reason, got: {err}"
    );
}

#[test]
fn plugin_manager_resolution_failure_is_degraded_not_absent() {
    let (dir, mgr) = resolve_plugin_manager::<&str>(Err("no data dir"));
    assert_eq!(dir, None, "a failed resolution must not be watched");
    assert!(
        mgr.load_error().is_some_and(|e| e.contains("no data dir")),
        "degraded reason must carry the resolution error, got: {:?}",
        mgr.load_error()
    );
    assert!(
        mgr.validate_order(&[], 0, "IDR").is_err(),
        "validate_order must fail closed when plugin resolution failed"
    );
}

#[test]
fn plugin_manager_absolute_missing_dir_is_healthy_no_plugins() {
    // The healthy counterpart: an absolute root with no plugins dir
    // yet is a legitimately empty install, not a refusal — checkout
    // validation passes with no merchant rules to apply.
    let root = kasirmu_test_support::tempdir();
    let (dir, mgr) = resolve_plugin_manager::<&str>(Ok(root.path().to_path_buf()));
    assert_eq!(dir, Some(root.path().join("plugins")));
    assert!(mgr.load_error().is_none(), "missing dir is not a failure");
    assert!(mgr.validate_order(&[], 0, "IDR").unwrap().is_empty());
}
#[test]
fn startup_device_id_trims_prefers_computername_and_refuses_blank_or_control_names() {
    // Padded values name the trimmed terminal they mean.
    assert_eq!(
        startup_device_id(Some("  kiosk-01  ".into()), Some("host-a".into())),
        Some("kiosk-01".into())
    );
    // An exported-but-empty COMPUTERNAME is no id at all and must not shadow HOSTNAME;
    // the same holds for a control-carrying value.
    assert_eq!(
        startup_device_id(Some("   ".into()), Some(" host-b ".into())),
        Some("host-b".into())
    );
    assert_eq!(
        startup_device_id(Some("bad\u{7}".into()), Some("host-c".into())),
        Some("host-c".into())
    );
    assert_eq!(startup_device_id(Some("".into()), Some("".into())), None);
    assert_eq!(startup_device_id(None, None), None);
}

#[test]
fn store_db_dir_requires_an_absolute_parent() {
    let absolute = Path::new("/var/lib/kasirmu/kasir.db");
    assert_eq!(
        store_db_dir(absolute).unwrap(),
        Path::new("/var/lib/kasirmu")
    );
    // Every relative shape is refused before anything is created: a bare file
    // name, a dot-relative path and the in-memory sentinel all name no
    // absolute directory to hold store-<id>.sqlite.
    for db_path in [
        "kasir.db",
        "./kasir.db",
        "data/kasir.db",
        "../kasir.db",
        ":memory:",
    ] {
        assert!(
            store_db_dir(Path::new(db_path)).is_err(),
            "{db_path} must refuse"
        );
    }
}

#[test]
fn retry_bounded_stops_at_the_first_success_and_gives_up_after_the_budget() {
    use std::cell::Cell;
    // Budget exhausted: every attempt fails, exactly `retries` attempts made.
    let attempts = Cell::new(0usize);
    let none: Option<u8> = retry_bounded(3, std::time::Duration::ZERO, || {
        attempts.set(attempts.get() + 1);
        None
    });
    assert_eq!(none, None);
    assert_eq!(attempts.get(), 3);
    // Second attempt wins and the third is never spent.
    let attempts = Cell::new(0usize);
    let value = retry_bounded(5, std::time::Duration::ZERO, || {
        attempts.set(attempts.get() + 1);
        (attempts.get() == 2).then_some(7u8)
    });
    assert_eq!(value, Some(7));
    assert_eq!(attempts.get(), 2);
    // Zero budget never runs the closure.
    let attempts = Cell::new(0usize);
    let none: Option<u8> = retry_bounded(0, std::time::Duration::ZERO, || {
        attempts.set(attempts.get() + 1);
        Some(1)
    });
    assert_eq!(none, None);
    assert_eq!(attempts.get(), 0);
}

#[test]
fn directory_resolvers_refuse_relative_and_failed_resolutions() {
    let absolute = std::path::PathBuf::from("/var/lib/kasirmu");
    // Accepted only when absolute.
    assert_eq!(
        resolve_app_data_dir(Ok::<_, String>(absolute.clone())),
        Ok(absolute.clone())
    );
    assert!(
        resolve_app_data_dir(Ok::<_, String>(std::path::PathBuf::from("relative/data"))).is_err()
    );
    assert!(resolve_app_data_dir(Err::<std::path::PathBuf, _>("no app dir")).is_err());
    assert_eq!(
        resolve_log_dir(Ok::<_, String>(absolute.clone())),
        Ok(absolute.clone())
    );
    assert!(resolve_log_dir(Ok::<_, String>(std::path::PathBuf::from("."))).is_err());
    assert!(resolve_log_dir(Err::<std::path::PathBuf, _>("no log dir")).is_err());
    // The media root is optional: absent, relative or unresolvable all mean
    // "no media root", never a directory relative to the launch CWD.
    assert_eq!(resolve_media_cache_dir::<String>(None), None);
    assert_eq!(
        resolve_media_cache_dir(Some(Ok::<_, String>(absolute.clone()))),
        Some(absolute)
    );
    assert_eq!(
        resolve_media_cache_dir(Some(Ok::<_, String>(std::path::PathBuf::from("cache")))),
        None
    );
    assert_eq!(
        resolve_media_cache_dir(Some(Err::<std::path::PathBuf, _>("boom"))),
        None
    );
}

// ── open_prepared_db (seam, 2026-12-30) ────────────────────────────────
//
// The boot database sequence used to live inside AppState::new, behind a
// tauri::AppHandle no unit test can build. These cases drive it through a
// plain path, which is the whole point of the extraction: the migrations,
// the two boot reconciles, the tenant gate, the primary-store seed and the
// popularity pass are ordinary database work once the handle is out of the
// picture.

#[test]
fn a_fresh_path_is_prepared_into_a_bootable_database() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("data").join("kasir.db");
    assert!(!path.exists(), "the fixture must start empty");

    let conn = open_prepared_db(&path).expect("a fresh path prepares");

    assert!(path.exists(), "the database file must be created: {path:?}");
    let versions: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("migrations ran");
    assert!(versions > 0, "migrations must have been applied");

    let primaries: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM locations WHERE is_primary = 1",
            [],
            |r| r.get(0),
        )
        .expect("locations readable");
    assert_eq!(primaries, 1, "exactly one primary store is seeded");
}

#[test]
fn preparing_the_same_file_twice_changes_nothing() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("kasir.db");

    let (primary, versions) = {
        let conn = open_prepared_db(&path).expect("first prepare");
        (
            conn.query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
                r.get::<_, String>(0)
            })
            .expect("primary id"),
            conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| {
                r.get::<_, i64>(0)
            })
            .expect("version count"),
        )
    };

    let conn = open_prepared_db(&path).expect("second prepare is a no-op");
    let again: String = conn
        .query_row("SELECT id FROM locations WHERE is_primary = 1", [], |r| {
            r.get(0)
        })
        .expect("primary id");
    let versions_again: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("version count");
    assert_eq!(again, primary, "the seeded primary must not churn");
    assert_eq!(versions_again, versions, "migrations must not re-run");
}

#[test]
fn a_foreign_tenant_row_refuses_the_boot_with_its_reason() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("kasir.db");
    {
        let conn = open_prepared_db(&path).expect("first prepare");
        // check_tenant_integrity scans products and users, not locations:
        // those are the two tables a sync/restore mishap has actually
        // planted foreign rows in. A user row is enough to trip it.
        conn.execute(
            "INSERT INTO roles (id, name, description, permissions) \
             VALUES ('role-foreign', 'foreign', '', '[]')",
            [],
        )
        .expect("a user row needs a role to reference");
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id) \
             VALUES ('foreign-user', 'foreign', '', 'Foreign', 'role-foreign', 'other-tenant')",
            [],
        )
        .expect("plant a foreign tenant row");
    }

    let err = open_prepared_db(&path).expect_err("a foreign tenant row must refuse the boot");
    let message = format!("{err:?}");
    assert!(
        message.contains("tenant integrity"),
        "the refusal must name the integrity check: {message}"
    );
}

#[test]
fn an_unpreparable_path_reports_the_failure_instead_of_panicking() {
    let dir = kasirmu_test_support::tempdir();
    // A DIRECTORY where the file must go: SQLite cannot open it, and the
    // sequence has to answer Err rather than unwrap.
    let path = dir.path().join("kasir.db");
    std::fs::create_dir_all(&path).expect("build the obstruction");

    let err = open_prepared_db(&path).expect_err("a directory cannot be opened as a database");
    let message = format!("{err:?}");
    assert!(
        message.contains("kasir.db") || message.contains("Internal"),
        "the failure must name what it could not open: {message}"
    );
}

// ── runtime settings seam (round 385) ─────────────────────────────────
//
// These three settings are read once at boot, before the connection is
// moved into the mutex. They used to be inline in AppState::new, which
// needs a live AppHandle; the seam makes the read a function of the
// connection, so the fallbacks and the TTL clamp can be pinned.

#[test]
fn a_fresh_database_seeds_the_documented_runtime_defaults() {
    let conn = kasirmu_core::migrations::fresh_db();
    let runtime = resolve_runtime_settings(&conn);
    assert_eq!(
        runtime.redis_url, "redis://localhost:6379",
        "a fresh install carries the platform's seeded redis URL"
    );
    assert_eq!(runtime.cache_ttl, 300);
    assert_eq!(runtime.session_ttl_seconds, DEFAULT_SESSION_TTL_SECONDS);
}

#[test]
fn written_runtime_settings_are_read_back_verbatim() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set_redis_url(&conn, "redis://10.0.0.9:6380/2").expect("set url");
    kasirmu_core::Settings::set_redis_cache_ttl(&conn, 45).expect("set ttl");
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "120").expect("set session ttl");

    let runtime = resolve_runtime_settings(&conn);
    assert_eq!(runtime.redis_url, "redis://10.0.0.9:6380/2");
    assert_eq!(runtime.cache_ttl, 45);
    assert_eq!(runtime.session_ttl_seconds, 120);
}

#[test]
fn a_bad_session_ttl_falls_back_and_an_absurd_one_is_clamped() {
    for (raw, expected) in [
        ("0", DEFAULT_SESSION_TTL_SECONDS),
        ("-5", DEFAULT_SESSION_TTL_SECONDS),
        ("not-a-number", DEFAULT_SESSION_TTL_SECONDS),
        ("999999999", MAX_SESSION_TTL_SECONDS),
    ] {
        let conn = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(&conn, "session.ttl_seconds", raw).expect("set session ttl");
        assert_eq!(
            resolve_runtime_settings(&conn).session_ttl_seconds,
            expected,
            "session.ttl_seconds = {raw:?} must resolve to {expected}"
        );
    }
}

#[test]
fn an_unreadable_settings_table_falls_back_to_local_defaults() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    let runtime = resolve_runtime_settings(&conn);
    assert_eq!(
        runtime.redis_url, "redis://127.0.0.1/",
        "an unreadable table must degrade to the localhost fallback, not fail the boot"
    );
    assert_eq!(runtime.cache_ttl, 300);
    assert_eq!(runtime.session_ttl_seconds, DEFAULT_SESSION_TTL_SECONDS);
}

// ── local API accessors (round 389) ───────────────────────────────────
//
// The two accessors below are what the credential and enable doors gate
// on: a minted token is a credential for the SERVED store, which is the
// handle's store when one runs and the persisted selection otherwise.
// Both were dark — every existing test drove the doors, never these
// projections directly.

#[tokio::test]
async fn local_api_serves_is_false_until_a_handle_is_installed() {
    let state = AppState::for_test();
    assert!(
        !state.local_api_serves("store-1").await,
        "without a running server nothing is served"
    );
    let expected = {
        let db = state.db.lock().await;
        crate::local_api::resolve_store_id(&db)
    };
    assert_eq!(
        state.local_api_served_store_id().await,
        expected,
        "with no handle the projection is the persisted selection"
    );
}

#[tokio::test]
async fn local_api_serves_follows_the_installed_handle_not_the_selection() {
    let state = AppState::for_test();
    let image_dir = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-image");
    let mut handle = kasirmu_local_api::start(
        state.db.clone(),
        std::path::PathBuf::from(":memory:"),
        image_dir.path().to_path_buf(),
        "round-389-secret".into(),
        0,
    )
    .await
    .expect("start the loopback server on an ephemeral port");
    handle.store_id = Some("store-b".into());
    *state.local_api.lock().await = Some(handle);

    assert!(state.local_api_serves("store-b").await);
    assert!(
        !state.local_api_serves("store-a").await,
        "a different store is not served, whatever the persisted selection says"
    );
    assert_eq!(
        state.local_api_served_store_id().await,
        "store-b",
        "the handle's store wins over the persisted selection"
    );
    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop_async().await;
    }
}

#[tokio::test]
async fn served_store_id_falls_back_to_the_persisted_selection() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let expected = {
        let db = state.db.lock().await;
        crate::local_api::resolve_store_id(&db)
    };
    assert_eq!(state.local_api_served_store_id().await, expected);

    let image_dir = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-image-fallback");
    let mut handle = kasirmu_local_api::start(
        state.db.clone(),
        std::path::PathBuf::from(":memory:"),
        image_dir.path().to_path_buf(),
        "round-389-fallback".into(),
        0,
    )
    .await
    .expect("start the loopback server on an ephemeral port");
    handle.store_id = Some("store-b".into());
    *state.local_api.lock().await = Some(handle);
    assert_eq!(state.local_api_served_store_id().await, "store-b");

    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop_async().await;
    }
    assert_eq!(
        state.local_api_served_store_id().await,
        expected,
        "with the server stopped the projection returns to the persisted selection"
    );
}

// ── data-dir preparation seam (round 390) ────────────────────────────
//
// resolve_db_path used to take an AppHandle and do all of this inline, so
// the one-time legacy migration and the owner-only hardening had never
// been driven. Both decisions are about a directory, so they are now a
// function of one.

fn prepare_scratch(label: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("kasirmu_prepare_db_{label}_"))
        .tempdir()
        .expect("create scratch dir")
}

#[test]
fn prepare_db_path_answers_the_canonical_file_in_a_fresh_directory() {
    let base = prepare_scratch("fresh");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");

    let resolved = prepare_db_path(&dir).expect("prepare a fresh directory");

    assert_eq!(resolved, dir.join("kasir.db"));
    assert!(
        !resolved.exists(),
        "preparing the path must not create the database file"
    );
}

#[test]
fn a_legacy_database_is_migrated_into_the_new_directory() {
    let base = prepare_scratch("legacy");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy store contents").expect("write legacy db");

    let resolved = prepare_db_path(&dir).expect("migrate the legacy database");

    assert_eq!(
        std::fs::read(&resolved).expect("the migrated file exists"),
        b"legacy store contents",
        "an upgrading install must keep its data"
    );
    assert!(
        !legacy.exists(),
        "the migration secure-deletes the unprotected original"
    );
}

#[test]
fn a_refused_migration_names_both_paths() {
    let base = prepare_scratch("refused");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");
    // migrate_legacy_db short-circuits when the NEW path already exists, so the
    // failure has to come from the source: a directory named oz-pos.db cannot
    // be copied as a file.
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(legacy_dir.join("oz-pos.db")).expect("block the source path");

    let error = prepare_db_path(&dir).expect_err("an unwritable target is refused");
    let message = format!("{error:?}");
    assert!(
        message.contains("migrating db from"),
        "the refusal must name the migration: {message}"
    );
    assert!(
        message.contains("kasir.db"),
        "the refusal must name the destination: {message}"
    );
}

#[test]
fn prepare_db_path_refuses_a_data_path_that_is_a_file() {
    // A regular file where the data directory belongs can never hold
    // kasir.db. Answering Ok here defers the failure to the database
    // open (and harden_dir chmods the stray file on the way past);
    // the preparation seam must refuse it by name instead.
    let base = prepare_scratch("file-dir");
    let dir = base.path().join("mu.kasir.app");
    std::fs::write(&dir, b"not a directory").expect("plant a file as the data dir");

    let error = prepare_db_path(&dir).expect_err("a file is not a data directory");
    let message = format!("{error:?}");
    assert!(
        message.contains("mu.kasir.app"),
        "the refusal must name the path: {message}"
    );
    assert_eq!(
        std::fs::read(&dir).expect("the stray file survives"),
        b"not a directory",
        "refusing must not modify the file that blocked the directory"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_legacy_database_is_refused_before_any_copy() {
    // migrate_legacy_db copies THROUGH a symlink and only then discovers
    // secure_delete_file refuses the link: boot fails even though the
    // canonical copy already landed, and the plaintext target survives
    // outside the hardened directory. Refuse the link up front, before
    // anything is copied, so the operator reconciles one clear error
    // instead of a half-migrated install that boots on the second try.
    let base = prepare_scratch("legacy-symlink");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");
    let elsewhere = base.path().join("elsewhere.db");
    std::fs::write(&elsewhere, b"planted contents").expect("write link target");
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    std::os::unix::fs::symlink(&elsewhere, legacy_dir.join("oz-pos.db"))
        .expect("plant the legacy symlink");

    let error = prepare_db_path(&dir).expect_err("a symlinked legacy db is refused");
    let message = format!("{error:?}");
    assert!(
        message.contains("oz-pos.db"),
        "the refusal must name the legacy path: {message}"
    );
    assert!(
        !dir.join("kasir.db").exists(),
        "refusing must not leave a copied canonical database behind"
    );
    assert_eq!(
        std::fs::read(&elsewhere).expect("the link target survives"),
        b"planted contents"
    );
}

#[test]
fn an_existing_canonical_database_wins_and_the_legacy_copy_is_kept() {
    // Both files present is the recovery shape: the canonical database
    // is the live one and the legacy file may be the only copy of a
    // different install. Preparation must touch neither.
    let base = prepare_scratch("both-present");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");
    std::fs::write(dir.join("kasir.db"), b"live contents").expect("write canonical db");
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy contents").expect("write legacy db");

    let resolved = prepare_db_path(&dir).expect("prepare with both databases present");

    assert_eq!(resolved, dir.join("kasir.db"));
    assert_eq!(
        std::fs::read(&resolved).expect("canonical db survives"),
        b"live contents",
        "the live database must never be overwritten by the legacy copy"
    );
    assert_eq!(
        std::fs::read(&legacy).expect("legacy db survives"),
        b"legacy contents",
        "the legacy copy is kept, not secure-deleted, when canonical exists"
    );
}

#[test]
fn prepare_db_path_refuses_a_canonical_path_that_is_not_a_regular_file() {
    // The canonical kasir.db itself was the one path preparation never
    // vetted: a directory there answered Ok and deferred the failure to
    // the database open, and a FIFO would wedge that open outright.
    // Refuse it by name before anything else, touching neither the
    // blocking directory nor a legacy database beside it.
    let base = prepare_scratch("canonical-dir");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(dir.join("kasir.db")).expect("plant a directory as kasir.db");
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy contents").expect("write legacy db");

    let error = prepare_db_path(&dir).expect_err("a directory is not a database file");
    let message = format!("{error:?}");
    assert!(
        message.contains("kasir.db"),
        "the refusal must name the canonical path: {message}"
    );
    assert!(dir.join("kasir.db").is_dir(), "the directory survives");
    assert_eq!(
        std::fs::read(&legacy).expect("legacy db survives"),
        b"legacy contents",
        "refusing must not migrate or delete the legacy database"
    );
}

#[cfg(unix)]
#[test]
fn prepare_db_path_refuses_a_broken_canonical_symlink_before_migrating() {
    // A broken symlink at kasir.db reads as absent to exists(), so the
    // legacy migration copied THROUGH the link and created its target
    // outside the hardened data directory. Refuse the link up front;
    // a symlink to a regular database stays legitimate.
    let base = prepare_scratch("canonical-broken-link");
    let dir = base.path().join("mu.kasir.app");
    std::fs::create_dir_all(&dir).expect("create data dir");
    let elsewhere = base.path().join("elsewhere.db");
    std::os::unix::fs::symlink(&elsewhere, dir.join("kasir.db"))
        .expect("plant the broken canonical symlink");
    let legacy_dir = base.path().join("com.ozpos.app");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy contents").expect("write legacy db");

    let error = prepare_db_path(&dir).expect_err("a broken symlink is not a database file");
    let message = format!("{error:?}");
    assert!(
        message.contains("kasir.db"),
        "the refusal must name the canonical path: {message}"
    );
    assert!(
        !elsewhere.exists(),
        "refusing must not create the link target outside the data directory"
    );
    assert_eq!(
        std::fs::read(&legacy).expect("legacy db survives"),
        b"legacy contents",
        "refusing must not migrate or delete the legacy database"
    );
}

#[test]
fn runtime_settings_debug_never_prints_redis_credentials() {
    let runtime = RuntimeSettings {
        redis_url: "redis://user:do-not-print@cache.example:6379/0".into(),
        cache_ttl: 45,
        session_ttl_seconds: 120,
    };
    let printed = format!("{runtime:?}");
    assert!(!printed.contains("do-not-print"), "{printed}");
    assert!(!printed.contains("cache.example"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(printed.contains("45"), "{printed}");
}

#[test]
fn startup_terminal_is_resolved_only_for_a_registered_device() {
    let conn = kasirmu_core::migrations::fresh_db();

    // Single-terminal install (the default): the feature gate answers first,
    // so a host name alone never reaches the terminal table.
    assert_eq!(
        resolve_startup_terminal_id(&conn, Some("dev-abc".to_string()), None),
        None
    );

    let mut reg = kasirmu_core::FeatureRegistry::default();
    reg.enable(kasirmu_core::Feature::MultiTerminal);
    kasirmu_core::Settings::save_features(&conn, &reg).expect("enable multi-terminal");
    conn.execute(
        "INSERT INTO terminals (id, name, device_id) VALUES (?1, ?1, ?2)",
        rusqlite::params!["t-1", "dev-abc"],
    )
    .expect("register the terminal");

    // The registered device is picked up from either host-name variable.
    assert_eq!(
        resolve_startup_terminal_id(&conn, Some("dev-abc".to_string()), None),
        Some("t-1".to_string())
    );
    assert_eq!(
        resolve_startup_terminal_id(&conn, None, Some("dev-abc".to_string())),
        Some("t-1".to_string())
    );

    // An install that has never registered THIS device, and one with no
    // identity at all, both answer None rather than guessing a terminal.
    assert_eq!(
        resolve_startup_terminal_id(&conn, Some("dev-other".to_string()), None),
        None
    );
    assert_eq!(resolve_startup_terminal_id(&conn, None, None), None);
}

#[test]
fn startup_terminal_is_not_resolved_for_a_deactivated_terminal() {
    // An admin deactivating this terminal (bridge update door,
    // is_active = 0) must retire its identity at the next boot: the
    // pinned terminal_id drives LAN discovery, table leases, the
    // hardware profile and inventory pub/sub attribution, so a
    // deactivated terminal that still resolves keeps acting under an
    // identity the admin withdrew -- the same refusal the bridge
    // stock-transfer door already applies to inactive terminals.
    let conn = kasirmu_core::migrations::fresh_db();
    let mut reg = kasirmu_core::FeatureRegistry::default();
    reg.enable(kasirmu_core::Feature::MultiTerminal);
    kasirmu_core::Settings::save_features(&conn, &reg).expect("enable multi-terminal");
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES ('t-1', 't-1', 'dev-abc', 0)",
        [],
    )
    .expect("register the deactivated terminal");

    assert_eq!(
        resolve_startup_terminal_id(&conn, Some("dev-abc".to_string()), None),
        None,
        "a deactivated terminal must not be pinned at startup"
    );

    // Reactivation restores the pin: the row, not the device, decides.
    conn.execute("UPDATE terminals SET is_active = 1 WHERE id = 't-1'", [])
        .expect("reactivate the terminal");
    assert_eq!(
        resolve_startup_terminal_id(&conn, Some("dev-abc".to_string()), None),
        Some("t-1".to_string())
    );
}

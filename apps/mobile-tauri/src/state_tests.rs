use super::*;
use kasirmu_core::session::SessionContext;

#[test]
fn for_test_creates_valid_state() {
    let state = AppState::for_test();
    assert_eq!(state.db_path, std::path::PathBuf::from(":memory:"));
    assert!(state.app.is_none());
    assert!(
        state.db.try_lock().is_ok(),
        "in-memory DB should be accessible"
    );
}

#[test]
fn for_test_with_conn_preserves_connection() {
    let conn = Connection::open_in_memory().unwrap();
    let state = AppState::for_test_with_conn(conn);
    let guard = state.db.try_lock().expect("db mutex should be available");
    // Verify it's a live SQLite connection.
    guard
        .execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES(1);")
        .unwrap();
    let count: i32 = guard
        .query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn resolve_session_empty_token_returns_invalid() {
    let state = AppState::for_test();
    let result = state.resolve_session("");
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[test]
fn resolve_session_missing_token_returns_invalid() {
    let state = AppState::for_test();
    let result = state.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[test]
fn resolve_session_expired_token_is_rejected_and_removed() {
    let state = AppState::for_test();
    let ctx = SessionContext {
        user_id: "expired-user".into(),
        store_id: "store-expired".into(),
        role_id: "role-owner".into(),
        terminal_id: "term-1".into(),
        instance_id: "inst-1".into(),
        type_key: "pos".into(),
        expires_at: Some(1),
        created_at: 0,
        restaurant_pos_id: None,
    };
    state
        .session_store
        .write()
        .unwrap()
        .insert("expired-token".into(), ctx);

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
fn resolve_scope_reports_a_store_database_open_failure() {
    let root = scratch_dir("scope-open-failure");
    let blocked_parent = root.join("not-a-directory");
    std::fs::write(&blocked_parent, b"file blocks store db directory").unwrap();
    let manager = StoreDatabaseManager::new(blocked_parent, kasirmu_core::migrations::ALL);
    let state = AppState::for_test_with_db_manager(manager);
    insert_session(&state, "tok", ctx_for("user-1", None));

    let err = state
        .resolve_scope("tok")
        .expect_err("a file cannot host the store db");

    assert!(
        matches!(&err, AppError::Internal(message) if message.contains("opening store db")),
        "the database open failure is surfaced with its scope: {err:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn resolve_scope_isolates_store_databases() {
    let test_dir = super::test_scratch_root().join(format!(
        "kasirmu-mobile-scope-test-{}",
        uuid::Uuid::now_v7()
    ));
    let manager = StoreDatabaseManager::new(test_dir.clone(), kasirmu_core::migrations::ALL);
    let state = AppState::for_test_with_db_manager(manager);
    for (token, store_id) in [("token-a", "store-a"), ("token-b", "store-b")] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext {
                user_id: "user-1".into(),
                store_id: store_id.into(),
                role_id: "role-owner".into(),
                terminal_id: "term-1".into(),
                instance_id: "inst-1".into(),
                type_key: "pos".into(),
                expires_at: None,
                created_at: 0,
                restaurant_pos_id: None,
            },
        );
    }

    let (_, store_a) = state.resolve_scope("token-a").unwrap();
    let conn_a = store_a.lock().unwrap();
    conn_a
        .execute_batch(
            "CREATE TABLE scope_probe (value TEXT NOT NULL); INSERT INTO scope_probe VALUES ('A');",
        )
        .unwrap();
    drop(conn_a);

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
    drop(conn_b);
    drop(state);
    let _ = std::fs::remove_dir_all(test_dir);
}

#[test]
fn resolve_session_valid_token_returns_context() {
    let state = AppState::for_test();
    let ctx = SessionContext {
        user_id: "user-1".into(),
        store_id: "store-1".into(),
        role_id: "role-1".into(),
        terminal_id: "term-1".into(),
        instance_id: "inst-1".into(),
        type_key: "pos".into(),
        expires_at: None,
        created_at: 0,
        restaurant_pos_id: None,
    };
    {
        let mut store = state.session_store.write().unwrap();
        store.insert("valid-token".into(), ctx.clone());
    }
    let result = state.resolve_session("valid-token");
    assert!(result.is_ok());
    let resolved = result.unwrap();
    assert_eq!(resolved.user_id, "user-1");
    assert_eq!(resolved.store_id, "store-1");
}

#[test]
fn resolve_session_returns_clone_not_reference() {
    let state = AppState::for_test();
    let original = SessionContext {
        user_id: "u1".into(),
        store_id: "s1".into(),
        role_id: "r1".into(),
        terminal_id: "t1".into(),
        instance_id: "i1".into(),
        type_key: "pos".into(),
        expires_at: None,
        created_at: 0,
        restaurant_pos_id: None,
    };
    {
        let mut store = state.session_store.write().unwrap();
        store.insert("tok".into(), original.clone());
    }
    let resolved = state.resolve_session("tok").unwrap();
    // Mutating the original in the store should not affect the resolved clone.
    {
        let mut store = state.session_store.write().unwrap();
        if let Some(ctx) = store.get_mut("tok") {
            ctx.user_id = "changed".into();
        }
    }
    assert_eq!(resolved.user_id, "u1");
}

// ── Stage 1c audit pins ──────────────────────────────────────────────

fn ctx_for(user_id: &str, expires_at: Option<i64>) -> SessionContext {
    SessionContext {
        user_id: user_id.into(),
        store_id: "store-1".into(),
        role_id: "role-1".into(),
        terminal_id: "term-1".into(),
        instance_id: "inst-1".into(),
        type_key: "pos".into(),
        expires_at,
        created_at: 0,
        restaurant_pos_id: None,
    }
}

fn insert_session(state: &AppState, token: &str, ctx: SessionContext) {
    state
        .session_store
        .write()
        .unwrap()
        .insert(token.into(), ctx);
}

fn session_tokens(state: &AppState) -> Vec<String> {
    let mut tokens: Vec<String> = state
        .session_store
        .read()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    tokens.sort();
    tokens
}

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let dir = super::test_scratch_root().join(format!(
        "kasirmu-mobile-state-{tag}-{}",
        uuid::Uuid::now_v7()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn for_test_defaults_are_the_safe_headless_ones() {
    let state = AppState::for_test();
    assert_eq!(state.session_ttl_seconds, 86400);
    assert!(state.session_store.read().unwrap().is_empty());
    assert!(state.scanner_cancel.try_lock().unwrap().is_none());
    assert!(state.terminal_id.try_lock().unwrap().is_none());
    assert!(state.plugins.try_lock().unwrap().is_none());
    // Push-only until pull gets its own decision/soak, and no stale
    // memory-pressure report gating the first ticks.
    assert!(!state.sync_daemon.pull_enabled());
    assert_eq!(
        state.sync_daemon.memory_pressure_gate().effective_level(),
        0
    );
    // The test secret is a known constant and must stay test-only: the
    // production mint is `new_picker_ticket_secret`, pinned below.
    assert_eq!(state.picker_ticket_secret, b"test-picker-ticket-secret");
    assert!(!state.cache.is_healthy(), "tablet cache is the NoopCache");
}

#[test]
fn picker_ticket_secret_is_fresh_16_bytes_each_mint() {
    let a = super::new_picker_ticket_secret();
    let b = super::new_picker_ticket_secret();
    assert_eq!(a.len(), 16);
    assert_eq!(b.len(), 16);
    assert_ne!(a, b, "each boot must mint a distinct secret");
    assert!(a.iter().any(|&byte| byte != 0));
}

#[test]
fn invalidate_user_sessions_except_keeps_only_the_keep_token() {
    let state = AppState::for_test();
    insert_session(&state, "keep", ctx_for("user-1", None));
    insert_session(&state, "stale-a", ctx_for("user-1", None));
    insert_session(&state, "stale-b", ctx_for("user-1", None));
    insert_session(&state, "other-user", ctx_for("user-2", None));

    let removed = state.invalidate_user_sessions_except("user-1", "keep");

    assert_eq!(removed, 2);
    assert_eq!(session_tokens(&state), vec!["keep", "other-user"]);
    // The kept session still resolves; a removed one does not.
    assert!(state.resolve_session("keep").is_ok());
    assert!(matches!(
        state.resolve_session("stale-a"),
        Err(AppError::InvalidSession)
    ));
}

#[test]
fn invalidate_user_sessions_except_empty_keep_removes_all_of_user() {
    let state = AppState::for_test();
    insert_session(&state, "a", ctx_for("user-1", None));
    insert_session(&state, "b", ctx_for("user-1", None));
    insert_session(&state, "c", ctx_for("user-2", None));

    assert_eq!(state.invalidate_user_sessions_except("user-1", ""), 2);
    assert_eq!(session_tokens(&state), vec!["c"]);
    // Idempotent: a second sweep removes nothing.
    assert_eq!(state.invalidate_user_sessions_except("user-1", ""), 0);
}

#[test]
fn invalidate_user_sessions_except_keep_token_of_other_user_saves_nobody() {
    let state = AppState::for_test();
    insert_session(&state, "a", ctx_for("user-1", None));
    insert_session(&state, "theirs", ctx_for("user-2", None));

    // keep_token naming another user's session must not preserve user-1's.
    assert_eq!(state.invalidate_user_sessions_except("user-1", "theirs"), 1);
    assert_eq!(session_tokens(&state), vec!["theirs"]);
}

#[test]
fn invalidate_session_removes_once_then_reports_absent() {
    let state = AppState::for_test();
    insert_session(&state, "tok", ctx_for("user-1", None));
    insert_session(&state, "other", ctx_for("user-1", None));

    assert!(state.invalidate_session("tok"));
    assert!(!state.invalidate_session("tok"), "second removal is absent");
    assert!(!state.invalidate_session("never-existed"));
    assert_eq!(session_tokens(&state), vec!["other"]);
    assert!(matches!(
        state.resolve_session("tok"),
        Err(AppError::InvalidSession)
    ));
}

#[test]
fn prune_expired_sessions_removes_only_expired_and_is_idempotent() {
    let state = AppState::for_test();
    insert_session(&state, "expired-a", ctx_for("user-1", Some(1)));
    insert_session(&state, "expired-b", ctx_for("user-2", Some(2)));
    insert_session(&state, "no-expiry", ctx_for("user-1", None));
    insert_session(&state, "future", ctx_for("user-1", Some(i64::MAX)));

    assert_eq!(state.prune_expired_sessions(), 2);
    assert_eq!(session_tokens(&state), vec!["future", "no-expiry"]);
    assert_eq!(state.prune_expired_sessions(), 0);
}

#[test]
fn resolve_store_rejects_unknown_token() {
    let state = AppState::for_test();
    assert!(matches!(
        state.resolve_store("nope"),
        Err(AppError::InvalidSession)
    ));
}

#[test]
fn resolve_store_returns_the_session_store_connection() {
    let state = AppState::for_test();
    insert_session(&state, "tok", ctx_for("user-1", None));
    let conn = state.resolve_store("tok").expect("valid session resolves");
    let guard = conn.lock().unwrap();
    let tables: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'users'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1, "store db is migrated");
}

#[test]
fn bridge_ctx_headless_legs_are_the_documented_placeholders() {
    let state = AppState::for_test();
    let ctx = state.bridge_ctx();
    assert!(ctx.media_cache_dir.is_none(), "no AppHandle, no media dir");
    assert!(ctx.emitter.is_none(), "no AppHandle, no emitter");
    assert!(!ctx.debug_upgrade, "tablet never enables debug upgrade");
    assert_eq!(ctx.session_ttl_seconds, 86400);
    assert_eq!(ctx.picker_ticket_secret, state.picker_ticket_secret);
    assert!(
        std::sync::Arc::ptr_eq(ctx.sessions, &state.session_store),
        "bridge sees the same session store, not a copy"
    );
    assert_eq!(
        ctx.settings_enqueue,
        kasirmu_bridge::ctx::SettingsEnqueueTarget::GlobalQueue
    );
    assert_eq!(
        ctx.sync_conflict_credentials,
        kasirmu_bridge::ctx::SyncConflictCredentials::ScopedStore
    );
}

#[test]
fn drop_with_free_kernel_lock_is_prompt() {
    let state = AppState::for_test();
    let started = std::time::Instant::now();
    drop(state);
    assert!(
        started.elapsed() < std::time::Duration::from_millis(400),
        "uncontended drop must not burn the retry budget: {:?}",
        started.elapsed()
    );
}

#[test]
fn drop_with_contended_kernel_lock_gives_up_after_the_bounded_retry() {
    let state = AppState::for_test();
    // Hold the kernel lock past the drop by forgetting the guard: the
    // lock stays taken, so Drop must exhaust its 50x10ms retry budget
    // and return (warn) instead of hanging shutdown forever.
    let guard = state.kernel.try_lock().expect("kernel lock free");
    std::mem::forget(guard);
    let started = std::time::Instant::now();
    drop(state);
    let elapsed = started.elapsed();
    assert!(
        elapsed >= std::time::Duration::from_millis(400),
        "contended drop should retry before giving up: {elapsed:?}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "contended drop must stay bounded: {elapsed:?}"
    );
}

#[test]
fn open_store_db_creates_migrates_and_sets_pragmas() {
    let dir = scratch_dir("open-fresh");
    let db_path = dir.join("nested").join("kasir.db");
    let conn = super::open_store_db(&db_path).expect("fresh open succeeds");
    assert!(db_path.exists(), "parent dir and db file created");

    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fk, 1, "foreign_keys ON");
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    let cache_size: i64 = conn
        .query_row("PRAGMA cache_size", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cache_size, -16384, "16MB page-cache bound for Android");
    let busy: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(busy, 5000, "5s lock tolerance");
    for table in ["users", "products", "settings", "tenant_subscription"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "migration created {table}");
    }
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_reopen_preserves_data() {
    let dir = scratch_dir("open-reopen");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        kasirmu_core::Settings::set(&conn, "stage1c.probe", "kept").unwrap();
    }
    let conn = super::open_store_db(&db_path).expect("reopen succeeds");
    assert_eq!(
        kasirmu_core::Settings::get(&conn, "stage1c.probe")
            .unwrap()
            .as_deref(),
        Some("kept")
    );
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_refuses_foreign_tenant_rows() {
    let dir = scratch_dir("open-foreign-tenant");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id)
             VALUES ('foreign-user', 'foreign', 'not-used', 'Foreign', 'role-x', 'other-tenant');",
        )
        .unwrap();
    }
    let err = super::open_store_db(&db_path).expect_err("foreign tenant must refuse boot");
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("tenant integrity")),
        "fail-loud tenant gate, got: {err:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_reconciles_default_subscription_from_tenant_row() {
    let dir = scratch_dir("open-sub-reconcile");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        conn.execute_batch(
            "DELETE FROM tenant_subscription;
             INSERT INTO tenant_subscription
                 (tenant_id, tier_key, status, expires_at, max_locations,
                  max_pos_instances, allowed_types_json, signature)
             VALUES ('tenant-42', 'pro', 'active', NULL, 3, 5, '[\"store-pos\"]', 'sig-42');",
        )
        .unwrap();
    }
    let conn = super::open_store_db(&db_path).unwrap();
    let (tier, signature): (String, String) = conn
        .query_row(
            "SELECT tier_key, signature FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("'default' row reconciled from the tenant row");
    assert_eq!(tier, "pro");
    assert_eq!(signature, "sig-42");
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_reconcile_does_not_copy_the_cleartext_api_key() {
    // Twin of the desktop reconcile: the live licence key is sealed in
    // the `license.api_key` settings row only, and `tenant_subscription`
    // carries quota facts -- activation deliberately leaves its `api_key`
    // column at the empty default rather than writing a second,
    // cleartext copy for no reader. A legacy server-keyed row may still
    // carry that cleartext key, so the boot reconcile must not
    // propagate it into the freshly copied 'default' row, while the
    // signed entitlement material quota readers verify (signature +
    // signed_payload) must still come across.
    let dir = scratch_dir("open-sub-reconcile-api-key");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        conn.execute_batch(
            "DELETE FROM tenant_subscription;
             INSERT INTO tenant_subscription
                 (tenant_id, tier_key, status, max_locations,
                  max_pos_instances, allowed_types_json, signature,
                  signed_payload, api_key)
             VALUES ('tenant-server', 'pro', 'active', 5, 5, '[]',
                     'sig-server', 'payload-server', 'legacy-cleartext-key');",
        )
        .unwrap();
    }
    let conn = super::open_store_db(&db_path).unwrap();
    let (tier, signature, signed_payload, api_key): (String, String, String, String) = conn
        .query_row(
            "SELECT tier_key, signature, signed_payload, api_key \
             FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("'default' row reconciled from the tenant row");
    assert_eq!(tier, "pro");
    assert_eq!(signature, "sig-server");
    assert_eq!(signed_payload, "payload-server");
    assert!(
        api_key.is_empty(),
        "reconcile must not duplicate the cleartext api_key into 'default'"
    );
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_restores_bootstrap_subscription_for_local_terminal() {
    let dir = scratch_dir("open-bootstrap");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        conn.execute_batch(
            "INSERT INTO provisioning (terminal_id, mode) VALUES ('t-local', 'local');
             DELETE FROM tenant_subscription;",
        )
        .unwrap();
    }
    let conn = super::open_store_db(&db_path).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "bootstrap Free row restored for local terminal");
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_errors_when_parent_is_a_file() {
    let dir = scratch_dir("open-parent-file");
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"not a dir").unwrap();
    let err = super::open_store_db(&blocker.join("kasir.db"))
        .expect_err("parent-is-file must fail closed");
    assert!(matches!(err, AppError::Internal(_)), "got: {err:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_errors_when_db_path_is_a_directory() {
    let dir = scratch_dir("open-db-is-dir");
    let db_path = dir.join("kasir.db");
    std::fs::create_dir_all(&db_path).unwrap();
    let err = super::open_store_db(&db_path).expect_err("db-is-dir must fail closed");
    assert!(matches!(err, AppError::Internal(_)), "got: {err:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resolve_db_path_in_migrates_legacy_db_and_removes_plaintext_copy() {
    let base = scratch_dir("resolve-legacy");
    let legacy_dir = base.join("com.ozpos.tablet");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_db = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy_db, b"legacy-db-bytes").unwrap();
    let dir = base.join("mu.kasir.mobile");

    let resolved = super::resolve_db_path_in(&dir).expect("migration succeeds");

    assert_eq!(resolved, dir.join("kasir.db"));
    assert_eq!(std::fs::read(&resolved).unwrap(), b"legacy-db-bytes");
    assert!(!legacy_db.exists(), "legacy plaintext copy secure-deleted");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn resolve_db_path_in_leaves_legacy_alone_when_new_db_exists() {
    let base = scratch_dir("resolve-both");
    let legacy_dir = base.join("com.ozpos.tablet");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_db = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy_db, b"legacy").unwrap();
    let dir = base.join("mu.kasir.mobile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kasir.db"), b"current").unwrap();

    let resolved = super::resolve_db_path_in(&dir).unwrap();

    assert_eq!(std::fs::read(&resolved).unwrap(), b"current");
    assert_eq!(
        std::fs::read(&legacy_db).unwrap(),
        b"legacy",
        "existing install: legacy file untouched (recovery copy)"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn resolve_db_path_in_refuses_a_canonical_path_that_is_not_a_regular_file() {
    // The canonical kasir.db itself was the one path resolution never
    // vetted: a directory there answered Ok and deferred the failure
    // to the database open, and a FIFO would wedge that open
    // outright. Refuse it by name before anything else, touching
    // neither the blocking directory nor a legacy database beside it.
    // Desktop twin: 8cfbf010d.
    let base = scratch_dir("canonical-dir");
    let dir = base.join("mu.kasir.mobile");
    std::fs::create_dir_all(dir.join("kasir.db")).unwrap();
    let legacy_dir = base.join("com.ozpos.tablet");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy contents").unwrap();

    let err = super::resolve_db_path_in(&dir).expect_err("a directory is not a database file");
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("kasir.db")),
        "the refusal must name the canonical path, got: {err:?}"
    );
    assert!(dir.join("kasir.db").is_dir(), "the directory survives");
    assert_eq!(
        std::fs::read(&legacy).unwrap(),
        b"legacy contents",
        "refusing must not migrate or delete the legacy database"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(unix)]
#[test]
fn resolve_db_path_in_refuses_a_broken_canonical_symlink_before_migrating() {
    // A broken symlink at kasir.db reads as absent to exists(), so
    // the legacy migration copied THROUGH the link and created its
    // target outside the hardened data directory. Refuse the link up
    // front; a symlink to a regular database stays legitimate.
    let base = scratch_dir("canonical-broken-link");
    let dir = base.join("mu.kasir.mobile");
    std::fs::create_dir_all(&dir).unwrap();
    let elsewhere = base.join("elsewhere.db");
    std::os::unix::fs::symlink(&elsewhere, dir.join("kasir.db")).unwrap();
    let legacy_dir = base.join("com.ozpos.tablet");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy = legacy_dir.join("oz-pos.db");
    std::fs::write(&legacy, b"legacy contents").unwrap();

    let err = super::resolve_db_path_in(&dir).expect_err("a broken symlink is not a database file");
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("kasir.db")),
        "the refusal must name the canonical path, got: {err:?}"
    );
    assert!(
        !elsewhere.exists(),
        "refusing must not create the link target outside the data directory"
    );
    assert_eq!(
        std::fs::read(&legacy).unwrap(),
        b"legacy contents",
        "refusing must not migrate or delete the legacy database"
    );
    let _ = std::fs::remove_dir_all(base);
}

/// A non-absolute app data dir (empty, dot, relative) must refuse
/// before the legacy migration or dir hardening run: both would
/// otherwise copy/secure-delete/harden files relative to the launch
/// CWD, and the returned path feeds pending-restore consumption
/// before AppState::new (whose data_dir guard runs too late to stop
/// those side effects). Mirrors resolve_media_cache_dir.
#[test]
fn resolve_db_path_in_refuses_non_absolute_data_dir() {
    for dir in ["", ".", "..", "data", "relative/data"] {
        let err = super::resolve_db_path_in(std::path::Path::new(dir))
            .expect_err("a non-absolute app data dir must refuse the database path");
        assert!(
            matches!(&err, AppError::Internal(msg) if msg.contains("not absolute")),
            "refusal for {dir:?} must name the cause, got {err:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn resolve_db_path_in_hardens_existing_data_dir() {
    use std::os::unix::fs::PermissionsExt;
    let base = scratch_dir("resolve-harden");
    let dir = base.join("mu.kasir.mobile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    super::resolve_db_path_in(&dir).unwrap();

    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "data dir repaired to owner-only every boot");
    let _ = std::fs::remove_dir_all(base);
}

fn migrated_conn() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn
}

#[test]
fn read_session_ttl_defaults_and_parses() {
    let conn = migrated_conn();
    assert_eq!(super::read_session_ttl_seconds(&conn), 86400, "missing");
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "3600").unwrap();
    assert_eq!(super::read_session_ttl_seconds(&conn), 3600);
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "0").unwrap();
    assert_eq!(
        super::read_session_ttl_seconds(&conn),
        86400,
        "0 must not disable expiry; it falls back to 24h"
    );
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "garbage").unwrap();
    assert_eq!(super::read_session_ttl_seconds(&conn), 86400, "unparseable");
    // A padded value is reachable: session.ttl_seconds is not a typed
    // key, so the generic settings door (and sync replication of it)
    // stores an operator paste verbatim. Desktop trims and honours
    // the 60s the operator asked for; the tablet must not silently
    // extend that to the 24h default -- longer than asked is the
    // fail-open direction for a session lifetime.
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", " 60 ").unwrap();
    assert_eq!(
        super::read_session_ttl_seconds(&conn),
        60,
        "padded value is trimmed like desktop, never extended to 24h"
    );
}

#[cfg(unix)]
#[test]
fn open_store_db_hardens_db_family_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

    // Pre-existing loose install: dir 0755, db 0644 (the state every
    // tablet boot before this fix left behind, since only the dir was
    // ever hardened and only when it already existed).
    let dir = scratch_dir("open-harden");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let db_path = dir.join("kasir.db");
    std::fs::write(&db_path, b"").unwrap();
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o644)).unwrap();

    let conn = super::open_store_db(&db_path).expect("open succeeds");
    assert_eq!(mode(&dir), 0o700, "data dir owner-only");
    assert_eq!(mode(&db_path), 0o600, "db file owner-only");
    for suffix in ["-wal", "-shm"] {
        let sidecar = dir.join(format!("kasir.db{suffix}"));
        if sidecar.exists() {
            assert_eq!(mode(&sidecar), 0o600, "{suffix} sidecar owner-only");
        }
    }
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);

    // First boot: dir and db created by open_store_db itself must not
    // sit at umask defaults until some later boot repairs them.
    let base = scratch_dir("open-harden-fresh");
    let fresh_dir = base.join("data");
    let fresh_db = fresh_dir.join("kasir.db");
    let conn = super::open_store_db(&fresh_db).expect("fresh open succeeds");
    assert_eq!(mode(&fresh_dir), 0o700, "fresh data dir owner-only");
    assert_eq!(mode(&fresh_db), 0o600, "fresh db file owner-only");
    drop(conn);
    let _ = std::fs::remove_dir_all(base);
}

fn poison_session_store(state: &AppState) {
    let store = state.session_store.clone();
    let _ = std::panic::catch_unwind(move || {
        let _guard = store.write().unwrap();
        panic!("poison the session store");
    });
    assert!(
        state.session_store.read().is_err(),
        "precondition: store lock is poisoned"
    );
}

#[test]
fn poisoned_store_resolve_session_fails_closed() {
    let state = AppState::for_test();
    insert_session(&state, "tok", ctx_for("user-1", None));
    poison_session_store(&state);
    // Never Ok, never a plain InvalidSession that a caller might treat
    // as "just log in again": a poisoned store is an internal fault.
    assert!(matches!(
        state.resolve_session("tok"),
        Err(AppError::Internal(_))
    ));
}

#[test]
fn poisoned_store_invalidate_user_sessions_still_removes() {
    let state = AppState::for_test();
    insert_session(&state, "keep", ctx_for("user-1", None));
    insert_session(&state, "stale", ctx_for("user-1", None));
    insert_session(&state, "other", ctx_for("user-2", None));
    poison_session_store(&state);
    // PIN rotation must not silently leave old-PIN sessions live just
    // because an earlier panic poisoned the lock: removal cannot grant
    // access, so it recovers the guard and proceeds.
    assert_eq!(state.invalidate_user_sessions_except("user-1", "keep"), 1);
    assert_eq!(state.invalidate_user_sessions_except("user-1", "keep"), 0);
}

#[test]
fn poisoned_store_invalidate_session_still_removes() {
    let state = AppState::for_test();
    insert_session(&state, "tok", ctx_for("user-1", None));
    poison_session_store(&state);
    // Org-switch invalidate-then-mint ordering depends on this removal
    // actually happening; reporting false while the token stays live
    // breaks the guarantee silently.
    assert!(state.invalidate_session("tok"));
    assert!(!state.invalidate_session("tok"));
}

#[test]
fn poisoned_store_prune_still_removes_expired() {
    let state = AppState::for_test();
    insert_session(&state, "expired", ctx_for("user-1", Some(1)));
    insert_session(&state, "live", ctx_for("user-1", None));
    poison_session_store(&state);
    assert_eq!(state.prune_expired_sessions(), 1);
    assert_eq!(state.prune_expired_sessions(), 0);
}

#[test]
fn poisoned_store_removal_recovery_does_not_resurrect_resolution() {
    let state = AppState::for_test();
    insert_session(&state, "expired", ctx_for("user-1", Some(1)));
    insert_session(&state, "live", ctx_for("user-1", None));
    poison_session_store(&state);
    // Removal recovers the guard and drains expired sessions...
    assert_eq!(state.prune_expired_sessions(), 1);
    // ...but that recovery must not clear the poison or resurrect
    // resolution: a session minted before the panic stays refused
    // (fail-closed Internal, never Ok) until process restart, while
    // removal keeps working on the same poisoned store.
    assert!(matches!(
        state.resolve_session("live"),
        Err(AppError::Internal(_))
    ));
    assert!(state.invalidate_session("live"));
    // Even with the token now gone, poison still reports Internal,
    // never a plain InvalidSession a caller might treat as a
    // routine re-login.
    assert!(matches!(
        state.resolve_session("live"),
        Err(AppError::Internal(_))
    ));
}

#[test]
fn read_guard_panic_does_not_poison_session_store() {
    let state = AppState::for_test();
    insert_session(&state, "live", ctx_for("user-1", None));
    // A panic holding only a READ guard (the resolve fast path)
    // must not poison the store: std RwLock poisons on write-guard
    // panic only, so one panicking lookup cannot brick every
    // session for the life of the process.
    let store = state.session_store.clone();
    let _ = std::panic::catch_unwind(move || {
        let _guard = store.read().unwrap();
        panic!("panic under read guard");
    });
    assert!(state.resolve_session("live").is_ok());
    assert!(state.invalidate_session("live"));
}

#[test]
fn read_session_ttl_negative_falls_back_to_default() {
    let conn = migrated_conn();
    // A non-positive setting (typo, bad sync payload) must never
    // disable session expiry; it falls back to the 24h default.
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "-5").unwrap();
    assert_eq!(super::read_session_ttl_seconds(&conn), 86400);
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "-86400").unwrap();
    assert_eq!(super::read_session_ttl_seconds(&conn), 86400);
}

#[test]
fn read_session_ttl_absurd_value_clamps_instead_of_overflowing_mint() {
    let conn = migrated_conn();
    // The mint sites stamp expires_at = now + ttl. An unbounded
    // setting near i64::MAX (typo, bad sync payload) overflows that
    // addition: panic in debug, wrap to a born-expired session in
    // release. Desktop clamps at 366 days; the tablet must fail
    // closed the same way -- sooner than asked, never immortal.
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", &i64::MAX.to_string()).unwrap();
    assert_eq!(super::read_session_ttl_seconds(&conn), 366 * 86_400);
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "31622401").unwrap();
    assert_eq!(
        super::read_session_ttl_seconds(&conn),
        366 * 86_400,
        "one second past the ceiling clamps to it"
    );
    kasirmu_core::Settings::set(&conn, "session.ttl_seconds", "31622400").unwrap();
    assert_eq!(
        super::read_session_ttl_seconds(&conn),
        31_622_400,
        "a TTL at the ceiling passes through unclamped"
    );
}

#[test]
fn read_terminal_id_reads_persisted_identity_and_rejects_blank() {
    let conn = migrated_conn();
    assert_eq!(super::read_terminal_id(&conn), None, "unprovisioned");
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "android-abc123").unwrap();
    assert_eq!(
        super::read_terminal_id(&conn).as_deref(),
        Some("android-abc123")
    );
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "  android-abc123  ").unwrap();
    assert_eq!(
        super::read_terminal_id(&conn).as_deref(),
        Some("android-abc123"),
        "identity is trimmed, never keyed with padding"
    );
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "   ").unwrap();
    assert_eq!(super::read_terminal_id(&conn), None, "blank is absent");
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "").unwrap();
    assert_eq!(super::read_terminal_id(&conn), None, "empty is absent");
    // A control-carrying cached row is garbled material, not an
    // identity: seeding it verbatim would present to LAN peers and
    // table leases an id the health and stock doors refuse, so one
    // tablet would carry two bindings. Boot reads it as absent,
    // matching the strict classifier those doors use.
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "android-\u{7}abc123").unwrap();
    assert_eq!(
        super::read_terminal_id(&conn),
        None,
        "control-carrying is absent at boot"
    );
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "  android-\u{1b}abc123  ").unwrap();
    assert_eq!(
        super::read_terminal_id(&conn),
        None,
        "padded control-carrying is absent, not trimmed into use"
    );
}

#[test]
fn normalize_terminal_id_trims_padding_and_rejects_blank() {
    // The cached identity is not only seeded by read_terminal_id at boot:
    // the health flow can adopt a legacy provisioning row verbatim into
    // the cache after boot, so every consumer-facing normalization must
    // trim padding and read blank as unpaired, never as a shared
    // blank device identity.
    assert_eq!(super::normalize_terminal_id(None), None, "unpaired");
    assert_eq!(
        super::normalize_terminal_id(Some("android-abc123".to_string())).as_deref(),
        Some("android-abc123"),
        "normal id unchanged"
    );
    assert_eq!(
        super::normalize_terminal_id(Some("  android-abc123  ".to_string())).as_deref(),
        Some("android-abc123"),
        "padded id trimmed"
    );
    assert_eq!(
        super::normalize_terminal_id(Some("   ".to_string())),
        None,
        "whitespace-only is unpaired"
    );
    assert_eq!(
        super::normalize_terminal_id(Some(String::default())),
        None,
        "empty is unpaired"
    );
    assert_eq!(
        super::normalize_terminal_id(Some("android-\u{7}abc123".to_string())),
        None,
        "control-carrying is unpaired, matching the health/stock doors"
    );
}

#[test]
fn open_store_db_refuses_locked_database_with_operator_message() {
    let dir = scratch_dir("open-locked");
    let db_path = dir.join("kasir.db");
    let holder = super::open_store_db(&db_path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE;").unwrap();
    // A second process (here: second connection) holding the write lock
    // must fail boot closed after the busy timeout, naming both causes,
    // instead of booting into a store it cannot write.
    let err = super::open_store_db(&db_path).expect_err("locked db must refuse boot");
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("is not writable by this process")),
        "operator-facing writability message, got: {err:?}"
    );
    holder.execute_batch("ROLLBACK;").unwrap();
    drop(holder);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_store_db_bootstrap_reconcile_failure_is_non_fatal() {
    let dir = scratch_dir("open-bootstrap-fail");
    let db_path = dir.join("kasir.db");
    {
        let conn = super::open_store_db(&db_path).unwrap();
        conn.execute_batch("DROP TABLE provisioning;").unwrap();
    }
    // The reconcile is a repair step: its failure leaves a locked
    // terminal, and refusing to boot over it would be the worse failure.
    let conn = super::open_store_db(&db_path).expect("boot continues without reconcile");
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resolve_db_path_in_errors_when_legacy_migration_cannot_create_dir() {
    let base = scratch_dir("resolve-migrate-fail");
    let legacy_dir = base.join("com.ozpos.tablet");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    std::fs::write(legacy_dir.join("oz-pos.db"), b"legacy").unwrap();
    // The new data dir path is occupied by a regular file, so the
    // migration cannot create it and must surface the error instead of
    // booting against a missing database.
    let dir = base.join("mu.kasir.mobile");
    std::fs::write(&dir, b"not a dir").unwrap();

    let err = super::resolve_db_path_in(&dir).expect_err("migration failure is fatal");
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("migrating db")),
        "got: {err:?}"
    );
    assert!(
        legacy_dir.join("oz-pos.db").exists(),
        "legacy copy survives a failed migration"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn hardware_profile_base_dir_absolute_db_path_uses_its_directory() {
    // The normal shape: resolve_db_path joins kasir.db onto the
    // absolute app data dir, and the profile file lives beside it.
    let dir = std::env::temp_dir().join("kasirmu-hardware-profile");
    assert!(dir.is_absolute());
    assert_eq!(
        super::hardware_profile_base_dir(&dir.join("kasir.db")),
        Some(dir)
    );
}

#[test]
fn hardware_profile_base_dir_relative_db_path_registers_no_profile() {
    // A relative parent would make load_profile read
    // terminal_profiles/<id>.json relative to the launch directory,
    // where a planted profile could redirect receipts to a printer
    // the operator never configured. Bare "kasir.db" has parent "",
    // "./kasir.db" has parent "." — both are the same hazard as an
    // explicit "." fallback, so all of them must refuse.
    for db_path in [
        "kasir.db",
        "./kasir.db",
        "data/kasir.db",
        "../kasir.db",
        ":memory:",
    ] {
        assert_eq!(
            super::hardware_profile_base_dir(std::path::Path::new(db_path)),
            None,
            "relative db path {db_path:?} must not yield a profile base dir"
        );
    }
}

#[test]
fn hardware_profile_base_dir_parentless_db_path_registers_no_profile() {
    // No parent at all used to fall back to ".", reading the profile
    // from the launch directory. Refuse instead.
    for db_path in ["", "/"] {
        assert_eq!(
            super::hardware_profile_base_dir(std::path::Path::new(db_path)),
            None,
            "parentless db path {db_path:?} must not yield a profile base dir"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_unregistered_uses_the_unknown_identity() {
    // No terminal bound to this device is the normal single-terminal
    // install, and the bridge hardware doors save/read the operator's
    // profile under the literal "unknown" identity for it. Bootstrap
    // must key by the same identity or the configured printer never
    // registers.
    assert_eq!(
        super::hardware_profile_terminal_id(None),
        Some("unknown".to_string())
    );
}

#[test]
fn hardware_profile_terminal_id_registered_id_is_used_verbatim() {
    // A registered id keys exactly as the settings doors spelled it,
    // padding included: trimming here would look up a profile row no
    // door ever wrote.
    for id in ["term-1", " term-1 ", "front counter"] {
        assert_eq!(
            super::hardware_profile_terminal_id(Some(id.to_string())),
            Some(id.to_string()),
            "registered id {id:?} must key verbatim"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_blank_or_garbled_id_registers_no_profile() {
    // A present-but-blank or control-carrying id names no terminal:
    // keying by it would read the shared blank/control profile row
    // (and a "<blank>.json" file) instead of this terminal's, and
    // falling back to "unknown" would register the unregistered
    // profile's printer on a terminal that claims an identity.
    // Refuse: register no profile.
    for id in ["", "   ", "term\u{0}1", "term-1\n", "\tterm-1"] {
        assert_eq!(
            super::hardware_profile_terminal_id(Some(id.to_string())),
            None,
            "garbled id {id:?} must register no profile"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_path_shaped_id_registers_no_profile() {
    // load_profile falls back to terminal_profiles/<id>.json with the
    // id interpolated unsanitised, so a separator-shaped id escapes
    // the profile directory and could register a planted profile's
    // printer. Minted ids never carry a separator; refuse the shape.
    for id in [
        "../planted",
        "..\\planted",
        "/planted/profile",
        "a/b",
        "a\\b",
    ] {
        assert_eq!(
            super::hardware_profile_terminal_id(Some(id.to_string())),
            None,
            "path-shaped id {id:?} must register no profile"
        );
    }
}

#[test]
fn data_dir_absolute_db_path_uses_its_directory() {
    // The normal shape: resolve_db_path joins kasir.db onto the
    // absolute app data dir, and plugins/ plus store-<id>.sqlite
    // files live beside it.
    let dir = std::env::temp_dir().join("kasirmu-mobile-data-dir");
    assert!(dir.is_absolute());
    assert_eq!(super::data_dir(&dir.join("kasir.db")).unwrap(), dir);
}

#[test]
fn data_dir_relative_db_path_is_refused() {
    // A relative parent would make AppState::new load plugins from
    // ./plugins and StoreDatabaseManager create and read
    // store-<id>.sqlite relative to the launch directory: a planted
    // plugin there would run merchant-rule Lua in-process, a planted
    // store file would be opened as that store's data, and a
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
        match super::data_dir(std::path::Path::new(db_path)) {
            Err(AppError::Internal(message)) => assert!(
                message.contains("no absolute directory"),
                "refusal for {db_path:?} must name the cause, got: {message}"
            ),
            other => panic!("relative db path {db_path:?} must be refused, got {other:?}"),
        }
    }
}

#[test]
fn data_dir_parentless_db_path_is_refused() {
    // No parent at all used to fall back to ".", loading plugins and
    // placing store databases in the launch directory. Refuse instead.
    for db_path in ["", "/"] {
        assert!(
            super::data_dir(std::path::Path::new(db_path)).is_err(),
            "parentless db path {db_path:?} must not yield a data dir"
        );
    }
}

// ── Media cache dir resolution (image-download twin) ─────────────────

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
            resolve_media_cache_dir::<&str>(Some(Ok(std::path::PathBuf::from(dir)))),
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
fn resolve_session_locked_honours_refreshed_live_entry() {
    // The refresh race: the fast path saw an expired entry, another
    // thread replaced it with a live one before the write lock. The
    // locked decision must return the live session, not reject it.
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

//! Unit tests for `testing`.
//!
//! Moved out of `testing.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `testing.rs` with:
//!   `#[cfg(test)] #[path = "testing_tests.rs"] mod tests;`

use super::*;

use crate::error::BridgeError;

/// The harness constructs a real `BridgeCtx` headless, and the context's
/// session path works: an empty session map rejects an unknown token with
/// `InvalidSession` (sync — no tokio runtime needed).
#[test]
fn harness_constructs_headless_bridge_ctx() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    assert!(matches!(
        ctx.resolve_session("no-such-token"),
        Err(BridgeError::InvalidSession)
    ));
}

/// `temp_conn` returns a connection with every migration applied
/// (one `schema_migrations` row per entry in `migrations::ALL`).
#[test]
fn temp_conn_is_fully_migrated() {
    let conn = temp_conn();
    let applied: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .expect("schema_migrations table readable");
    assert_eq!(applied, migrations::ALL.len() as i64);
}

/// The pilot for the whole fixture programme: the helper's answer is derived
/// by RUNNING the load path rather than by reading `cfg!`, so it cannot drift
/// from the truth it claims — and since the 19-09-26 owner ruling that truth is
/// "the schema-seeded Free row loads in EVERY profile". This test pins it, and
/// is deliberately UNGATED: an assertion that only ran in debug is how the
/// release profile shipped unable to reach a session in the first place.
///
/// # Its blind spot, in writing
///
/// The oracle here is the helper itself, so this tripwire catches only a load
/// path that stops honouring the sentinel on a FREE-tier row. It cannot catch
/// the RULE moving, and it no longer pretends to: the profile-dependent
/// question moved to [`seeded_row_reaches_a_paid_tier`], whose oracle is
/// `cfg!(debug_assertions)` — the same predicate the product forks on
/// (`crates/kasirmu-license/src/crl.rs:194-197`, `crates/kasirmu-bridge/src/license.rs:1005`/`:1026`). That is the test
/// that goes red if someone widens the honouring rule past
/// `tier_key() == "free"`. The smallest change that would do it SILENTLY IN
/// BOTH profiles is one line in the root manifest:
/// `[profile.release] debug-assertions = true` -- the root `Cargo.toml`'s own
/// `[profile.release]` block (line 240) sets `opt-level`, `lto`, `codegen-units`,
/// `strip` and `overflow-checks`, and NOT `debug-assertions`, which compiles the
/// sentinel arm into the SHIPPED binary and
/// lets it accept `BOOTSTRAP_FREE` for ANY payload.
///
/// CI covers the release side only late: `dev-ci.yml`'s `release-bridge-test`
/// job (`cargo nextest run -p kasirmu-bridge --release`) is gated
/// `github.event_name == 'push'`, so a pull-request build skips it, and no
/// `--release` test invocation exists in `scripts/check.sh`,
/// `scripts/release/release.sh` or `scripts/run-pre-push.py`. The release-leg
/// assertions that make this vocabulary honest therefore run automatically
/// only after the push. A lane that reads a green PR build as proof the
/// release arms still hold is reading the wrong box: this file's own blind
/// spot, stated so no future reader has to rediscover it.
#[test]
fn seeded_row_loads_in_every_profile() {
    assert!(
        seeded_row_loads(),
        "the schema-seeded Free row must load in release as well as debug"
    );
}

/// The tripwire, moved onto the question that is STILL profile-dependent.
///
/// A rewritten paid tier rides the sentinel in debug (the any-payload
/// short-circuit) and must not ride it in release, or the sentinel becomes
/// a signature that mints entitlements. This is what
/// `seeded_row_loads_agrees_with_the_profile` used to carry: that name was
/// the tripwire for "someone made release accept the sentinel", and it
/// fired exactly as its doc predicted.
#[test]
fn seeded_row_reaches_a_paid_tier_agrees_with_the_profile() {
    assert_eq!(
        seeded_row_reaches_a_paid_tier(),
        cfg!(debug_assertions),
        "the helper must report what the load path did, not what cfg! claims"
    );
}

/// The fail-closed consts name the product's own projection, so they are
/// pinned to the product's own accessors rather than to remembered strings:
/// a state or tier rename is one red test here, not 73 red fixtures.
#[test]
fn fail_closed_consts_match_the_products_own_accessors() {
    assert_eq!(
        FAIL_CLOSED_STATE,
        SubscriptionLifecycleState::Unavailable.as_str()
    );
    assert_eq!(FAIL_CLOSED_TIER, SubscriptionTier::Free.tier_key());
    // `const`, not `assert!`: a runtime assertion on a const folds to
    // `assert!(true)` and pins nothing (clippy::assertions_on_constants),
    // whereas this form fails the BUILD if the const is ever flipped.
    const _: () = assert!(!FAIL_CLOSED_GATES_LOCKED, "a locked gate reads false");
}

// ── Slice 23a: testing doors — the refusal guard's own arms, builders,
// seed idempotence, exact-permission tokens, fixture isolation ──

fn s23a_signature_refusal() -> BridgeError {
    BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::InvalidSubscriptionSignature,
        message: "s23a fabricated refusal".into(),
    }
}

/// The guard is only ever CALLED from the arm where the seeded row does
/// not verify, which a healthy debug tree never takes — so without a
/// direct test its assertions are themselves unproven. A fabricated
/// signature refusal on the `free` stamp is the healthy-tree shape of
/// that call: row exists, tier matches, verdict matches, error kind
/// matches.
#[tokio::test]
async fn s23a_assert_refused_accepts_the_signature_refusal() {
    let bridge = TestBridge::new();
    assert_refused_by_the_seeded_row(&bridge, Err::<(), _>(s23a_signature_refusal()), "free").await;
}

#[tokio::test]
#[should_panic(expected = "the command must have been refused")]
async fn s23a_assert_refused_panics_when_the_command_succeeded() {
    // An Ok result in the refusal leg means the fixture fork is lying:
    // the guard must go red, not wave the success through.
    let bridge = TestBridge::new();
    assert_refused_by_the_seeded_row(&bridge, Ok::<(), BridgeError>(()), "free").await;
}

#[tokio::test]
#[should_panic(expected = "the refusal must be the propagated signature error")]
async fn s23a_assert_refused_panics_on_a_looser_failure() {
    // Any other error kind is a different bug wearing the refusal's
    // clothes; accepting it would let a broken command pass as a
    // licence refusal.
    let bridge = TestBridge::new();
    assert_refused_by_the_seeded_row(&bridge, Err::<(), _>(BridgeError::InvalidSession), "free")
        .await;
}

#[tokio::test]
#[should_panic(expected = "the tier this fixture inherits")]
async fn s23a_assert_refused_panics_on_a_tier_mismatch() {
    // The stamp the caller claims must be the stamp on the row the
    // guard reads; a mismatch is the store-vs-global re-tier trap the
    // guard exists to catch.
    let bridge = TestBridge::new();
    assert_refused_by_the_seeded_row(&bridge, Err::<(), _>(s23a_signature_refusal()), "premium")
        .await;
}

#[test]
fn s23a_seeded_row_verdict_for_tier_follows_the_stamp() {
    // `free` follows the seeded-row curve (loads in both profiles);
    // every other stamp — paid, miscased, empty — follows the paid
    // curve, because the sentinel honouring rule is an exact
    // `tier_key() == "free"` comparison.
    assert!(seeded_row_verdict_for_tier("free"));
    assert_eq!(seeded_row_verdict_for_tier("plus"), cfg!(debug_assertions));
    assert_eq!(
        seeded_row_verdict_for_tier("Free"),
        cfg!(debug_assertions),
        "the honouring rule is case-sensitive"
    );
    assert_eq!(seeded_row_verdict_for_tier(""), cfg!(debug_assertions));
}

#[test]
fn s23a_temp_conn_baseline_is_isolated_per_connection() {
    // Each fixture gets its own migrated database with the provisioned
    // baseline, and writes to one never leak into another — parallel
    // tests share nothing through the snapshot clone.
    let first = temp_conn();
    let second = temp_conn();
    for conn in [&first, &second] {
        let workspaces: i64 = conn
            .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(workspaces, 5, "the five default-* workspace instances");
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tier, "free");
    }
    first
        .execute(
            "UPDATE locations SET name = 'Renamed' WHERE id = 'default'",
            [],
        )
        .unwrap();
    let other: String = second
        .query_row("SELECT name FROM locations WHERE id = 'default'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(other, "Default Store", "fixtures must not share state");
}

#[derive(Default)]
struct S23aSink {
    events: std::sync::Mutex<Vec<&'static str>>,
}

impl crate::ctx::EventSink for S23aSink {
    fn emit(&self, event: &'static str, _payload: serde_json::Value) {
        self.events.lock().unwrap().push(event);
    }
}

#[tokio::test]
async fn s23a_builders_reach_the_ctx_and_default_matches_new() {
    // Every `with_*` builder must land on the borrowed context: a
    // builder that silently dropped its value would make the tests
    // using it exercise the default while claiming the override.
    let sink = std::sync::Arc::new(S23aSink::default());
    let bridge = TestBridge::new()
        .with_media_cache_dir("/data/kasirmu/s23a-media")
        .with_session_ttl(-5)
        .with_picker_ticket_secret(vec![7_u8; 32])
        .with_terminal_id("term-s23a")
        .with_emitter(sink.clone());
    let ctx = bridge.ctx();
    assert_eq!(
        ctx.media_cache_dir.as_deref(),
        Some(std::path::Path::new("/data/kasirmu/s23a-media"))
    );
    assert_eq!(ctx.session_ttl_seconds, -5);
    assert_eq!(ctx.picker_ticket_secret, vec![7_u8; 32]);
    assert_eq!(ctx.terminal_id().await.as_deref(), Some("term-s23a"));
    assert!(std::ptr::eq(ctx.registry, bridge.registry()));
    assert!(std::ptr::eq(ctx.db_manager, bridge.db_manager()));
    assert!(std::sync::Arc::ptr_eq(ctx.sessions, &bridge.sessions()));
    let emitter = ctx.emitter.as_ref().expect("the sink is installed");
    emitter.emit("s23a-event", serde_json::json!({}));
    assert_eq!(*sink.events.lock().unwrap(), vec!["s23a-event"]);

    // `Default` is `new()`: headless defaults, nothing pre-seeded.
    let bridge = TestBridge::default();
    let ctx = bridge.ctx();
    assert_eq!(ctx.session_ttl_seconds, TEST_SESSION_TTL_SECONDS);
    assert_eq!(ctx.media_cache_dir, None);
    assert!(ctx.emitter.is_none());
    assert_eq!(ctx.terminal_id().await, None);
    assert_eq!(ctx.picker_ticket_secret, [] as [u8; 0]);
    assert!(matches!(
        ctx.resolve_session("no-such-token"),
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn s23a_with_conn_and_db_manager_replace_the_backing_state() {
    // `with_conn` swaps the global identity DB wholesale: rows seeded
    // on the caller's connection are the rows the context reads.
    let conn = temp_conn();
    conn.execute_batch(
        "CREATE TABLE s23a_marker (value TEXT); INSERT INTO s23a_marker VALUES ('mine');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    {
        let global = bridge.ctx().lock_global().await;
        let value: String = global
            .query_row("SELECT value FROM s23a_marker", [], |r| r.get(0))
            .unwrap();
        assert_eq!(value, "mine");
    }

    // `with_db_manager` swaps the store manager: the seeded default
    // store of the caller's manager is the store the bridge opens.
    let (dir, _scratch) = unique_store_dir();
    let manager = TestBridge::seed_store_manager(StoreDatabaseManager::new(dir, migrations::ALL));
    let bridge = TestBridge::new().with_db_manager(manager);
    let store = bridge.db_manager().open_store("default").unwrap();
    let db = store.lock().unwrap();
    let name: String = db
        .query_row("SELECT name FROM locations WHERE id = 'default'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(name, "Default Store");
}

#[test]
fn s23a_with_db_manager_scratch_deletes_the_directory_on_drop() {
    // The guard rides on the bridge so the caller's store directory
    // lives exactly as long as the manager using it — and no longer.
    // A bare-path manager leaked one directory per test run.
    let (dir, scratch) = unique_store_dir();
    let manager =
        TestBridge::seed_store_manager(StoreDatabaseManager::new(dir.clone(), migrations::ALL));
    let bridge = TestBridge::new().with_db_manager_scratch(manager, scratch);
    assert!(dir.exists(), "the directory lives while the bridge does");
    drop(bridge);
    assert!(!dir.exists(), "the directory is removed with the bridge");
}

#[test]
fn s23a_seed_store_manager_is_idempotent_and_preserves_rows() {
    // Re-seeding an already-provisioned store is a no-op, not a
    // collision and not a reset: rows a test mutated stay mutated.
    let (dir, _scratch) = unique_store_dir();
    let manager = TestBridge::seed_store_manager(StoreDatabaseManager::new(dir, migrations::ALL));
    {
        let store = manager.open_store("default").unwrap();
        let db = store.lock().unwrap();
        db.execute(
            "UPDATE locations SET name = 'Renamed' WHERE id = 'default'",
            [],
        )
        .unwrap();
    }
    let manager = TestBridge::seed_store_manager(manager);
    let store = manager.open_store("default").unwrap();
    let db = store.lock().unwrap();
    let (name, locations, workspaces): (String, i64, i64) = db
        .query_row(
            "SELECT (SELECT name FROM locations WHERE id = 'default'), \
                    (SELECT COUNT(*) FROM locations), \
                    (SELECT COUNT(*) FROM workspace_instances)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(name, "Renamed", "re-seeding must not reset the store");
    assert_eq!(locations, 1);
    assert_eq!(workspaces, 5);
}

#[tokio::test]
async fn s23a_token_granting_grants_exactly_one_permission() {
    // The helper satisfies the gate, it does not bypass it: the role
    // carries only the named permission, so any other permission
    // still denies for the same session. Idempotent per permission;
    // distinct permissions get distinct tokens that coexist.
    let bridge = TestBridge::new();
    let first = bridge.token_granting("sync:manage").await;
    let again = bridge.token_granting("sync:manage").await;
    assert_eq!(first, again, "idempotent per permission");
    let other = bridge.token_granting("loyalty:manage").await;
    assert_ne!(first, other, "distinct permissions, distinct tokens");

    let ctx = bridge.ctx();
    let session = ctx.resolve_session(&first).expect("the token resolves");
    assert_eq!(session.store_id, "store-pin");
    ctx.require_session_permission(&session, "sync:manage")
        .await
        .expect("the granted permission passes the real gate");
    let denied = ctx
        .require_session_permission(&session, "loyalty:manage")
        .await
        .expect_err("an ungranted permission still denies");
    assert!(
        matches!(denied, BridgeError::PermissionDenied(_)),
        "{denied:?}"
    );
    let other_session = ctx.resolve_session(&other).expect("both tokens coexist");
    ctx.require_session_permission(&other_session, "loyalty:manage")
        .await
        .expect("the second token grants its own permission");

    // Two roles/users total: the repeat call replaced, not duplicated.
    let global = ctx.lock_global().await;
    let pins: i64 = global
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id LIKE 'user-pin-%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pins, 2);
}

#[test]
fn s23a_unique_store_dirs_are_distinct_and_guarded() {
    // Parallel bridges must never share a store directory, and the
    // guard removes its directory on drop.
    let (first, first_guard) = unique_store_dir();
    let (second, second_guard) = unique_store_dir();
    assert_ne!(first, second);
    assert!(first.exists() && second.exists());
    drop(first_guard);
    assert!(!first.exists(), "the guard deletes on drop");
    assert!(second.exists(), "the other directory is untouched");
    drop(second_guard);
    assert!(!second.exists());
}

// ── Slice 34e: the seeded-row predicates' missing-row arms ──────────

/// Both predicates collapse a missing row AND a missing table to
/// `false`: the five-cause collapse their docs warn about must never
/// read as "loads" or as a paid tier. The control pins that the same
/// seam answers the healthy truth on a seeded connection, so the
/// `false`s above are the absent row, not a broken predicate.
#[test]
fn s34e_seeded_row_predicates_fail_closed_without_a_row() {
    let conn = temp_conn();
    conn.execute(
        "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    assert!(
        !seeded_row_loads_on(&conn),
        "no row must not read as a loading row"
    );
    assert!(
        !seeded_row_reaches_a_paid_tier_on(&conn),
        "no row must never reach a paid tier"
    );

    let conn = temp_conn();
    conn.execute_batch("DROP TABLE tenant_subscription")
        .unwrap();
    assert!(
        !seeded_row_loads_on(&conn),
        "an unreadable table must not read as a loading row"
    );
    assert!(
        !seeded_row_reaches_a_paid_tier_on(&conn),
        "an unreadable table must never reach a paid tier"
    );

    let conn = temp_conn();
    assert!(seeded_row_loads_on(&conn), "the seeded row loads");
    assert_eq!(
        seeded_row_reaches_a_paid_tier_on(&conn),
        cfg!(debug_assertions),
        "the paid curve still forks on the profile"
    );
}

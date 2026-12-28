//! Source-level pins for the desktop sync commands.
//!
//! These read `sync.rs` itself rather than exercising a Tauri runtime, which
//! is how the sibling command modules pin contract-shaped properties. They
//! guard two COR-31/contract regressions that a future edit could reintroduce
//! silently. The runtime-bound sync TESTS live in the bridge
//! (`crates/kasirmu-bridge/src/sync_tests.rs`) since commit 9b14d9d0b moved the
//! `sync_tests.rs` sibling out of this shell.

use super::*;

/// COR-31: both conflict commands must build their HTTP client through the
/// bounded helper. A bare `reqwest::Client::new()` has no timeout, so a hung
/// conflict list/resolve pins the command forever and the operator's spinner
/// never clears.
#[test]
fn sync_conflict_commands_use_a_bounded_client() {
    // The conflict bodies live in the bridge since the sync deletion;
    // the bounded-client property is a property of that source now.
    let src = include_str!("../../../../crates/kasirmu-bridge/src/sync.rs");
    assert!(
        src.contains("fn bounded_conflict_client()"),
        "the conflict commands must build their client through the bounded helper",
    );
    assert!(
        src.contains(".connect_timeout(") && src.contains(".timeout("),
        "the conflict client must bound both the connect phase and the total request",
    );
    // A bare `Client::new()` used directly as the request builder is what must
    // not come back. The bounded helper fails closed (`None`) on builder
    // failure rather than falling back to a plain client; match the
    // request-builder shapes.
    assert!(
        !src.contains("reqwest::Client::new().get(")
            && !src.contains("reqwest::Client::new()\n        .post("),
        "a bare Client::new() request builder has no timeout; the conflict commands must not reintroduce it",
    );
    assert!(
        src.matches("bounded_conflict_client()").count() >= 3,
        "the helper plus its two call sites",
    );
}

/// The Wave-F adapters name a test file that MOVED OUT OF THIS SHELL.
///
/// Commit 9b14d9d0b relocated `sync_tests.rs` from this commands directory to
/// `crates/kasirmu-bridge/src/`. The adapters were kept (their `AppError`
/// return is the Wave-F extraction contract) but the `#[allow(dead_code)]`
/// comments kept pointing at the deleted sibling. Pin the corrected pointer so
/// the reference does not drift back to a path that does not exist.
#[test]
fn wave_f_adapters_point_at_the_real_test_file() {
    let src = include_str!("sync.rs");
    assert!(
        src.contains("crates/kasirmu-bridge/src/sync_tests.rs"),
        "the retained adapters must name the bridge test file their tests moved to",
    );
    assert!(
        !src.contains("sibling sync_tests.rs"),
        "the deleted sibling must not be named again",
    );
    // The sibling really is gone from this shell; if it comes back, this pin
    // should be revisited rather than silently satisfied.
    assert!(
        !std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/sync_tests.rs"
        ))
        .exists(),
        "if a local sync_tests.rs returns, update this pin to point at it",
    );
}

// ── CONFLICT-RESOLVE-STATUS: only a 404 is "someone else got there first" ──

/// The review screen turns `Ok(false)` into "This conflict was already
/// resolved elsewhere. Refreshing." Every non-2xx used to collapse into that
/// answer, so a plan gate or a server fault told the operator a still-open
/// conflict had been handled and they moved on. Only a 404 may say it.
#[test]
fn only_a_missing_row_reports_a_conflict_as_already_resolved() {
    // bool_assert_comparison: assert_eq! against a literal bool hides the
    // value in a failure diff; assert! states it directly.
    assert!(
        conflict_resolve_outcome(reqwest::StatusCode::NO_CONTENT).unwrap(),
        "a recorded resolution is a success",
    );
    assert!(conflict_resolve_outcome(reqwest::StatusCode::OK).unwrap(),);
    assert!(
        !conflict_resolve_outcome(reqwest::StatusCode::NOT_FOUND).unwrap(),
        "an unknown or already-closed row is the only false",
    );
    for status in [
        reqwest::StatusCode::FORBIDDEN,
        reqwest::StatusCode::UNAUTHORIZED,
        reqwest::StatusCode::INTERNAL_SERVER_ERROR,
        reqwest::StatusCode::BAD_GATEWAY,
        reqwest::StatusCode::CONFLICT,
    ] {
        let err = conflict_resolve_outcome(status)
            .expect_err("a refused resolution must not look like an already-resolved one");
        let rendered = err.to_string();
        assert!(
            rendered.contains(status.as_str()),
            "the error must name the HTTP status, got: {rendered}",
        );
    }
}

// ── CONFLICT-LIST-STATUS: the conflict list must not swallow a refusal ──

/// `list_sync_conflicts_scoped` used to decode the body without looking at
/// the status: a `403 plan_required` from the sync plan middleware surfaced
/// as "conflict list decode failed", which is an untyped internal error the
/// UI renders with its generic copy. The list must route through the same
/// status check as the resolve: 2xx proceeds to decode, a plan gate is the
/// typed subscription error, and every other refusal names the status.
#[test]
fn conflict_list_reports_a_refusal_by_status_not_as_a_decode_failure() {
    assert!(
        conflict_list_http_outcome(reqwest::StatusCode::OK, "{\"conflicts\":[]}").is_ok(),
        "a 2xx list response must proceed to decode",
    );
    let plan = conflict_list_http_outcome(
        reqwest::StatusCode::FORBIDDEN,
        "{\"error\":\"plan_required\"}",
    )
    .expect_err("a plan gate must not look like a decode failure");
    assert!(
        matches!(
            plan,
            kasirmu_bridge::error::BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::SubscriptionUpgradeRequired,
                ..
            }
        ),
        "403 plan_required must be the typed subscription error, got: {plan:?}",
    );
    for status in [
        reqwest::StatusCode::FORBIDDEN,
        reqwest::StatusCode::UNAUTHORIZED,
        reqwest::StatusCode::INTERNAL_SERVER_ERROR,
        reqwest::StatusCode::BAD_GATEWAY,
    ] {
        let err = conflict_list_http_outcome(status, "{}")
            .expect_err("a refusal must not look like a decode failure");
        let rendered = err.to_string();
        assert!(
            rendered.contains(status.as_str()),
            "the error must name the HTTP status, got: {rendered}",
        );
    }
}

/// Gate-debt slice 3: `pg_sync_status_scoped` is shell-local (the daemon
/// handle lives on `AppState`, outside the bridge), so its gate lives
/// here like the start/stop pair. The status DTO names the PG host,
/// database and dead-letter counts — sync infrastructure, not a session
/// read — so a session without `SYNC_MANAGE` must be refused with the
/// typed permission error, while a manager-tier session still reads it.
#[tokio::test]
async fn pg_sync_status_requires_sync_manage() {
    use kasirmu_core::db::Store;
    use kasirmu_core::session::SessionContext;
    use tauri::Manager as _;

    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-no-sync', 'No Sync', 'No sync permission', '[]', '2026-12-28T00:00:00.000Z', '2026-12-28T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner-pg', 'owner-pg', 'hash', 'Owner', 'role-owner', 1, '2026-12-28T00:00:00.000Z', '2026-12-28T00:00:00.000Z'),
                ('user-cashier-pg', 'cashier-pg', 'hash', 'Cashier', 'role-no-sync', 1, '2026-12-28T00:00:00.000Z', '2026-12-28T00:00:00.000Z');",
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    for (token, user_id, role_id) in [
        ("token-owner-pg", "user-owner-pg", "role-owner"),
        ("token-cashier-pg", "user-cashier-pg", "role-no-sync"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user_id.into(),
                role_id.into(),
                "term-pg".into(),
                "store-1".into(),
                "inst-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state = app.state::<AppState>();

    let denied = pg_sync_status_scoped("token-cashier-pg".into(), state.clone()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "a session without SYNC_MANAGE must not read PG sync status, got {denied:?}",
    );
    let allowed = pg_sync_status_scoped("token-owner-pg".into(), state.clone()).await;
    assert!(
        allowed.is_ok(),
        "a SYNC_MANAGE session must still read PG sync status, got {allowed:?}",
    );
}

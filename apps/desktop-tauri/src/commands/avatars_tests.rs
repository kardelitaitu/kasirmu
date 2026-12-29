//! Door-level tests for the mobile avatar shims.
//!
//! The bridge owns the permission rule and the ingest (pinned in
//! `crates/kasirmu-bridge/src/avatars_tests.rs`, including the accepted
//! set/read/clear roundtrip through the content store). These cases prove
//! the tablet doors themselves: each resolves its session against the
//! GLOBAL identity DB, maps the bridge answer and refusal back across IPC,
//! and — for `set_avatar_scoped` — refuses with the shim's own
//! media-root error in the headless context, where `AppState` holds no app
//! handle to resolve `app_cache_dir()` from. That refusal is the one piece
//! of logic this shell adds, so it is pinned here rather than assumed.

use super::*;

use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-avatar-owner";
const MANAGER: &str = "tok-avatar-manager";
const CASHIER: &str = "tok-avatar-cashier";
const HASH: &str = "0123456789abcdef";

/// Give `user_id` an organization-scoped assignment: every branch when
/// `branches_all`, else exactly `branches`; all workspaces either way.
/// Mirrors the bridge avatar fixtures so `staff:update` reach means the
/// same thing on both sides of the shim.
fn scope_to(
    conn: &rusqlite::Connection,
    user_id: &str,
    role_id: &str,
    branches_all: bool,
    branches: &[&str],
) {
    kasirmu_core::Store::new(conn)
        .set_assignment(
            user_id,
            role_id,
            &AssignmentSpec {
                scope_mode: if branches_all {
                    ScopeMode::Global
                } else {
                    ScopeMode::Scoped
                },
                branches_all,
                branches: branches.iter().map(|b| (*b).to_string()).collect(),
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Organization,
                scope_id: None,
            },
        )
        .unwrap();
}

/// Global identity DB with an owner, a manager (`staff:update` preset), a
/// cashier holding no staff grant, and an outsider assigned only to
/// store-b; sessions for the first three on store-a.
fn avatar_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    avatar_app_with_media(None)
}

/// Same fixture, optionally carrying the media root startup would inject so a
/// set can reach the ingest instead of refusing at the shim.
fn avatar_app_with_media(
    media_cache_dir: Option<std::path::PathBuf>,
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]',
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',    'owner',    'hash', 'Owner',    'role-owner',   1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-manager',  'manager',  'hash', 'Manager',  'role-manager', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-cashier',  'cashier',  'hash', 'Cashier',  'role-lite',    1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-outsider', 'outsider', 'hash', 'Outsider', 'role-lite',    1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        scope_to(&conn, "user-owner", "role-owner", true, &[]);
        scope_to(&conn, "user-manager", "role-manager", false, &["store-a"]);
        scope_to(&conn, "user-cashier", "role-lite", false, &["store-a"]);
        scope_to(&conn, "user-outsider", "role-lite", false, &["store-b"]);
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    state.media_cache_dir = media_cache_dir;
    for (token, user, role) in [
        (OWNER, "user-owner", "role-owner"),
        (MANAGER, "user-manager", "role-manager"),
        (CASHIER, "user-cashier", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-avatar".to_string(),
                "store-a".to_string(),
                "inst-avatar".to_string(),
                "store-pos".to_string(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

/// Seed (or mutate) a user row directly in the global identity DB the
/// doors read, e.g. a stored avatar hash or a trash stamp.
async fn seed_user(app: &tauri::App<tauri::test::MockRuntime>, sql: &str) {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    db.execute(sql, []).unwrap();
}

async fn stored_avatar(
    app: &tauri::App<tauri::test::MockRuntime>,
    user_id: &str,
) -> Option<String> {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    db.query_row("SELECT avatar FROM users WHERE id = ?1", [user_id], |r| {
        r.get(0)
    })
    .unwrap()
}

#[tokio::test]
async fn own_avatar_reads_none_then_the_stored_hash_then_none_after_self_clear() {
    // The sidebar lifecycle through the tablet doors: no photo is the
    // honest `None` (initials fallback), a stored hash reads back for the
    // session user only, and a cashier with no staff grant may clear
    // their own face.
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();

    assert_eq!(
        get_own_avatar_scoped(CASHIER.into(), state.clone())
            .await
            .unwrap(),
        None,
        "no photo set reads None, not an error"
    );

    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-cashier'",
    )
    .await;
    assert_eq!(
        get_own_avatar_scoped(CASHIER.into(), state.clone())
            .await
            .unwrap()
            .as_deref(),
        Some(HASH),
        "the read returns the session user's stored hash"
    );
    assert_eq!(
        get_own_avatar_scoped(MANAGER.into(), state.clone())
            .await
            .unwrap(),
        None,
        "the subject is always the caller — there is no id to forge"
    );

    clear_avatar_scoped(CASHIER.into(), "user-cashier".into(), state.clone())
        .await
        .expect("self-clear needs no staff:update grant");
    assert_eq!(
        get_own_avatar_scoped(CASHIER.into(), state).await.unwrap(),
        None,
        "clearing returns the user to the initials fallback"
    );
}

#[tokio::test]
async fn writing_another_users_avatar_without_staff_update_is_refused_and_persists_nothing() {
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();
    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-manager'",
    )
    .await;

    let err = clear_avatar_scoped(CASHIER.into(), "user-manager".into(), state)
        .await
        .expect_err("role-lite holds no staff:update");
    assert!(
        matches!(err, AppError::PermissionDenied(_)),
        "expected PermissionDenied across IPC, got {err:?}"
    );
    assert_eq!(
        stored_avatar(&app, "user-manager").await.as_deref(),
        Some(HASH),
        "the refused write must leave the stored hash untouched"
    );
}

#[tokio::test]
async fn a_manager_with_staff_update_may_clear_another_users_avatar_within_reach() {
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();
    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-cashier'",
    )
    .await;

    clear_avatar_scoped(MANAGER.into(), "user-cashier".into(), state)
        .await
        .expect("the Manager preset grants staff:update and store-a is in reach");
    assert_eq!(stored_avatar(&app, "user-cashier").await, None);
}

#[tokio::test]
async fn staff_update_does_not_reach_an_avatar_outside_the_managers_branches() {
    // H3 reach through the tablet door: store-a's manager must not deface
    // or clear a store-b-only user's avatar.
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();
    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-outsider'",
    )
    .await;

    let err = clear_avatar_scoped(MANAGER.into(), "user-outsider".into(), state)
        .await
        .expect_err("the outsider is outside the manager's staff reach");
    assert!(
        matches!(err, AppError::PermissionDenied(_)),
        "expected PermissionDenied across IPC, got {err:?}"
    );
    assert_eq!(
        stored_avatar(&app, "user-outsider").await.as_deref(),
        Some(HASH),
        "the out-of-reach avatar must survive the refused write"
    );
}

#[tokio::test]
async fn an_unknown_token_is_refused_at_the_read_and_clear_doors() {
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();

    let read = get_own_avatar_scoped("no-such-token".into(), state.clone()).await;
    assert!(
        matches!(read, Err(AppError::InvalidSession)),
        "unknown token must not read an avatar, got {read:?}"
    );
    let cleared = clear_avatar_scoped("no-such-token".into(), "user-cashier".into(), state).await;
    assert!(
        matches!(cleared, Err(AppError::InvalidSession)),
        "unknown token must not clear an avatar, got {cleared:?}"
    );
}

#[tokio::test]
async fn a_trashed_but_active_holder_cannot_read_or_clear_through_the_tablet_doors() {
    // The trashed-but-active class: the session predates the trash and
    // `is_active` is still 1, so only the live-roster check stops it.
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();
    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef',
         deleted_at = '2026-01-02T00:00:00.000Z' WHERE id = 'user-cashier'",
    )
    .await;

    let read = get_own_avatar_scoped(CASHIER.into(), state.clone()).await;
    assert!(
        matches!(read, Err(AppError::InvalidSession)),
        "a trashed holder reads nothing, got {read:?}"
    );
    // Self-clear answers NotFound: the target is off the live roster, as
    // through update_staff_scoped, so the tombstoned row is never written.
    let cleared = clear_avatar_scoped(CASHIER.into(), "user-cashier".into(), state).await;
    assert!(
        matches!(
            cleared,
            Err(AppError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "a trashed user must not clear their own avatar, got {cleared:?}"
    );
    assert_eq!(
        stored_avatar(&app, "user-cashier").await.as_deref(),
        Some(HASH),
        "the hash a restore should keep must survive"
    );
}

#[tokio::test]
async fn clearing_a_missing_or_blank_target_is_refused() {
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();

    let ghost = clear_avatar_scoped(OWNER.into(), "user-ghost".into(), state.clone()).await;
    assert!(
        matches!(
            ghost,
            Err(AppError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "a write to a user who does not exist is NotFound, got {ghost:?}"
    );
    for blank in ["", "   "] {
        let err = clear_avatar_scoped(OWNER.into(), blank.into(), state.clone()).await;
        assert!(
            err.is_err(),
            "blank user_id {blank:?} must be refused, got {err:?}"
        );
    }
}

#[tokio::test]
async fn set_avatar_without_a_media_root_refuses_in_the_shim_and_persists_nothing() {
    // Headless `AppState` holds no app handle, so `bridge_ctx()` resolves
    // no media root and the shim must refuse before the bridge ingest —
    // for a self-write and for a granted cross-user write alike — rather
    // than ingesting into a guessed directory. The accepted-write path
    // (real root, transcode, hash) is pinned by the bridge roundtrip.
    let (app, _dir) = avatar_app();
    let state = app.state::<AppState>();
    seed_user(
        &app,
        "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-cashier'",
    )
    .await;

    for (token, target) in [(CASHIER, "user-cashier"), (MANAGER, "user-cashier")] {
        let err = set_avatar_scoped(
            token.into(),
            target.into(),
            "/nonexistent/face.png".into(),
            state.clone(),
        )
        .await
        .expect_err("no media root must refuse the set");
        assert!(
            matches!(&err, AppError::Internal(msg) if msg.contains("media root unavailable")),
            "expected the shim media-root refusal, got {err:?}"
        );
    }
    assert_eq!(
        stored_avatar(&app, "user-cashier").await.as_deref(),
        Some(HASH),
        "a refused set must leave the stored hash untouched"
    );
}
/// With the media root startup would inject, `set_avatar_scoped` reaches the
/// ingest instead of refusing: a real PNG is transcoded, content-addressed,
/// stored under that root, and the returned hash lands in `users.avatar`.
/// The clear door then removes the column, and a granted manager may write
/// another user's photo through the same root.
#[tokio::test]
async fn a_media_root_lets_the_set_ingest_a_real_png_and_the_clear_remove_it() {
    let media_root_holder = tempdir();
    let media_root = media_root_holder.path().join("media");
    let (app, dir) = avatar_app_with_media(Some(media_root.clone()));
    let source = dir.path().join("face.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 50, 50, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source png");
    let state = app.state::<AppState>();

    // Self-write: no grant needed, and the returned hash is what is stored.
    let hash = set_avatar_scoped(
        CASHIER.into(),
        "user-cashier".into(),
        source.display().to_string(),
        state.clone(),
    )
    .await
    .expect("a real media root must accept the set");
    assert!(!hash.is_empty(), "the set must answer the content hash");
    assert_eq!(
        stored_avatar(&app, "user-cashier").await.as_deref(),
        Some(hash.as_str())
    );
    // The content store may nest by prefix; walk the injected root rather
    // than assuming a flat layout.
    let mut pending = vec![media_root.clone()];
    let mut found = false;
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("media root must exist after ingest") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains(&hash))
            {
                found = true;
            }
        }
    }
    assert!(
        found,
        "the ingested bytes must live under the injected root"
    );

    // A granted manager may write the cashier's photo through the same root.
    let manager_hash = set_avatar_scoped(
        MANAGER.into(),
        "user-cashier".into(),
        source.display().to_string(),
        state.clone(),
    )
    .await
    .expect("staff:update must reach the cashier");
    assert_eq!(
        manager_hash, hash,
        "the same bytes are the same content hash"
    );

    // Clearing removes the column; reading it back answers None.
    clear_avatar_scoped(CASHIER.into(), "user-cashier".into(), state.clone())
        .await
        .expect("a self-clear must succeed");
    assert_eq!(stored_avatar(&app, "user-cashier").await, None);
}

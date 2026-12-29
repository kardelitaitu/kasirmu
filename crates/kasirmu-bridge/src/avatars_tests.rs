//! Tests for the avatar command bodies (`avatars.rs`).
//!
//! The subject under test is the PERMISSION RULE and the store write, not the
//! ingest: the ingest is `products_images::ingest_to_store`, already covered by
//! `products_images_tests.rs`. Every denial case here therefore runs the gate
//! and stops — `require_avatar_write` is called BEFORE the source path is
//! touched, which is what lets a denial be asserted against a path that does
//! not exist. That ordering is itself pinned below, because a future refactor
//! that ingests first would still pass every denial case while burning a
//! transcode on a caller who is about to be refused.
//!
//! Harness: `TestBridge::new().with_conn(temp_conn())` plus a session minted
//! into `bridge.sessions()` — the same shape `staff_tests.rs` uses for the same
//! `staff:update` gate, so the two agree on what that grant means.

use super::*;
use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

/// A fully migrated in-memory DB carrying the default role presets plus an
/// owner, a manager, a cashier and an outsider, wired to a `TestBridge`
/// whose session map holds `token` for `user_id`.
///
/// Assignments mirror the H3 staff-reach fixtures: the manager and cashier
/// are scoped to `store-a`, the outsider to `store-b`, the owner org-wide.
///
/// `role-manager` is a preset that grants `staff:update`. `role-lite` is
/// hand-rolled as `["sales:view"]` so the cashier holds NONE of the grants this
/// module gates on — asserting a denial against a role that merely lacks one
/// permission would not prove the gate reads the right one.
fn avatar_state(token: &str, user_id: &str, role_id: &str) -> TestBridge {
    let conn = temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',   'owner',   'hash', 'Owner',   'role-owner',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-outsider','outsider','hash', 'Outsider','role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        scope_to(&conn, "user-owner", "role-owner", true, &[]);
        scope_to(&conn, "user-manager", "role-manager", false, &["store-a"]);
        scope_to(&conn, "user-cashier", "role-lite", false, &["store-a"]);
        scope_to(&conn, "user-outsider", "role-lite", false, &["store-b"]);
    }
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

/// Give `user_id` an organization-scoped assignment: every branch when
/// `branches_all`, else exactly `branches`; all workspaces either way.
fn scope_to(
    conn: &rusqlite::Connection,
    user_id: &str,
    role_id: &str,
    branches_all: bool,
    branches: &[&str],
) {
    Store::new(conn)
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

#[tokio::test]
async fn a_cashier_may_clear_their_own_avatar_without_any_grant() {
    // The whole reason `require_avatar_write` has a self-write arm: a cashier
    // owns their own face and holds no staff grant.
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();
    clear_avatar_scoped(&ctx, "cashier-token", "user-cashier")
        .await
        .expect("self-write must not require staff:update");
}

#[tokio::test]
async fn a_cashier_may_not_write_someone_elses_avatar() {
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();
    let result = clear_avatar_scoped(&ctx, "cashier-token", "user-manager").await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "role-lite lacks staff:update, so editing the manager's photo must be refused; got {result:?}"
    );
}

#[tokio::test]
async fn a_manager_may_write_someone_elses_avatar() {
    // The manager half of the same rule — the staff drawer's path.
    let bridge = avatar_state("manager-token", "user-manager", "role-manager");
    let ctx = bridge.ctx();
    clear_avatar_scoped(&ctx, "manager-token", "user-cashier")
        .await
        .expect("the Manager preset grants staff:update");
}

#[tokio::test]
async fn the_gate_runs_before_the_source_path_is_read() {
    // Ordering, not just outcome: the refusal must arrive without the ingest
    // ever touching the filesystem. Asserted by naming a source path that does
    // not exist — if the ingest ran first this would be an Invalid ingest
    // error instead of a denial, and every denial case above would be a
    // lie about what the gate protects.
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();
    let result = set_avatar_scoped(
        &ctx,
        "cashier-token",
        "user-manager",
        "/nonexistent/face.png",
        std::path::Path::new("/nonexistent"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "expected the permission gate before the ingest, got {result:?}"
    );
}

#[tokio::test]
async fn an_unknown_token_is_an_invalid_session() {
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();
    assert!(
        matches!(
            get_own_avatar_scoped(&ctx, "no-such-token").await,
            Err(BridgeError::InvalidSession)
        ),
        "the read path must reject an unknown token"
    );
    assert!(
        matches!(
            clear_avatar_scoped(&ctx, "no-such-token", "user-cashier").await,
            Err(BridgeError::InvalidSession)
        ),
        "the write path must reject an unknown token"
    );
}

#[tokio::test]
async fn a_write_to_a_user_who_does_not_exist_is_not_found() {
    // The gate passes for the org-global owner, so the UPDATE is the thing
    // that has to notice the missing row — a silent success here would mean
    // the write is not conditional on the user existing. (A restricted
    // manager gets the scope refusal for a ghost instead: existence of an
    // out-of-reach account is never disclosed, as on the staff doors.)
    let bridge = avatar_state("owner-token", "user-owner", "role-owner");
    let ctx = bridge.ctx();
    let result = clear_avatar_scoped(&ctx, "owner-token", "user-ghost").await;
    assert!(
        matches!(
            result,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "expected NotFound from the UPDATE, got {result:?}"
    );
}

#[tokio::test]
async fn set_then_read_then_clear_roundtrips_through_the_content_store() {
    // The media root is created and consumed inside this one test body, so a
    // `ScratchDir` guard is the right shape: Drop removes it when the test
    // ends. `tempfile::tempdir()` resolves to `C:\WINDOWS\TEMP` on this
    // project's Windows machines, where an ordinary user can create but not
    // delete -- so every run left the transcoded image behind. `dir.path()`
    // is still read throughout the body, which is exactly what the guard
    // guarantees: it outlives every use below.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-avatar-media");
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();

    assert_eq!(
        get_own_avatar_scoped(&ctx, "cashier-token").await.unwrap(),
        None,
        "a user with no photo reads NULL — the renderer's initials fallback — not an empty string"
    );

    let source = dir.path().join("face.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 50, 50, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source png");

    let hash = set_avatar_scoped(
        &ctx,
        "cashier-token",
        "user-cashier",
        source.to_str().expect("utf-8 temp path"),
        dir.path(),
    )
    .await
    .expect("a self-write of a real image succeeds");

    assert_eq!(hash.len(), 16, "the avatar hash is 16 hex chars: {hash}");
    assert!(
        dir.path()
            .join("images")
            .join(format!("{hash}.webp"))
            .is_file(),
        "the transcode must land in the SHARED content-addressed store, \
         which is what lets ProductThumb resolve an avatar and a product photo \
         through one code path"
    );

    assert_eq!(
        get_own_avatar_scoped(&ctx, "cashier-token")
            .await
            .unwrap()
            .as_deref(),
        Some(hash.as_str()),
        "the read path must return what the write stored"
    );

    clear_avatar_scoped(&ctx, "cashier-token", "user-cashier")
        .await
        .unwrap();
    assert_eq!(
        get_own_avatar_scoped(&ctx, "cashier-token").await.unwrap(),
        None,
        "clearing returns the user to the initials fallback"
    );
}

#[tokio::test]
async fn a_branch_manager_may_not_write_an_avatar_outside_their_staff_reach() {
    // H3 reach, the same rule `update_staff_scoped` enforces: holding
    // `staff:update` in store-a must not let a manager deface or clear the
    // avatar of a user assigned only to store-b. The refusal must also run
    // before the ingest, and the stored hash must survive both attempts.
    let bridge = avatar_state("manager-token", "user-manager", "role-manager");
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET avatar = '0123456789abcdef' WHERE id = 'user-outsider'",
            [],
        )
        .unwrap();
    }

    let cleared = clear_avatar_scoped(&ctx, "manager-token", "user-outsider").await;
    assert!(
        matches!(cleared, Err(BridgeError::PermissionDenied(_))),
        "an out-of-reach clear must be refused; got {cleared:?}"
    );
    let set = set_avatar_scoped(
        &ctx,
        "manager-token",
        "user-outsider",
        "/nonexistent/face.png",
        std::path::Path::new("/nonexistent"),
    )
    .await;
    assert!(
        matches!(set, Err(BridgeError::PermissionDenied(_))),
        "an out-of-reach set must be refused before the ingest; got {set:?}"
    );

    let db = ctx.lock_global().await;
    let avatar: Option<String> = db
        .query_row(
            "SELECT avatar FROM users WHERE id = 'user-outsider'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        avatar.as_deref(),
        Some("0123456789abcdef"),
        "the outsider avatar must survive both refused writes"
    );
}

#[tokio::test]
async fn a_trashed_users_avatar_cannot_be_written_or_cleared() {
    // A trashed account is off the live roster: `update_staff_scoped`
    // answers NotFound for it (its write carries `deleted_at IS NULL`), so
    // the avatar door must not keep writing the tombstoned identity row —
    // a photo set while trashed would surface if the account is restored,
    // and a clear would destroy the stored hash the restore should keep.
    // Both arms: another user with `staff:update` reach, and the trashed
    // user themself through a session minted before the trash.
    let bridge = avatar_state("owner-token", "user-owner", "role-owner");
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET avatar = '0123456789abcdef', \
             deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = 'user-cashier'",
            [],
        )
        .unwrap();
    }

    let cleared = clear_avatar_scoped(&ctx, "owner-token", "user-cashier").await;
    assert!(
        matches!(
            cleared,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "clearing a trashed user's avatar must answer NotFound; got {cleared:?}"
    );
    // The refusal must also run before the ingest, like the permission
    // gate: a nonexistent source path must not turn it into an ingest error.
    let set = set_avatar_scoped(
        &ctx,
        "owner-token",
        "user-cashier",
        "/nonexistent/face.png",
        std::path::Path::new("/nonexistent"),
    )
    .await;
    assert!(
        matches!(
            set,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "setting a trashed user's avatar must answer NotFound before the ingest; got {set:?}"
    );

    let db = ctx.lock_global().await;
    let avatar: Option<String> = db
        .query_row(
            "SELECT avatar FROM users WHERE id = 'user-cashier'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        avatar.as_deref(),
        Some("0123456789abcdef"),
        "the trashed user's avatar must survive both refused writes"
    );
    drop(db);

    // Self arm: the session predates the trash, so the self-write shortcut
    // must not bypass the live-roster check.
    let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' \
             WHERE id = 'user-cashier'",
            [],
        )
        .unwrap();
    }
    let cleared = clear_avatar_scoped(&ctx, "cashier-token", "user-cashier").await;
    assert!(
        matches!(
            cleared,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "a trashed user must not clear their own avatar; got {cleared:?}"
    );
}

#[tokio::test]
async fn dead_holders_cannot_read_or_write_avatars() {
    // A session minted before deactivation/trash must not keep acting:
    // own_prefs refuses both dead states with InvalidSession, and the
    // avatar doors are the same session-only shape. The target rule is
    // unchanged: a live manager may still clear a merely deactivated
    // target's avatar (editable, as through update_staff_scoped).
    for dead in ["is_active = 0", "deleted_at = '2026-07-31T00:00:00.000Z'"] {
        let bridge = avatar_state("cashier-token", "user-cashier", "role-lite");
        let ctx = bridge.ctx();
        {
            let db = ctx.lock_global().await;
            db.execute(
                &format!(
                    "UPDATE users SET avatar = '0123456789abcdef', {dead} WHERE id = 'user-cashier'"
                ),
                [],
            )
            .unwrap();
        }
        let read = get_own_avatar_scoped(&ctx, "cashier-token").await;
        assert!(
            matches!(read, Err(BridgeError::InvalidSession)),
            "dead holder ({dead}) must not read own avatar; got {read:?}"
        );
        if dead.starts_with("is_active") {
            // Trashed self-write already answers NotFound (target rule,
            // pinned above); the deactivated arm is the new refusal.
            let cleared = clear_avatar_scoped(&ctx, "cashier-token", "user-cashier").await;
            assert!(
                matches!(cleared, Err(BridgeError::InvalidSession)),
                "deactivated holder must not clear own avatar; got {cleared:?}"
            );
            let set = set_avatar_scoped(
                &ctx,
                "cashier-token",
                "user-cashier",
                "/nonexistent/face.png",
                std::path::Path::new("/nonexistent"),
            )
            .await;
            assert!(
                matches!(set, Err(BridgeError::InvalidSession)),
                "deactivated holder must not set own avatar before ingest; got {set:?}"
            );
            let db = ctx.lock_global().await;
            let avatar: Option<String> = db
                .query_row(
                    "SELECT avatar FROM users WHERE id = 'user-cashier'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                avatar.as_deref(),
                Some("0123456789abcdef"),
                "refused writes must leave the stored avatar untouched"
            );
        }
    }

    // Live control + target rule: live manager clears a deactivated
    // target, and the live holder read still works.
    let bridge = avatar_state("manager-token", "user-manager", "role-manager");
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET avatar = '0123456789abcdef', is_active = 0 \
             WHERE id = 'user-cashier'",
            [],
        )
        .unwrap();
    }
    clear_avatar_scoped(&ctx, "manager-token", "user-cashier")
        .await
        .expect("a live manager may clear a deactivated target's avatar");
    assert_eq!(
        get_own_avatar_scoped(&ctx, "manager-token").await.unwrap(),
        None,
        "live holder read still works"
    );
}

//! Command-level tests for the C8 S5a restore IPC surface
//! (`apps/desktop-tauri/src/commands/data.rs`).
//!
//! The three wrappers are what make the restore feature reachable from the
//! app at all: before S5a, `list_restore_candidates` / `restore_prepare` /
//! `restore_status` were registered nowhere, so only the CLI could restore
//! (runbook §11.2). These tests pin the GATE, which is the part of the slice
//! that is not just plumbing: `restore_prepare` writes the request file the
//! boot consumer promotes, so it must require `SETTINGS_EDIT` rather than
//! trust the renderer.
//!
//! The bridge's own body is tested in `crates/kasirmu-bridge/src/data_tests.rs`
//! and is not re-tested here — these assert the wrapper's gate and the
//! read/write permission split, driven through the real `#[tauri::command]`
//! functions.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

/// A state whose global identity DB has roles seeded and one user per role.
///
/// The two roles are the DISCRIMINATOR: `role-owner` carries `*` (so it holds
/// `SETTINGS_EDIT`), while `role-auditor` is the read-only preset that grants
/// `SETTINGS_READ` but deliberately NOT `SETTINGS_EDIT`. That is exactly the
/// asymmetry these tests must separate — being able to see that a restore is
/// pending must not confer the right to request one. Both are real
/// `ROLE_PRESETS` rows, so `users.role_id` satisfies its FK.
fn state_with_users() -> (AppState, String, String) {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-auditor', 'auditor', 'hash', 'Auditor', 'role-auditor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    (
        AppState::for_test_with_conn(conn),
        "user-owner".into(),
        "user-auditor".into(),
    )
}

/// Mint a session for `user_id` on `state` and return its token.
fn session_for(state: &AppState, user_id: &str, role_id: &str) -> String {
    let token = format!("token-{user_id}");
    let mut sessions = state.session_store.write().unwrap();
    sessions.insert(
        token.clone(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            format!("term-{user_id}"),
            "store-1".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    token
}

// ── restore_prepare: the write door ──────────────────────────────

/// A session WITHOUT `SETTINGS_EDIT` is refused. This is the discriminating
/// case: the command writes the file that replaces the database on the next
/// boot, so a cashier must not reach it.
#[tokio::test]
async fn restore_prepare_refuses_a_session_without_settings_edit() {
    let (state, _owner, auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let token = session_for(st.inner(), &auditor, "role-auditor");

    let err = restore_prepare(
        token,
        RestorePrepareArgs {
            candidate_path: "/data/kasirmu/whatever.db".into(),
            confirm_store_name: "whatever".into(),
        },
        st,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::PermissionDenied(_)),
        "a session without SETTINGS_EDIT must be refused at the wrapper, got {err:?}"
    );
}

/// A session that DOES carry `SETTINGS_EDIT` passes the gate and reaches the
/// bridge body. The candidate is bogus, so the bridge refuses it on its own
/// merits — which is the proof the gate let the call through rather than
/// short-circuiting on the permission.
#[tokio::test]
async fn restore_prepare_admits_a_session_with_settings_edit() {
    let (state, owner, _auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let token = session_for(st.inner(), &owner, "role-owner");

    let err = restore_prepare(
        token,
        RestorePrepareArgs {
            candidate_path: "/data/kasirmu/does-not-exist.db".into(),
            confirm_store_name: "whatever".into(),
        },
        st,
    )
    .await
    .unwrap_err();
    assert!(
        !matches!(err, AppError::PermissionDenied(_)),
        "the owner carries SETTINGS_EDIT and must clear the wrapper gate, got {err:?}"
    );
}

// ── the two reads: SETTINGS_READ, never SETTINGS_EDIT ────────────

/// `restore_status` is refused without a session at all — it is registered, so
/// it is a renderer-reachable door and must not be open.
#[tokio::test]
async fn restore_status_refuses_an_unknown_session() {
    let (state, _owner, _auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();

    let err = restore_status("no-such-token".into(), st)
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::InvalidSession),
        "an unauthenticated call must be refused, got {err:?}"
    );
}

/// The read commands are gated on `SETTINGS_READ`, which the narrow cashier
/// role holds — so the READ half works for a session that must NOT be able to
/// request a restore. That asymmetry is the point of the split.
#[tokio::test]
async fn restore_status_is_readable_without_the_write_permission() {
    let (state, _owner, auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let token = session_for(st.inner(), &auditor, "role-auditor");

    // The cashier must NOT hold the write permission — asserted through the
    // SAME gate the wrapper uses, so the fixture's meaning is the gate's.
    let session = st.inner().resolve_session(&token).unwrap();
    assert!(
        require_permission_for_session(st.inner(), &session, permissions::SETTINGS_EDIT)
            .await
            .is_err(),
        "the fixture is only meaningful if this session lacks SETTINGS_EDIT"
    );

    // ...and must still be able to READ whether a restore is pending.
    let status = restore_status(token, st).await.unwrap();
    assert!(!status.pending, "no request file exists in a fresh state");
}

/// `list_restore_candidates` is gated the same way and returns the generations
/// it finds. A fresh state has none, and the read must still succeed — an
/// empty list is a legitimate answer, not an error.
#[tokio::test]
async fn list_restore_candidates_is_reachable_and_reports_none() {
    let (state, owner, _auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let token = session_for(st.inner(), &owner, "role-owner");

    let listed = list_restore_candidates(token, st).await.unwrap();
    assert!(
        listed.candidates.is_empty(),
        "a fresh install has no backup generations, got {:?}",
        listed.candidates
    );
}

/// `list_restore_candidates` refuses an unknown session too — both reads are
/// doors, and neither is ungated.
#[tokio::test]
async fn list_restore_candidates_refuses_an_unknown_session() {
    let (state, _owner, _auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();

    let err = list_restore_candidates("no-such-token".into(), st)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidSession), "got {err:?}");
}

// ── Export / import / backup doors (desktop port) ─────────────────

fn export_args(output: &str) -> ExportDataArgs {
    ExportDataArgs {
        types: vec!["sales".into()],
        password: "correct horse battery staple".into(),
        output_path: output.into(),
        date_from: None,
        date_to: None,
    }
}

#[tokio::test]
async fn backup_status_is_readable_and_the_export_doors_need_their_permissions() {
    let (state, _owner_id, _auditor_id) = state_with_users();
    let app = {
        let mut s = state;
        s.db_path = std::path::PathBuf::from("/nonexistent/kasirmu.db");
        tauri::test::mock_builder()
            .manage(s)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    };
    let owner = session_for(app.state::<AppState>().inner(), "user-owner", "role-owner");
    let lite = session_for(
        app.state::<AppState>().inner(),
        "user-auditor",
        "role-auditor",
    );

    let status = get_backup_status_scoped(owner.clone(), app.state())
        .await
        .unwrap();
    // DbPath is deliberately absent from the DTO (M-7), so the farthest this
    // fixture can assert is that an absent database reports no backup at all.
    assert!(status.last_backup.is_none());
    assert!(status.last_backup_size.is_none());

    let dir = kasirmu_test_support::tempdir();
    let out = dir.path().join("export.zip").to_string_lossy().to_string();
    export_data(owner.clone(), export_args(&out), app.state())
        .await
        .expect("the owner holds data:export and exports the store");
    let refused = export_data(lite.clone(), export_args(&out), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );

    let preview = import_preview(
        lite.clone(),
        ImportPreviewArgs {
            file_path: "/nonexistent/backup.kasirmu".into(),
            password: "pw".into(),
        },
        app.state(),
    )
    .await;
    assert!(
        matches!(preview, Err(AppError::PermissionDenied(_))),
        "{preview:?}"
    );

    let imported = import_data(
        lite.clone(),
        ImportDataArgs {
            file_path: "/nonexistent/backup.kasirmu".into(),
            password: "pw".into(),
        },
        app.state(),
    )
    .await;
    assert!(
        matches!(imported, Err(AppError::PermissionDenied(_))),
        "{imported:?}"
    );

    let backup = create_backup_scoped(lite.clone(), app.state()).await;
    assert!(
        matches!(backup, Err(AppError::PermissionDenied(_))),
        "{backup:?}"
    );

    let ghost = get_backup_status_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

#[tokio::test]
async fn export_without_session_is_local_only_and_typed() {
    let (state, _owner, _lite) = state_with_users();
    let dir = kasirmu_test_support::tempdir();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let out = dir.path().join("export.zip").to_string_lossy().to_string();
    let exported = export_data_without_session(export_args(&out), app.state()).await;
    // The session-free twin is deliberately NOT a general escape hatch: an
    // install that is neither revoked nor trialled-out is told to sign in and
    // use the gated export, which is the refusal this fixture can prove.
    assert!(
        matches!(&exported, Err(AppError::Invalid(message)) if message.contains("session-free export is only available")),
        "{exported:?}"
    );
}

/// Holder liveness on the restore surface: the wrapper gate must read the
/// live roster, not the session's role snapshot. `restore_prepare` queues
/// the file that replaces the database on the next boot, so a holder (or
/// role) trashed or deactivated after login must lose the door on the
/// still-live session — and regain it when restored, proving the refusal
/// was roster state rather than a broken fixture.
#[tokio::test]
async fn restore_doors_refuse_a_trashed_or_deactivated_holder_and_role() {
    let (state, owner, _auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let token = session_for(app.state::<AppState>().inner(), &owner, "role-owner");
    let bogus = || RestorePrepareArgs {
        candidate_path: "/data/kasirmu/does-not-exist.db".into(),
        confirm_store_name: "whatever".into(),
    };

    // Live control: the gate admits and the bridge refuses the bogus
    // candidate on its own merits.
    let live = restore_prepare(token.clone(), bogus(), app.state())
        .await
        .unwrap_err();
    assert!(
        !matches!(live, AppError::PermissionDenied(_)),
        "a live owner must clear the wrapper gate, got {live:?}"
    );

    // Trashed after login (deleted_at set, is_active still 1): both the
    // write door and a read door refuse on the same live session.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-30T00:00:00.000Z' WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    let trashed = restore_prepare(token.clone(), bogus(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(trashed, AppError::PermissionDenied(_)),
        "a trashed-but-active holder must not queue a restore, got {trashed:?}"
    );
    let trashed_read = restore_status(token.clone(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(trashed_read, AppError::PermissionDenied(_)),
        "a trashed-but-active holder must not read restore status, got {trashed_read:?}"
    );

    // Deactivated (restored from trash, is_active = 0) also refuses.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = NULL, is_active = 0 WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    let deactivated = restore_prepare(token.clone(), bogus(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(deactivated, AppError::PermissionDenied(_)),
        "a deactivated holder must not queue a restore, got {deactivated:?}"
    );

    // Holder restored but its role trashed: a trashed role grants nothing,
    // even though the session snapshot still names `role-owner`.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute("UPDATE users SET is_active = 1 WHERE id = 'user-owner'", [])
        .unwrap();
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE roles SET deleted_at = '2026-12-30T00:00:00.000Z' WHERE id = 'role-owner'",
            [],
        )
        .unwrap();
    let role_trashed = restore_prepare(token.clone(), bogus(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(role_trashed, AppError::PermissionDenied(_)),
        "a trashed role must not queue a restore, got {role_trashed:?}"
    );

    // Role restored: the same session clears the gate again.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE roles SET deleted_at = NULL WHERE id = 'role-owner'",
            [],
        )
        .unwrap();
    let restored = restore_prepare(token, bogus(), app.state())
        .await
        .unwrap_err();
    assert!(
        !matches!(restored, AppError::PermissionDenied(_)),
        "a restored holder and role must clear the wrapper gate, got {restored:?}"
    );
}

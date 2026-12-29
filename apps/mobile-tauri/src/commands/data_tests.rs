//! Command-level tests for the tablet data doors (`commands/data.rs`).
//!
//! The five shims hold no gate of their own — ADR #49 puts the gate in the
//! bridge body — so what is pinned here is that each registered tablet door
//! actually reaches that gate with the session it was handed: a low role is
//! refused, an unknown token is refused, and the one deliberately
//! session-less door (`export_data_without_session`) stays shut on a healthy
//! install and opens only on persisted revoked state (BR-S1). The bridge
//! bodies themselves are tested in `crates/kasirmu-bridge/src/data_tests.rs`.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

/// A mock app whose global DB has the preset roles and one owner plus one
/// auditor, with a live session minted for each. The auditor is the
/// discriminator: the read-only preset holds neither `SETTINGS_EDIT` (the
/// export/import gate) nor `DATA_EXPORT` (the backup gate), while the owner
/// holds the wildcard.
fn data_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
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
    let state = AppState::for_test_with_conn(conn);
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("auditor-token", "user-auditor", "role-auditor"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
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
    (app, kasirmu_test_support::tempdir())
}

fn export_args(path: &std::path::Path) -> ExportDataArgs {
    ExportDataArgs {
        types: vec!["settings".into()],
        password: "correct horse".into(),
        output_path: path.to_string_lossy().into_owned(),
        date_from: None,
        date_to: None,
    }
}

// ── export_data: SETTINGS_EDIT gate ─────────────────────────────

#[tokio::test]
async fn export_data_refuses_a_role_without_settings_edit() {
    let (app, dir) = data_app();
    let out = dir.path().join("auditor.kasirpkg");
    let err = export_data("auditor-token".into(), export_args(&out), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::PermissionDenied(_)),
        "auditor must not export the store, got {err:?}"
    );
    assert!(!out.exists(), "a refused export must write no package");
}

#[tokio::test]
async fn export_data_refuses_an_unknown_session() {
    let (app, dir) = data_app();
    let out = dir.path().join("nobody.kasirpkg");
    let err = export_data("no-such-token".into(), export_args(&out), app.state())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidSession), "got {err:?}");
    assert!(!out.exists(), "a refused export must write no package");
}

#[tokio::test]
async fn export_data_admits_the_owner_and_writes_a_package() {
    let (app, dir) = data_app();
    let out = dir.path().join("owner.kasirpkg");
    let result = export_data("owner-token".into(), export_args(&out), app.state())
        .await
        .unwrap();
    assert!(result.size_bytes > 0, "the package must carry bytes");
    assert_eq!(result.types, vec!["settings".to_string()]);
    assert!(out.exists(), "the package file must be written");
}

// ── export_data_without_session: revoked-state proof, not a session ──

/// BR-S1 at the tablet door: on a healthy install the session-less twin is
/// NOT a general unauthenticated export — it refuses and writes nothing.
#[tokio::test]
async fn export_without_session_refuses_on_a_healthy_install() {
    let (app, dir) = data_app();
    let out = dir.path().join("healthy.kasirpkg");
    let err = export_data_without_session(export_args(&out), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(_)),
        "healthy install must refuse the session-free export, got {err:?}"
    );
    assert!(!out.exists(), "a refused export must write no package");
}

/// With the persisted revoked-device verdict the twin opens with no session
/// at all — the revoked tenant retrieving their own local data (ADR #58).
#[tokio::test]
async fn export_without_session_admits_a_revoked_install() {
    let (app, dir) = data_app();
    {
        let state = app.state::<AppState>();
        let conn = state.db.lock().await;
        kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "true")
            .unwrap();
    }
    let out = dir.path().join("revoked.kasirpkg");
    let result = export_data_without_session(export_args(&out), app.state())
        .await
        .unwrap();
    assert!(result.size_bytes > 0, "the package must carry bytes");
    assert!(out.exists(), "the package file must be written");
}

// ── import doors: gate first, then package refusal ──────────────

#[tokio::test]
async fn import_doors_refuse_a_role_without_settings_edit() {
    let (app, dir) = data_app();
    // The file does not even exist: the gate must fire before any file read,
    // so a low role learns nothing about the package.
    let missing = dir.path().join("missing.kasirpkg");
    let preview_err = import_preview(
        "auditor-token".into(),
        ImportPreviewArgs {
            file_path: missing.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(preview_err, AppError::PermissionDenied(_)),
        "got {preview_err:?}"
    );
    let import_err = import_data(
        "auditor-token".into(),
        ImportDataArgs {
            file_path: missing.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(import_err, AppError::PermissionDenied(_)),
        "got {import_err:?}"
    );
}

#[tokio::test]
async fn import_data_refuses_an_unknown_session() {
    let (app, dir) = data_app();
    let missing = dir.path().join("missing.kasirpkg");
    let err = import_data(
        "no-such-token".into(),
        ImportDataArgs {
            file_path: missing.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::InvalidSession), "got {err:?}");
}

/// A malformed package is refused by both import doors for the owner too,
/// and the refused import persists nothing.
#[tokio::test]
async fn malformed_package_is_refused_and_persists_nothing() {
    let (app, dir) = data_app();
    let bogus = dir.path().join("bogus.kasirpkg");
    std::fs::write(&bogus, b"not a kasirpkg at all").unwrap();
    let products_before: i64 = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().await;
        conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
            .unwrap()
    };

    let preview_err = import_preview(
        "owner-token".into(),
        ImportPreviewArgs {
            file_path: bogus.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        !matches!(
            preview_err,
            AppError::PermissionDenied(_) | AppError::InvalidSession
        ),
        "owner clears the gate; the package itself must be refused, got {preview_err:?}"
    );

    let import_err = import_data(
        "owner-token".into(),
        ImportDataArgs {
            file_path: bogus.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        !matches!(
            import_err,
            AppError::PermissionDenied(_) | AppError::InvalidSession
        ),
        "got {import_err:?}"
    );

    let products_after: i64 = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().await;
        conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(products_before, products_after, "nothing may persist");
}

/// Round trip through the tablet doors: the owner's export previews and
/// imports back, while the same package under a wrong password is refused.
#[tokio::test]
async fn owner_export_previews_and_imports_back_wrong_password_refused() {
    let (app, dir) = data_app();
    let out = dir.path().join("roundtrip.kasirpkg");
    export_data("owner-token".into(), export_args(&out), app.state())
        .await
        .unwrap();

    let preview = import_preview(
        "owner-token".into(),
        ImportPreviewArgs {
            file_path: out.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(preview.types, vec!["settings".to_string()]);

    let wrong = import_preview(
        "owner-token".into(),
        ImportPreviewArgs {
            file_path: out.to_string_lossy().into_owned(),
            password: "wrong horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        !matches!(
            wrong,
            AppError::PermissionDenied(_) | AppError::InvalidSession
        ),
        "wrong password must refuse the package, got {wrong:?}"
    );

    import_data(
        "owner-token".into(),
        ImportDataArgs {
            file_path: out.to_string_lossy().into_owned(),
            password: "correct horse".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
}

// ── create_backup_to: DATA_EXPORT gate ──────────────────────────

#[tokio::test]
async fn create_backup_to_refuses_a_role_without_data_export() {
    let (app, dir) = data_app();
    let target = dir.path().join("auditor-backup.db");
    let err = create_backup_to(
        "auditor-token".into(),
        target.to_string_lossy().into_owned(),
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::PermissionDenied(_)),
        "auditor must not take a full database copy, got {err:?}"
    );
    assert!(!target.exists(), "a refused backup must write no file");
}

#[tokio::test]
async fn create_backup_to_refuses_an_unknown_session() {
    let (app, dir) = data_app();
    let target = dir.path().join("nobody-backup.db");
    let err = create_backup_to(
        "no-such-token".into(),
        target.to_string_lossy().into_owned(),
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::InvalidSession), "got {err:?}");
    assert!(!target.exists(), "a refused backup must write no file");
}

#[tokio::test]
async fn create_backup_to_admits_the_owner() {
    let (app, dir) = data_app();
    let target = dir.path().join("owner-backup.db");
    let result = create_backup_to(
        "owner-token".into(),
        target.to_string_lossy().into_owned(),
        app.state(),
    )
    .await
    .unwrap();
    assert!(result.size_bytes > 0, "the backup must carry bytes");
    assert!(target.exists(), "the backup file must be written");
}

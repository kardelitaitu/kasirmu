//! Desktop webhook door tests (ADR-89 D9): session/permission gates,
//! branch-scope not-found shape, audit fail-closed create/update,
//! best-effort disable/rotate/delete, tier cap on create/enable.

use super::*;
use crate::commands::testing::seeded_row_reaches_a_paid_tier;
use tauri::Manager as _;

async fn webhook_app() -> tauri::App<tauri::test::MockRuntime> {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    let state = crate::state::AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    {
        let db = state.db.lock().await;
        // Active Free row: the desktop debug upgrade (debug_upgrade=true,
        // caps-DTO policy) promotes it to Premium in debug builds, so
        // create/enable pass the cap there and tier-refuse in release.
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute_batch(
            "INSERT OR REPLACE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 0, 'x', 'x'),
                ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x');
             INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-editor', 'Editor', 'Settings grant', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('role-reader', 'Reader', 'Read only', '[\"settings:read\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('role-noperm', 'None', 'No grants', '[]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('role-branch', 'Branch', 'Branch settings', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
             INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-editor', 'editor', 'hash', 'Editor', 'role-editor', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-reader', 'reader', 'hash', 'Reader', 'role-reader', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-noperm', 'noperm', 'hash', 'No Perm', 'role-noperm', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-branch', 'branch', 'hash', 'Branch', 'role-branch', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
        )
        .unwrap();
        kasirmu_core::db::Store::new(&db)
            .set_assignment(
                "user-branch",
                "role-branch",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-1".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    let mut guard = state.session_store.write().unwrap();
    for (token, user, role) in [
        ("editor-token", "user-editor", "role-editor"),
        ("reader-token", "user-reader", "role-reader"),
        ("noperm-token", "user-noperm", "role-noperm"),
        ("branch-token", "user-branch", "role-branch"),
    ] {
        guard.insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "term-1".into(),
                "store-1".into(),
                "inst-1".into(),
                "admin".into(),
                None,
                0,
            ),
        );
    }
    drop(guard);
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// Seed an endpoint through the service layer with an explicit cap,
/// bypassing the tier gate (for doors that are not tier-gated).
async fn seed(state: &AppState, store_id: &str) -> webhook_doors::CreatedWebhookDto {
    let db = state.db.lock().await;
    webhook_doors::create_webhook(
        &db,
        store_id,
        "seeded hook",
        "https://example.com/hooks/kasir?token=query-secret",
        "public_https",
        vec!["sale.completed".into()],
        "user-editor",
        &[3099],
        Some(20),
        chrono::Utc::now(),
    )
    .unwrap()
}

async fn audit_rows(state: &AppState, store_id: &str) -> Vec<(String, String, String)> {
    let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
    let conn = conn.lock().await;
    let mut stmt = conn
        .prepare("SELECT user_id, action, details FROM audit_log ORDER BY rowid")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

/// Make every audit insert in the store DB abort.
async fn block_audit(state: &AppState, store_id: &str) {
    let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
    let conn = conn.lock().await;
    conn.execute_batch(
        "CREATE TRIGGER block_webhook_audit BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'audit blocked'); END;",
    )
    .unwrap();
}

#[tokio::test]
async fn webhook_doors_permission_matrix() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    assert!(
        list_webhooks_door(&state, "reader-token", "store-1")
            .await
            .unwrap()
            .is_empty()
    );
    for result in [
        create_webhook_door(
            &state,
            "reader-token",
            "store-1",
            "h",
            "https://example.com/x",
            "public_https",
            vec!["ping".into()],
        )
        .await
        .map(|_| ()),
        update_webhook_door(
            &state,
            "reader-token",
            "any",
            "h",
            "https://example.com/x",
            "public_https",
            vec!["ping".into()],
        )
        .await
        .map(|_| ()),
        set_webhook_active_door(&state, "reader-token", "any", false, None)
            .await
            .map(|_| ()),
        rotate_webhook_secret_door(&state, "reader-token", "any")
            .await
            .map(|_| ()),
        delete_webhook_door(&state, "reader-token", "any")
            .await
            .map(|_| ()),
        ping_webhook_door(&state, "reader-token", "any")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
    assert!(matches!(
        list_webhooks_door(&state, "noperm-token", "store-1").await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_webhooks_door(&state, "ghost", "store-1").await,
        Err(AppError::InvalidSession)
    ));
    // Unknown store: permission first, then the existence answer.
    let err = list_webhooks_door(&state, "editor-token", "ghost-store")
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(ref m) if m.contains("unknown store")),
        "{err:?}"
    );
}

#[tokio::test]
async fn webhook_roundtrip_with_audit_and_no_secret_leak() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let created = create_webhook_door(
        &state,
        "editor-token",
        "store-1",
        "accounting",
        "https://example.com/hooks?token=query-secret",
        "public_https",
        vec!["sale.completed".into()],
    )
    .await;
    if !seeded_row_reaches_a_paid_tier() {
        // Release: seeded Free row, cap 0, tier refusal naming the tier.
        let err = created.unwrap_err();
        assert!(
            matches!(err, AppError::Invalid(ref m) if m.contains("tier")),
            "{err:?}"
        );
        return;
    }
    let created = created.unwrap();
    assert!(created.secret.starts_with("whsec_"));
    assert_eq!(created.endpoint.created_by, "user-editor");
    let id = created.endpoint.id.clone();

    let listed = list_webhooks_door(&state, "reader-token", "store-1")
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].host, "example.com");
    assert!(
        !serde_json::to_string(&listed)
            .unwrap()
            .contains(&created.secret)
    );

    let ping = ping_webhook_door(&state, "editor-token", &id)
        .await
        .unwrap();
    assert!(ping.validated && !ping.delivered);
    assert_eq!(ping.reason, "delivery_engine_not_yet");

    let updated = update_webhook_door(
        &state,
        "editor-token",
        &id,
        "renamed",
        "https://hooks.example.org/x",
        "public_https",
        vec!["ping".into()],
    )
    .await
    .unwrap();
    assert_eq!(updated.host, "hooks.example.org");

    let rotated = rotate_webhook_secret_door(&state, "editor-token", &id)
        .await
        .unwrap();
    assert_ne!(rotated.secret, created.secret);

    let disabled =
        set_webhook_active_door(&state, "editor-token", &id, false, Some("pause".into()))
            .await
            .unwrap();
    assert!(!disabled.active);
    assert!(matches!(
        ping_webhook_door(&state, "editor-token", &id).await,
        Err(AppError::Invalid(_))
    ));
    let enabled = set_webhook_active_door(&state, "editor-token", &id, true, None)
        .await
        .unwrap();
    assert!(enabled.active);

    assert!(
        delete_webhook_door(&state, "editor-token", &id)
            .await
            .unwrap()
    );
    assert!(
        list_webhooks_door(&state, "editor-token", "store-1")
            .await
            .unwrap()
            .is_empty()
    );

    let rows = audit_rows(&state, "store-1").await;
    let actions: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(
        actions,
        [
            "local_api.webhook.create",
            "local_api.webhook.ping",
            "local_api.webhook.update",
            "local_api.webhook.rotate",
            "local_api.webhook.disable",
            "local_api.webhook.enable",
            "local_api.webhook.delete",
        ]
    );
    assert!(rows.iter().all(|r| r.0 == "user-editor"));
    assert!(rows.iter().all(|r| !r.2.contains(&created.secret)
        && !r.2.contains(&rotated.secret)
        && !r.2.contains("query-secret")));
}

#[tokio::test]
async fn branch_caller_gets_not_found_shape_for_foreign_endpoint() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let foreign = seed(&state, "store-b").await;
    let id = foreign.endpoint.id.clone();
    // Store-addressed doors: branch refusal is PermissionDenied.
    assert!(matches!(
        list_webhooks_door(&state, "branch-token", "store-b").await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        create_webhook_door(
            &state,
            "branch-token",
            "store-b",
            "h",
            "https://example.com/x",
            "public_https",
            vec!["ping".into()]
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    // Id-addressed doors: foreign and unknown are the same Invalid.
    for target in [id.as_str(), "nope"] {
        for result in [
            update_webhook_door(
                &state,
                "branch-token",
                target,
                "h",
                "https://example.com/x",
                "public_https",
                vec!["ping".into()],
            )
            .await
            .map(|_| ()),
            set_webhook_active_door(&state, "branch-token", target, false, None)
                .await
                .map(|_| ()),
            rotate_webhook_secret_door(&state, "branch-token", target)
                .await
                .map(|_| ()),
            delete_webhook_door(&state, "branch-token", target)
                .await
                .map(|_| ()),
            ping_webhook_door(&state, "branch-token", target)
                .await
                .map(|_| ()),
        ] {
            assert!(
                matches!(result, Err(AppError::Invalid(ref m)) if m == "webhook endpoint not found"),
                "{target}: {result:?}"
            );
        }
    }
    // The foreign endpoint survived untouched.
    let listed = list_webhooks_door(&state, "editor-token", "store-b")
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].active);
    assert_eq!(listed[0].secret_prefix, foreign.endpoint.secret_prefix);
}

#[tokio::test]
async fn create_and_update_fail_closed_on_audit_failure() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    block_audit(&state, "store-1").await;

    // Update: audit failure restores the prior row.
    let err = update_webhook_door(
        &state,
        "editor-token",
        &seeded.endpoint.id,
        "renamed",
        "https://hooks.example.org/x",
        "public_https",
        vec!["ping".into()],
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    let listed = list_webhooks_door(&state, "editor-token", "store-1")
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "seeded hook");
    assert_eq!(listed[0].host, "example.com");
    assert_eq!(listed[0].event_types, ["sale.completed"]);

    if !seeded_row_reaches_a_paid_tier() {
        return; // create would tier-refuse before audit in release
    }
    // Create: audit failure deletes the just-created endpoint.
    let err = create_webhook_door(
        &state,
        "editor-token",
        "store-1",
        "second",
        "https://example.com/y",
        "public_https",
        vec!["ping".into()],
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    assert_eq!(
        list_webhooks_door(&state, "editor-token", "store-1")
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn disable_rotate_delete_never_blocked_by_audit_failure() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    block_audit(&state, "store-1").await;
    let rotated = rotate_webhook_secret_door(&state, "editor-token", &seeded.endpoint.id)
        .await
        .unwrap();
    assert_ne!(rotated.secret, seeded.secret);
    let disabled =
        set_webhook_active_door(&state, "editor-token", &seeded.endpoint.id, false, None)
            .await
            .unwrap();
    assert!(!disabled.active);
    assert!(
        delete_webhook_door(&state, "editor-token", &seeded.endpoint.id)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn enable_consults_tier_cap() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    set_webhook_active_door(&state, "editor-token", &seeded.endpoint.id, false, None)
        .await
        .unwrap();
    let result =
        set_webhook_active_door(&state, "editor-token", &seeded.endpoint.id, true, None).await;
    if seeded_row_reaches_a_paid_tier() {
        assert!(result.unwrap().active, "debug Premium cap admits enable");
    } else {
        let err = result.unwrap_err();
        assert!(
            matches!(err, AppError::Invalid(ref m) if m.contains("tier")),
            "{err:?}"
        );
    }
}

#[tokio::test]
async fn wrappers_carry_visible_gate() {
    let app = webhook_app().await;
    assert!(matches!(
        local_api_create_webhook_scoped(
            "reader-token".into(),
            "store-1".into(),
            "h".into(),
            "https://example.com/x".into(),
            "public_https".into(),
            vec!["ping".into()],
            app.state(),
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        local_api_list_webhooks_scoped("reader-token".into(), "store-1".into(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        local_api_ping_webhook_scoped("reader-token".into(), "any".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn the_registered_wrappers_refuse_a_caller_without_settings_edit() {
    // The visible gate lives in the WRAPPER (the registration sweep and the
    // IPC census read it); a suite that only calls the private *_door bodies
    // leaves the registered surface dark. Every wrapper refuses a reader
    // before any work, and an unknown token is its own refusal.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();

    let refused = [
        local_api_create_webhook_scoped(
            "reader-token".into(),
            "store-1".into(),
            "h".into(),
            "https://example.com/x".into(),
            "public_https".into(),
            vec!["ping".into()],
            state.clone(),
        )
        .await
        .map(|_| ()),
        local_api_update_webhook_scoped(
            "reader-token".into(),
            "any".into(),
            "h".into(),
            "https://example.com/x".into(),
            "public_https".into(),
            vec!["ping".into()],
            state.clone(),
        )
        .await
        .map(|_| ()),
        local_api_set_webhook_active_scoped(
            "reader-token".into(),
            "any".into(),
            false,
            None,
            state.clone(),
        )
        .await
        .map(|_| ()),
        local_api_rotate_webhook_secret_scoped("reader-token".into(), "any".into(), state.clone())
            .await
            .map(|_| ()),
        local_api_delete_webhook_scoped("reader-token".into(), "any".into(), state.clone())
            .await
            .map(|_| ()),
        local_api_ping_webhook_scoped("reader-token".into(), "any".into(), state.clone())
            .await
            .map(|_| ()),
    ];
    for result in refused {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
    assert!(matches!(
        local_api_ping_webhook_scoped("ghost".into(), "any".into(), state.clone()).await,
        Err(AppError::InvalidSession)
    ));
}

#[tokio::test]
async fn the_registered_wrappers_round_trip_the_endpoint_lifecycle() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();

    let created = local_api_create_webhook_scoped(
        "editor-token".into(),
        "store-1".into(),
        "wrapped".into(),
        "https://example.com/hooks?token=query-secret".into(),
        "public_https".into(),
        vec!["sale.completed".into()],
        state.clone(),
    )
    .await;
    if !seeded_row_reaches_a_paid_tier() {
        // Release: the seeded Free row has a zero cap, so the wrapper must
        // surface the tier refusal instead of creating a second endpoint.
        assert!(
            matches!(created, Err(AppError::Invalid(ref m)) if m.contains("tier")),
            "{created:?}"
        );
        return;
    }
    let created = created.unwrap();
    assert!(created.secret.starts_with("whsec_"));
    let id = created.endpoint.id.clone();
    assert_eq!(created.endpoint.name, "wrapped");

    let listed =
        local_api_list_webhooks_scoped("reader-token".into(), "store-1".into(), state.clone())
            .await
            .expect("settings:read lists the endpoint metadata");
    assert_eq!(listed.len(), 1);
    assert!(
        !serde_json::to_string(&listed)
            .unwrap()
            .contains(&created.secret)
    );

    let updated = local_api_update_webhook_scoped(
        "editor-token".into(),
        id.clone(),
        "renamed".into(),
        "https://hooks.example.org/x".into(),
        "public_https".into(),
        vec!["ping".into()],
        state.clone(),
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "renamed");
    assert_eq!(updated.host, "hooks.example.org");
    assert_eq!(updated.event_types, vec!["ping".to_string()]);

    let paused = local_api_set_webhook_active_scoped(
        "editor-token".into(),
        id.clone(),
        false,
        Some("quiet hours".into()),
        state.clone(),
    )
    .await
    .unwrap();
    assert!(!paused.active);
    assert_eq!(paused.pause_reason.as_deref(), Some("quiet hours"));

    let resumed = local_api_set_webhook_active_scoped(
        "editor-token".into(),
        id.clone(),
        true,
        None,
        state.clone(),
    )
    .await
    .unwrap();
    assert!(resumed.active);
    assert!(resumed.pause_reason.is_none());

    let rotated =
        local_api_rotate_webhook_secret_scoped("editor-token".into(), id.clone(), state.clone())
            .await
            .unwrap();
    assert_ne!(rotated.secret, created.secret);
    assert_eq!(rotated.endpoint.id, id);

    let ping = local_api_ping_webhook_scoped("editor-token".into(), id.clone(), state.clone())
        .await
        .unwrap();
    assert!(ping.validated && !ping.delivered);
    assert_eq!(ping.reason, "delivery_engine_not_yet");

    assert!(
        local_api_delete_webhook_scoped("editor-token".into(), id.clone(), state.clone())
            .await
            .unwrap()
    );
    // A second delete answers the not-found shape rather than false: the id
    // no longer names an endpoint at all.
    let again =
        local_api_delete_webhook_scoped("editor-token".into(), id.clone(), state.clone()).await;
    assert!(
        matches!(again, Err(AppError::Invalid(ref m)) if m.contains("not found")),
        "{again:?}"
    );
}

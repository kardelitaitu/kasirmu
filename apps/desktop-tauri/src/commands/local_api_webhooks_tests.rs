//! Desktop webhook door tests (ADR-89 D9): session/permission gates,
//! branch-scope not-found shape, audit fail-closed create/update,
//! best-effort disable/rotate/delete, tier cap on create/enable.

use super::*;
use crate::commands::testing::seeded_row_reaches_a_paid_tier;
use tauri::Manager as _;

async fn webhook_app() -> tauri::App<tauri::test::MockRuntime> {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    // File-backed global DB inside the state's own scratch root:
    // the ping door (and daemon) open the registry by path on a
    // dedicated connection, so `db_path` must name the same file
    // `state.db` wraps — the LAN fixture precedent.
    let mut state = crate::state::AppState::for_test();
    let global_path = state
        .test_scratch
        .as_ref()
        .expect("test scratch")
        .path()
        .join("global.db");
    let mut conn = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    state.db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));
    state.db_path = global_path;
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

// ── ADR-89 daemon/door slice: real ping, delete-cancels, log, requeue ──

async fn seed_delivery_row(
    state: &AppState,
    store_id: &str,
    delivery_id: &str,
    endpoint_id: &str,
    status: &str,
    created_at: &str,
) {
    let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
    let conn = conn.lock().await;
    conn.execute(
        "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body, created_at) \
         VALUES (?1, 'sale.completed', ?2, NULL, ?3, ?4, '{\"id\":\"x\"}', ?4) ON CONFLICT(id) DO NOTHING",
        rusqlite::params![
            format!("evt-{delivery_id}"),
            format!("sale-{delivery_id}"),
            store_id,
            created_at
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO webhook_deliveries \
         (id, endpoint_id, event_id, status, attempts, next_attempt_at, lease_until, \
          last_error, window_started_at, delivered_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, 1, '2026-12-30T13:00:00.000Z', NULL, \
                 CASE WHEN ?4 = 'dead_letter' THEN 'http_500' ELSE NULL END, \
                 ?5, NULL, ?5, ?5)",
        rusqlite::params![
            delivery_id,
            endpoint_id,
            format!("evt-{delivery_id}"),
            status,
            created_at
        ],
    )
    .unwrap();
}

async fn delivery_status(state: &AppState, store_id: &str, delivery_id: &str) -> String {
    let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
    let conn = conn.lock().await;
    conn.query_row(
        "SELECT status FROM webhook_deliveries WHERE id = ?1",
        [delivery_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn ping_door_delivers_to_loopback_receiver() {
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(String::default()));
    let sink = Arc::clone(&captured);
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap();
        *sink.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
        sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    // Seed via the service layer (tier-independent), private class.
    let created = {
        let db = state.db.lock().await;
        webhook_doors::create_webhook(
            &db,
            "store-1",
            "local hook",
            &format!("http://127.0.0.1:{port}/hook?token=query-secret"),
            "private",
            vec!["ping".into()],
            "user-editor",
            &[3099, 3100],
            Some(20),
            chrono::Utc::now(),
        )
        .unwrap()
    };
    let ping = local_api_ping_webhook_scoped(
        "editor-token".into(),
        created.endpoint.id.clone(),
        state.clone(),
    )
    .await
    .unwrap();
    assert!(ping.validated && ping.delivered, "{ping:?}");
    assert_eq!(ping.reason, "");
    let request = captured.lock().unwrap().clone();
    assert!(request.contains("x-oz-event: ping"), "{request}");
    assert!(!request.contains(&created.secret));
    // Audit row is host-only.
    let rows = audit_rows(&state, "store-1").await;
    let ping_rows: Vec<_> = rows
        .iter()
        .filter(|r| r.1 == "local_api.webhook.ping")
        .collect();
    assert_eq!(ping_rows.len(), 1);
    assert!(ping_rows[0].2.contains("127.0.0.1"), "{}", ping_rows[0].2);
    assert!(!ping_rows[0].2.contains("query-secret"));
    assert!(!ping_rows[0].2.contains(&created.secret));
    // Disabled endpoint refuses; reader refuses before existence.
    set_webhook_active_door(&state, "editor-token", &created.endpoint.id, false, None)
        .await
        .unwrap();
    assert!(matches!(
        ping_webhook_door(&state, "editor-token", &created.endpoint.id).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        ping_webhook_door(&state, "reader-token", &created.endpoint.id).await,
        Err(AppError::PermissionDenied(_))
    ));
    // Other-branch caller: not-found shape, same as unknown.
    assert!(matches!(
        ping_webhook_door(&state, "branch-token", "nope").await,
        Err(AppError::Invalid(ref m)) if m == "webhook endpoint not found"
    ));
}

#[tokio::test]
async fn delete_cancels_pending_deliveries_even_when_audit_fails() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-pending",
        &seeded.endpoint.id,
        "pending",
        "2026-12-30T12:00:00.000Z",
    )
    .await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-dead",
        &seeded.endpoint.id,
        "dead_letter",
        "2026-12-30T12:01:00.000Z",
    )
    .await;
    // Audit failure must never block delete (D8) — and cancel runs
    // before the audit attempt, so it lands regardless.
    block_audit(&state, "store-1").await;
    assert!(
        delete_webhook_door(&state, "editor-token", &seeded.endpoint.id)
            .await
            .unwrap()
    );
    assert_eq!(
        delivery_status(&state, "store-1", "del-pending").await,
        "cancelled"
    );
    // Dead letters stay for the log; only pending/delivering cancel.
    assert_eq!(
        delivery_status(&state, "store-1", "del-dead").await,
        "dead_letter"
    );
}

#[tokio::test]
async fn delivery_log_door_is_bounded_ordered_and_branch_scoped() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    for i in 0..3 {
        seed_delivery_row(
            &state,
            "store-1",
            &format!("del-{i}"),
            &seeded.endpoint.id,
            "pending",
            &format!("2026-12-30T12:0{i}:00.000Z"),
        )
        .await;
    }
    let log = list_webhook_deliveries_door(&state, "reader-token", "store-1", None, Some(2))
        .await
        .unwrap();
    assert_eq!(
        log.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["del-2", "del-1"]
    );
    assert_eq!(log[0].endpoint_id, seeded.endpoint.id);
    assert_eq!(log[0].event_type, "sale.completed");
    let json = serde_json::to_string(&log).unwrap();
    assert!(!json.contains(&seeded.secret), "{json}");
    assert!(!json.contains("query-secret"), "{json}");
    // Endpoint filter + wrapper gate.
    let filtered = local_api_list_webhook_deliveries_scoped(
        "reader-token".into(),
        "store-1".into(),
        Some(seeded.endpoint.id.clone()),
        None,
        state.clone(),
    )
    .await
    .unwrap();
    assert_eq!(filtered.len(), 3);
    assert!(matches!(
        list_webhook_deliveries_door(&state, "noperm-token", "store-1", None, None).await,
        Err(AppError::PermissionDenied(_))
    ));
    // Branch caller cannot read another branch's log.
    assert!(matches!(
        list_webhook_deliveries_door(&state, "branch-token", "store-b", None, None).await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn delivery_log_hides_rows_whose_endpoint_is_bound_elsewhere() {
    // Twin of the requeue refusal: the log authorizes the store DB
    // being read, but a row in store-1 naming a store-b endpoint
    // (migration, restored backup, writer drift) is another
    // branch's delivery metadata and must not list for a
    // store-1-only reader, filtered or not. An orphaned row stays:
    // delete retains dead letters for the log, and no other branch
    // claims a deleted endpoint. Foreign rows must not crowd own
    // rows out of a small limit either.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let own = seed(&state, "store-1").await;
    let foreign = seed(&state, "store-b").await;
    for (id, endpoint, at) in [
        (
            "del-own",
            own.endpoint.id.as_str(),
            "2026-12-30T12:00:00.000Z",
        ),
        ("del-orphaned", "endpoint-gone", "2026-12-30T12:01:00.000Z"),
        (
            "del-mismatched",
            foreign.endpoint.id.as_str(),
            "2026-12-30T12:02:00.000Z",
        ),
    ] {
        seed_delivery_row(&state, "store-1", id, endpoint, "dead_letter", at).await;
    }
    let log = list_webhook_deliveries_door(&state, "branch-token", "store-1", None, Some(2))
        .await
        .unwrap();
    assert_eq!(
        log.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["del-orphaned", "del-own"]
    );
    let filtered = list_webhook_deliveries_door(
        &state,
        "branch-token",
        "store-1",
        Some(foreign.endpoint.id.clone()),
        None,
    )
    .await
    .unwrap();
    assert!(filtered.is_empty(), "{filtered:?}");
}

#[tokio::test]
async fn delivery_log_limit_clamps_and_endpoint_id_normalizes() {
    // The door contract the UI relies on: `limit` defaults to 50
    // and clamps to 1..=200 (a 0/negative limit is one row, never
    // an empty log or an error; a huge limit is the 200 cap, never
    // an unbounded scan), and `endpoint_id` is judged after
    // trimming -- padded names the endpoint, blank means
    // unfiltered like `None`, and an unknown id is an empty log,
    // not the whole log. None of these boundaries were pinned:
    // the existing log tests pass only `Some(2)`, `None`, and an
    // exact endpoint id.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    {
        let (conn, _path) =
            local_api::open_api_store_connection(&state.db_manager, "store-1").unwrap();
        let conn = conn.lock().await;
        for i in 0..205 {
            let at = format!("2026-12-30T12:{:02}:{:02}.000Z", i / 60, i % 60);
            conn.execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, \
                 occurred_at, body, created_at) \
                 VALUES (?1, 'sale.completed', ?2, NULL, 'store-1', ?3, '{\"id\":\"x\"}', ?3)",
                rusqlite::params![format!("evt-{i}"), format!("sale-{i}"), at],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO webhook_deliveries \
                 (id, endpoint_id, event_id, status, attempts, next_attempt_at, lease_until, \
                  last_error, window_started_at, delivered_at, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, 'pending', 1, '2026-12-30T13:00:00.000Z', NULL, \
                         NULL, ?4, NULL, ?4, ?4)",
                rusqlite::params![
                    format!("del-{i:03}"),
                    seeded.endpoint.id,
                    format!("evt-{i}"),
                    at
                ],
            )
            .unwrap();
        }
    }
    let ids = |log: &[WebhookDeliveryDto]| log.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
    // Default limit: newest 50 of 205.
    let log = list_webhook_deliveries_door(&state, "reader-token", "store-1", None, None)
        .await
        .unwrap();
    assert_eq!(log.len(), 50);
    assert_eq!(log.first().unwrap().id, "del-204");
    assert_eq!(log.last().unwrap().id, "del-155");
    // Floor: 0 and negative clamp to exactly the newest row.
    for limit in [Some(0), Some(-7)] {
        let log = list_webhook_deliveries_door(&state, "reader-token", "store-1", None, limit)
            .await
            .unwrap();
        assert_eq!(ids(&log), ["del-204"], "limit {limit:?}");
    }
    // Cap: an unbounded request stops at 200, newest first.
    let log = list_webhook_deliveries_door(&state, "reader-token", "store-1", None, Some(i64::MAX))
        .await
        .unwrap();
    assert_eq!(log.len(), 200);
    assert_eq!(log.first().unwrap().id, "del-204");
    assert_eq!(log.last().unwrap().id, "del-005");
    // Padded endpoint id still names the endpoint.
    let log = list_webhook_deliveries_door(
        &state,
        "reader-token",
        "store-1",
        Some(format!("  {}  ", seeded.endpoint.id)),
        Some(2),
    )
    .await
    .unwrap();
    assert_eq!(ids(&log), ["del-204", "del-203"]);
    // Blank endpoint id is unfiltered, exactly like `None`.
    let log = list_webhook_deliveries_door(
        &state,
        "reader-token",
        "store-1",
        Some("   ".into()),
        Some(2),
    )
    .await
    .unwrap();
    assert_eq!(ids(&log), ["del-204", "del-203"]);
    // Unknown endpoint id is an empty log, never the whole log.
    let log = list_webhook_deliveries_door(
        &state,
        "reader-token",
        "store-1",
        Some("no-such-endpoint".into()),
        Some(2),
    )
    .await
    .unwrap();
    assert!(log.is_empty(), "{log:?}");
}

#[tokio::test]
async fn requeue_door_dead_letter_only_audited_and_branch_scoped() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-dead",
        &seeded.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-pending",
        &seeded.endpoint.id,
        "pending",
        "2026-12-30T12:00:00.000Z",
    )
    .await;
    // Reader refused before existence; pending is a named refusal.
    assert!(matches!(
        requeue_webhook_delivery_door(&state, "reader-token", "del-dead").await,
        Err(AppError::PermissionDenied(_))
    ));
    let err = requeue_webhook_delivery_door(&state, "editor-token", "del-pending")
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(ref m) if m.contains("dead_letter") && m.contains("pending")),
        "{err:?}"
    );
    assert!(matches!(
        requeue_webhook_delivery_door(&state, "editor-token", "nope").await,
        Err(AppError::Invalid(ref m)) if m == "webhook delivery not found"
    ));
    let requeued = local_api_requeue_webhook_delivery_scoped(
        "editor-token".into(),
        "del-dead".into(),
        state.clone(),
    )
    .await
    .unwrap();
    assert_eq!(requeued.status, "pending");
    assert_eq!(requeued.attempts, 0);
    assert_eq!(
        delivery_status(&state, "store-1", "del-dead").await,
        "pending"
    );
    let rows = audit_rows(&state, "store-1").await;
    let requeue_rows: Vec<_> = rows
        .iter()
        .filter(|r| r.1 == "local_api.webhook.requeue")
        .collect();
    assert_eq!(requeue_rows.len(), 1);
    assert_eq!(requeue_rows[0].0, "user-editor");
    assert!(
        requeue_rows[0].2.contains("example.com"),
        "{}",
        requeue_rows[0].2
    );
    assert!(!requeue_rows[0].2.contains(&seeded.secret));
    assert!(!requeue_rows[0].2.contains("query-secret"));

    // Foreign branch delivery: same not-found shape as unknown.
    let foreign = seed(&state, "store-b").await;
    seed_delivery_row(
        &state,
        "store-b",
        "del-foreign",
        &foreign.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    assert!(matches!(
        requeue_webhook_delivery_door(&state, "branch-token", "del-foreign").await,
        Err(AppError::Invalid(ref m)) if m == "webhook delivery not found"
    ));
    assert_eq!(
        delivery_status(&state, "store-b", "del-foreign").await,
        "dead_letter"
    );
}

#[tokio::test]
async fn requeue_refuses_a_delivery_whose_endpoint_is_bound_elsewhere_or_gone() {
    // The scan set is authorized by the store DB a delivery row sits
    // in, but the endpoint it names lives in the global registry and
    // is bound to ONE store. A dead letter in store-1 naming a
    // store-b endpoint (store migration, restored backup, writer
    // drift) must not let a store-1-only caller requeue another
    // branch's delivery or pull its audit row into store-1; a dead
    // letter whose endpoint was deleted can never deliver either.
    // Both answer the not-found shape and stay dead-lettered.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let foreign = seed(&state, "store-b").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-mismatched",
        &foreign.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-orphaned",
        "endpoint-gone",
        "dead_letter",
        "2026-12-20T12:01:00.000Z",
    )
    .await;
    for delivery_id in ["del-mismatched", "del-orphaned"] {
        assert!(
            matches!(
                requeue_webhook_delivery_door(&state, "branch-token", delivery_id).await,
                Err(AppError::Invalid(ref m)) if m == "webhook delivery not found"
            ),
            "{delivery_id} must refuse as not found"
        );
        assert_eq!(
            delivery_status(&state, "store-1", delivery_id).await,
            "dead_letter",
            "{delivery_id} must not be requeued"
        );
    }
    let rows = audit_rows(&state, "store-1").await;
    assert!(
        rows.iter().all(|r| r.1 != "local_api.webhook.requeue"),
        "no requeue audit may land in store-1: {rows:?}"
    );
}

#[tokio::test]
async fn enable_rolls_a_parked_endpoint_back_when_the_audit_write_fails() {
    // Enable is fail-closed on audit: the transition already happened, so a
    // failed audit row must restore the PRIOR parked state (including its
    // pause reason). An endpoint that was already active needs no revert —
    // it simply stays active while the door still errors.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    let id = seeded.endpoint.id.clone();

    // Park it through the door first (its audit is best-effort and lands).
    let parked = set_webhook_active_door(
        &state,
        "editor-token",
        &id,
        false,
        Some("quiet hours".to_string()),
    )
    .await
    .unwrap();
    assert!(!parked.active);
    assert_eq!(parked.pause_reason.as_deref(), Some("quiet hours"));

    block_audit(&state, "store-1").await;
    let err = set_webhook_active_door(&state, "editor-token", &id, true, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::Internal(m) if m.contains("endpoint left as it was")),
        "{err:?}"
    );
    let after = list_webhooks_door(&state, "editor-token", "store-1")
        .await
        .unwrap();
    assert!(
        !after[0].active,
        "a blocked audit must not leave it enabled"
    );
    assert_eq!(after[0].pause_reason.as_deref(), Some("quiet hours"));
}

#[tokio::test]
async fn enable_audit_failure_leaves_an_already_active_endpoint_alone() {
    // The other arm: prior.active == true means there is nothing to revert,
    // so only the error surfaces.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    let id = seeded.endpoint.id.clone();
    assert!(seeded.endpoint.active);

    block_audit(&state, "store-1").await;
    let err = set_webhook_active_door(&state, "editor-token", &id, true, None)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    let after = list_webhooks_door(&state, "editor-token", "store-1")
        .await
        .unwrap();
    assert!(after[0].active, "an active endpoint stays active");
    assert_eq!(after[0].pause_reason, None);
}

#[tokio::test]
async fn update_audit_failure_reports_the_restore_it_could_not_finish() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    {
        // The endpoint rows live in the GLOBAL db (`create_webhook(&state.db, ..)`),
        // not the bound store: the store holds the AUDIT row, and only that side is
        // blocked by `block_audit` below. Abort the RESTORE alone — the forwarded
        // update writes the NEW name, the restore writes the old one back, and this
        // trigger fires on the old one.
        let db = state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER block_webhook_restore BEFORE UPDATE ON webhook_endpoints_local
             WHEN NEW.name = 'seeded hook'
             BEGIN SELECT RAISE(ABORT, 'restore blocked'); END;",
        )
        .unwrap();
    }
    block_audit(&state, "store-1").await;
    let err = update_webhook_door(
        &state,
        "editor-token",
        &seeded.endpoint.id,
        "hook-a2",
        "https://example.com/hooks/kasir?token=query-secret",
        "public_https",
        vec!["sale.completed".into()],
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref m)
            if m.contains("restore failed") && m.contains("audit blocked")),
        "{err:?}"
    );
}

#[tokio::test]
async fn create_audit_failure_reports_the_delete_it_could_not_finish() {
    // Create is fail-closed on audit by deleting the just-created
    // endpoint — but if that compensating delete itself fails, the
    // endpoint stays live and unaudited, so the error must say the
    // delete failed instead of claiming the endpoint was deleted.
    if !seeded_row_reaches_a_paid_tier() {
        return; // create would tier-refuse before audit in release
    }
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER block_webhook_delete BEFORE DELETE ON webhook_endpoints_local
             WHEN OLD.name = 'doomed hook'
             BEGIN SELECT RAISE(ABORT, 'compensating delete blocked'); END;",
        )
        .unwrap();
    }
    block_audit(&state, "store-1").await;
    let err = create_webhook_door(
        &state,
        "editor-token",
        "store-1",
        "doomed hook",
        "https://example.com/y",
        "public_https",
        vec!["ping".into()],
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref m)
            if m.contains("delete failed")
                && m.contains("audit blocked")
                && m.contains("compensating delete blocked")
                && !m.contains("endpoint deleted")),
        "{err:?}"
    );
    let listed = list_webhooks_door(&state, "editor-token", "store-1")
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "the undeleted endpoint is still there");
    assert_eq!(listed[0].name, "doomed hook");
    assert!(
        listed[0].active,
        "and still live, which the error must admit"
    );
}

#[tokio::test]
async fn enable_audit_failure_reports_the_revert_it_could_not_finish() {
    // Same ignored-result shape on the enable door: if reverting a
    // parked endpoint back to parked fails after the audit write
    // failed, the endpoint stays enabled and unaudited, so the
    // error must not claim it was left as it was.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    let id = seeded.endpoint.id.clone();
    set_webhook_active_door(
        &state,
        "editor-token",
        &id,
        false,
        Some("quiet hours".to_string()),
    )
    .await
    .unwrap();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER block_webhook_revert BEFORE UPDATE ON webhook_endpoints_local
             WHEN NEW.active = 0
             BEGIN SELECT RAISE(ABORT, 'revert blocked'); END;",
        )
        .unwrap();
    }
    block_audit(&state, "store-1").await;
    let err = set_webhook_active_door(&state, "editor-token", &id, true, None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref m)
            if m.contains("revert failed")
                && m.contains("audit blocked")
                && m.contains("revert blocked")
                && !m.contains("left as it was")),
        "{err:?}"
    );
    let after = list_webhooks_door(&state, "editor-token", "store-1")
        .await
        .unwrap();
    assert!(after[0].active, "the unreverted endpoint stays enabled");
}

#[tokio::test]
async fn requeue_stands_when_its_audit_cannot_be_written() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-dead-unaudited",
        &seeded.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    let before = audit_rows(&state, "store-1").await.len();
    block_audit(&state, "store-1").await;
    // Revocation asymmetry: the requeue is the operator's recovery act, so a
    // broken audit log must not undo it — the failure is logged, not returned.
    let requeued = requeue_webhook_delivery_door(&state, "editor-token", "del-dead-unaudited")
        .await
        .unwrap();
    assert_eq!(requeued.status, "pending");
    assert_eq!(
        audit_rows(&state, "store-1").await.len(),
        before,
        "a blocked audit must not fabricate a row"
    );
}

// ── Round 106: the two blank-target / unreadable-store arms and the
// bound-port divergence in the loopback refusal list ──

#[tokio::test]
async fn a_blank_store_target_resolves_the_primary_store() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let primary = {
        let db = state.db.lock().await;
        local_api::primary_store_id(&db)
    };
    // A whitespace-only target is the same "use the primary" spelling.
    let created = local_api_create_webhook_scoped(
        "editor-token".into(),
        "   ".into(),
        "blank target".into(),
        "https://example.com/blank".into(),
        "public_https".into(),
        vec!["sale.completed".into()],
        state.clone(),
    )
    .await
    .unwrap();
    assert_eq!(created.endpoint.store_id, primary);
    // An empty target on the read door resolves the same way.
    let listed =
        local_api_list_webhooks_scoped("editor-token".into(), String::default(), state.clone())
            .await
            .unwrap();
    assert!(
        listed.iter().any(|w| w.id == created.endpoint.id),
        "{listed:?}"
    );
}

#[tokio::test]
async fn requeue_skips_a_store_whose_database_cannot_be_opened() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-survivor",
        &seeded.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    // store-b's database path is occupied by a DIRECTORY, so the scan's
    // open_store answer is a failure rather than a connection: the
    // requeue must skip that store and still drain store-1.
    let path = state
        .db_manager
        .checked_store_db_path("store-b")
        .expect("store-b path");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let _ = std::fs::remove_file(&path);
    std::fs::create_dir_all(&path).unwrap();

    let requeued = local_api_requeue_webhook_delivery_scoped(
        "editor-token".into(),
        "del-survivor".into(),
        state.clone(),
    )
    .await
    .unwrap();
    assert_eq!(requeued.status, "pending");
    assert_eq!(
        delivery_status(&state, "store-1", "del-survivor").await,
        "pending"
    );
}

#[tokio::test]
async fn own_ports_carries_a_bound_port_that_diverged_from_the_setting() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    // No listeners yet: the configured loopback and LAN ports
    // plus the always-running terminal channel.
    let configured = own_ports(&state).await;
    let (loopback_port, lan_port) = {
        let db = state.db.lock().await;
        (
            local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT),
            local_api::lan::read_lan_settings(&db)
                .map(|s| s.port)
                .unwrap_or(local_api::DEFAULT_LAN_PORT),
        )
    };
    assert_eq!(configured, vec![loopback_port, lan_port, 9180]);
    // A listener bound on port 0 answers a port the setting does not
    // name (the restart race the refusal list exists for).
    let image_dir = state
        .test_scratch
        .as_ref()
        .expect("test scratch")
        .path()
        .join("api-images");
    std::fs::create_dir_all(&image_dir).unwrap();
    let handle = kasirmu_local_api::start(
        state.db.clone(),
        state.db_path.clone(),
        image_dir,
        "loopback-secret".into(),
        0,
    )
    .await
    .expect("start the loopback API on an ephemeral port");
    let bound = handle.port;
    assert!(!configured.contains(&bound));
    *state.local_api.lock().await = Some(handle);
    let ports = own_ports(&state).await;
    assert!(ports.contains(&bound), "{ports:?}");
    assert_eq!(ports.len(), 4);
}

#[tokio::test]
async fn authorize_endpoint_masks_only_branch_refusal_not_internal_failure() {
    // The not-found shape exists so an endpoint id is not an existence
    // oracle across branches: a branch refusal must read exactly like
    // an unknown id. An internal failure while authorizing (here the
    // permission lookup itself is broken) is not a branch refusal —
    // masking it as "not found" tells the operator the endpoint is
    // gone when the database is what failed.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let foreign = seed(&state, "store-b").await;
    let branch_session = state.resolve_session("branch-token").unwrap();
    assert!(matches!(
        authorize_endpoint(&state, &branch_session, &foreign.endpoint.id).await,
        Err(AppError::Invalid(ref m)) if m == "webhook endpoint not found"
    ));

    let seeded = seed(&state, "store-1").await;
    {
        let db = state.db.lock().await;
        db.execute_batch("ALTER TABLE roles RENAME TO roles_broken;")
            .unwrap();
    }
    let editor_session = state.resolve_session("editor-token").unwrap();
    let result = authorize_endpoint(&state, &editor_session, &seeded.endpoint.id).await;
    assert!(
        matches!(result, Err(AppError::Core { .. })),
        "internal authorization failure must surface, not read as not-found: {result:?}"
    );
}

#[tokio::test]
async fn requeue_does_not_call_a_delivery_not_found_when_its_store_is_unavailable() {
    // Skipping an unavailable store is right when the delivery is
    // found elsewhere, but when the scan comes up empty the door
    // cannot claim "not found": the delivery may sit in the store
    // it could not open. That must surface as an internal failure,
    // not send the operator hunting for a delivery that exists.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-1").await;
    seed_delivery_row(
        &state,
        "store-1",
        "del-hidden",
        &seeded.endpoint.id,
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    )
    .await;
    let path = state
        .db_manager
        .checked_store_db_path("store-1")
        .expect("store-1 path");
    let _ = std::fs::remove_file(&path);
    std::fs::create_dir_all(&path).unwrap();

    let result = requeue_webhook_delivery_door(&state, "editor-token", "del-hidden").await;
    assert!(
        matches!(&result, Err(AppError::Internal(m)) if m.contains("unavailable")),
        "unavailable store must not read as delivery not-found: {result:?}"
    );
}

/// own_ports refuses the desktop's own listeners as webhook destinations.
/// The configured port is always in the set; a listener whose bound port
/// diverged (port 0 or a restart race) must be added too, or a webhook could
/// be pointed at the app's own loopback surface.
#[tokio::test]
async fn own_ports_includes_a_running_listener_that_diverged_from_the_configured_port() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.enabled", "1").unwrap();
    }
    let dir = std::env::temp_dir().join(format!("kasirmu-ownports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");
    crate::setup_local_api::autostart_local_api_surfaces(&state, Ok(dir)).await;

    let bound = state.local_api.lock().await.as_ref().map(|h| h.port);
    let ports = own_ports(&state).await;
    if let Some(port) = bound {
        assert!(
            ports.contains(&port),
            "a running listener's bound port must join the refused set: {ports:?} vs {port}"
        );
    }
    // Always: the configured loopback and LAN ports are present exactly once.
    let configured = {
        let db = state.db.lock().await;
        local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT)
    };
    assert_eq!(
        ports.iter().filter(|p| **p == configured).count(),
        1,
        "the configured port appears once, not twice: {ports:?}"
    );
    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop();
    }
}

/// With no listener running there is nothing to add: the refused set is the
/// configured loopback and LAN ports plus the terminal channel, each once.
#[tokio::test]
async fn own_ports_without_a_listener_is_the_configured_pair() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    state.local_api.lock().await.take();
    let ports = own_ports(&state).await;
    assert!(ports.len() >= 2, "{ports:?}");
    let mut sorted = ports.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), ports.len(), "no duplicates: {ports:?}");
}

/// The terminal channel is a third own listener: the LAN event
/// forwarder binds 127.0.0.1:9180 by default and runs whether or
/// not either local-API surface is enabled. A private-class
/// webhook aimed at loopback:9180 must be refused like one aimed
/// at the API ports, or the daemon POSTs signed sale payloads
/// into the register's own terminal channel.
#[tokio::test]
async fn own_ports_refuses_the_terminal_channel_port() {
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let ports = own_ports(&state).await;
    assert_eq!(
        ports.iter().filter(|p| **p == 9180).count(),
        1,
        "the terminal channel port must join the refusal set exactly once: {ports:?}"
    );
    // A loopback port configured onto the terminal channel's port
    // is the same listener number, not a second entry.
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, local_api::SETTINGS_PORT, "9180").unwrap();
    }
    let ports = own_ports(&state).await;
    assert_eq!(
        ports.iter().filter(|p| **p == 9180).count(),
        1,
        "a configured port colliding with the terminal channel must not duplicate: {ports:?}"
    );
}

#[tokio::test]
async fn authorize_endpoint_blank_bound_store_is_not_the_primary_store() {
    // Empty means primary only for a caller-supplied target. An
    // endpoint whose bound store is blank (corrupt/restored row)
    // names no branch: authorizing it as the primary store let a
    // branch editor assigned to the primary rotate its shown-once
    // secret, delete it, or ping it. It must read as not-found to
    // that editor, while an unrestricted editor can still clean
    // the row up.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-b").await;
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-1';",
        )
        .unwrap();
        db.execute(
            "UPDATE webhook_endpoints_local SET store_id = '  ' WHERE id = ?1",
            rusqlite::params![seeded.endpoint.id],
        )
        .unwrap();
    }
    let branch_session = state.resolve_session("branch-token").unwrap();
    assert!(matches!(
        authorize_endpoint(&state, &branch_session, &seeded.endpoint.id).await,
        Err(AppError::Invalid(ref m)) if m == "webhook endpoint not found"
    ));
    let editor_session = state.resolve_session("editor-token").unwrap();
    assert!(
        authorize_endpoint(&state, &editor_session, &seeded.endpoint.id)
            .await
            .is_ok(),
        "unrestricted editor must still reach a blank-bound endpoint to clean it up"
    );
}

#[tokio::test]
async fn authorize_endpoint_padded_bound_store_names_no_branch() {
    // A bound store is read off a stored row, never caller input:
    // producers store it trimmed, so a padded value is a corrupt/
    // restored row. Authorizing the trimmed form let a branch
    // editor reach doors whose downstream keys are verbatim --
    // the store-DB open refuses a padded id and the service doors
    // normalize-then-match, so delete reported false, rotate and
    // disable answered not-found, and ping failed internal, all
    // after authorization had said yes. Like a blank bound store,
    // a padded one names no branch: not-found to the branch
    // editor assigned to the trimmed store, still reachable by
    // an unrestricted editor for cleanup.
    let app = webhook_app().await;
    let state = app.state::<crate::state::AppState>();
    let seeded = seed(&state, "store-b").await;
    {
        let db = state.db.lock().await;
        db.execute(
            "UPDATE webhook_endpoints_local SET store_id = ' store-1 ' WHERE id = ?1",
            rusqlite::params![seeded.endpoint.id],
        )
        .unwrap();
    }
    let branch_session = state.resolve_session("branch-token").unwrap();
    assert!(matches!(
        authorize_endpoint(&state, &branch_session, &seeded.endpoint.id).await,
        Err(AppError::Invalid(ref m)) if m == "webhook endpoint not found"
    ));
    let editor_session = state.resolve_session("editor-token").unwrap();
    assert!(
        authorize_endpoint(&state, &editor_session, &seeded.endpoint.id)
            .await
            .is_ok(),
        "unrestricted editor must still reach a padded-bound endpoint to clean it up"
    );
}

/// The LAN twin of the diverged-loopback pin above: a running LAN
/// listener whose bound port diverged from the configured LAN port
/// (port 0 / restart race) must join the refusal set on its own --
/// a LAN-only till could otherwise register a webhook aimed at its
/// own LAN surface, and deleting the LAN arm passed every test
/// that only ever installed a loopback handle.
#[test]
fn own_ports_includes_a_running_lan_port_that_diverged_from_the_setting() {
    let configured = [3100, 3101, 9180];
    assert_eq!(
        assemble_own_ports(configured, None, Some(49152)),
        vec![3100, 3101, 9180, 49152],
        "a running LAN bound port must join the refused set"
    );
    assert_eq!(
        assemble_own_ports(configured, Some(49151), Some(49152)),
        vec![3100, 3101, 9180, 49151, 49152],
        "both running handles contribute their bound ports"
    );
    assert_eq!(
        assemble_own_ports(configured, None, Some(3101)),
        vec![3100, 3101, 9180],
        "a LAN bound port equal to the configured LAN port is not duplicated"
    );
    assert_eq!(
        assemble_own_ports(configured, None, None),
        vec![3100, 3101, 9180],
        "no running handle contributes nothing"
    );
}

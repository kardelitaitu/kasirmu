use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use axum::body::to_bytes;
use axum::http::StatusCode;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn state(admin_key: Option<&str>, allow_terminal_credentials: bool) -> AppState {
    AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: admin_key.map(str::to_owned),
        api_secret: "test-secret".into(),
        allow_terminal_credentials,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    }
}

fn claims(tenant_id: Option<&str>, terminal_id: Option<&str>) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: "memo-test".into(),
        jti: "jti-1".into(),
        exp: 4_102_444_800,
        iat: 0,
        tenant_id: tenant_id.map(str::to_owned),
        terminal_id: terminal_id.map(str::to_owned),
        permissions: None,
    }
}

fn headers(admin_key: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(key) = admin_key {
        headers.insert("x-admin-key", key.parse().unwrap());
    }
    headers
}

async fn body_json(response: Response) -> serde_json::Value {
    let bytes = to_bytes(response.into_body(), 65_536).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn empty_sync() -> Json<MemoSyncRequest> {
    Json(MemoSyncRequest { memos: vec![] })
}

// ── sync: require_tenant_write defences ──────────────────────────────

#[tokio::test]
async fn sync_refuses_missing_and_wrong_admin_key() {
    for supplied in [None, Some("wrong-key"), Some("operator-secre")] {
        let resp = sync_memos_handler(
            State(state(Some("operator-secret"), true)),
            headers(supplied),
            Extension(claims(Some("tenant-1"), None)),
            empty_sync(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "key {supplied:?}");
        assert_eq!(body_json(resp).await["error"], "invalid_admin_key");
    }
}

#[tokio::test]
async fn sync_with_correct_admin_key_reaches_pg_unavailable_without_pool() {
    let resp = sync_memos_handler(
        State(state(Some("operator-secret"), true)),
        headers(Some("operator-secret")),
        Extension(claims(Some("tenant-1"), None)),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body_json(resp).await["error"], "pg_unavailable");
}

#[tokio::test]
async fn sync_without_configured_admin_key_is_dev_open_but_still_needs_pg() {
    let resp = sync_memos_handler(
        State(state(None, true)),
        headers(None),
        Extension(claims(None, None)),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body_json(resp).await["error"], "pg_unavailable");
}

/// MSL-35 sibling: a terminal token does NOT skip the admin key when the
/// deployment allows device credentials — it is refused for the missing
/// key, and only the key (not the terminal scope) admits it to the pool.
#[tokio::test]
async fn sync_terminal_token_still_needs_admin_key_when_credentials_allowed() {
    let resp = sync_memos_handler(
        State(state(Some("operator-secret"), true)),
        headers(None),
        Extension(claims(Some("tenant-1"), Some("term-1"))),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_admin_key");

    let resp = sync_memos_handler(
        State(state(Some("operator-secret"), true)),
        headers(Some("operator-secret")),
        Extension(claims(Some("tenant-1"), Some("term-1"))),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

/// The terminal-scope refusal fires BEFORE the admin key: even a correct
/// key cannot admit a device credential on a deployment that disabled
/// them, and the error names the scope, not the key.
#[tokio::test]
async fn sync_terminal_token_refused_when_credentials_disabled_even_with_key() {
    let resp = sync_memos_handler(
        State(state(Some("operator-secret"), false)),
        headers(Some("operator-secret")),
        Extension(claims(Some("tenant-1"), Some("term-1"))),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["error"], "terminal_scope_disabled");
}

// ── ack: terminal identity comes from claims only ────────────────────

#[tokio::test]
async fn ack_refuses_admin_token_without_terminal_identity() {
    let resp = ack_memo_handler(
        State(state(None, true)),
        Extension(claims(Some("tenant-1"), None)),
        Path("memo-1".into()),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some("user-1".into()),
        })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["error"], "not_terminal_token");
}

#[tokio::test]
async fn ack_terminal_token_without_pool_is_pg_unavailable_for_any_body() {
    for body in [
        None,
        Some(Json(MemoAckRequest::default())),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some("   ".into()),
        })),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some(" user-1 ".into()),
        })),
    ] {
        let resp = ack_memo_handler(
            State(state(None, true)),
            Extension(claims(Some("tenant-1"), Some("term-1"))),
            Path("memo-1".into()),
            body,
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body_json(resp).await["error"], "pg_unavailable");
    }
}

// ── list: terminal mismatch binds terminal-scoped tokens only ────────

#[tokio::test]
async fn list_refuses_terminal_token_naming_another_terminal() {
    let resp = list_active_memos_handler(
        State(state(None, true)),
        Extension(claims(Some("tenant-1"), Some("term-1"))),
        Query(ActiveMemosQuery {
            terminal_id: "term-2".into(),
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["error"], "terminal_mismatch");
}

#[tokio::test]
async fn list_matching_terminal_and_admin_token_reach_pg_unavailable() {
    for (tenant, terminal) in [(Some("tenant-1"), Some("term-1")), (None, None)] {
        let resp = list_active_memos_handler(
            State(state(None, true)),
            Extension(claims(tenant, terminal)),
            Query(ActiveMemosQuery {
                terminal_id: "term-1".into(),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body_json(resp).await["error"], "pg_unavailable");
    }
}

// ── PG round-trip through the handlers ───────────────────────────────

fn memo_row(id: &str, terminal_id: &str) -> MemoSyncRow {
    let now = chrono::Utc::now();
    let fmt =
        |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    MemoSyncRow {
        id: id.into(),
        author_user_id: "user-manager".into(),
        author_role: "role-manager".into(),
        title: "Heads up".into(),
        body: "Close early tonight".into(),
        status: "published".into(),
        duration: "24h".into(),
        revision: 1,
        published_at: Some(fmt(now - chrono::Duration::hours(1))),
        expires_at: Some(fmt(now + chrono::Duration::hours(23))),
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: fmt(now - chrono::Duration::hours(2)),
        updated_at: fmt(now - chrono::Duration::hours(1)),
        location_ids: vec![],
        recipients: vec![crate::pg::MemoRecipientSyncRow {
            id: format!("recipient-{id}"),
            terminal_id: terminal_id.into(),
            delivery_status: "pending".into(),
            delivered_at: None,
            acknowledged_at: None,
            acknowledged_by: None,
        }],
    }
}

/// Full handler path on a throwaway PG database: sync (admin-key gated)
/// → list (cadence + memo) → ack (trimmed acknowledged_by, idempotent
/// re-ack, unknown recipient 404, cross-tenant ack/list isolation) →
/// delete-by-omission sync → empty list. Then the pool-error arms:
/// with the memo tables dropped, every handler answers 500, never a
/// fabricated success.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_memo_handlers_roundtrip() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_routes_memo").await
    else {
        eprintln!("PG memo routes test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("memo-routes-{}", uuid::Uuid::now_v7());
    let other_tenant = format!("{tenant}-other");
    let terminal = format!("term-{}", uuid::Uuid::now_v7());
    let memo_id = format!("memo-{}", uuid::Uuid::now_v7());
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES ($1, $2, $3, $4)",
                &[
                    &terminal,
                    &"Receiving Terminal",
                    &format!("dev-{terminal}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed terminal");
    }
    let pg_state = |pool: deadpool_postgres::Pool| AppState {
        pg: Some(pool),
        ..state(Some("operator-secret"), true)
    };

    // Sync without the admin key writes nothing.
    let resp = sync_memos_handler(
        State(pg_state(pool.clone())),
        headers(None),
        Extension(claims(Some(&tenant), None)),
        Json(MemoSyncRequest {
            memos: vec![memo_row(&memo_id, &terminal)],
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Sync with the key upserts the snapshot.
    let resp = sync_memos_handler(
        State(pg_state(pool.clone())),
        headers(Some("operator-secret")),
        Extension(claims(Some(&tenant), None)),
        Json(MemoSyncRequest {
            memos: vec![memo_row(&memo_id, &terminal)],
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["upserted"], 1);
    assert_eq!(json["deleted"], 0);

    // The receiving terminal lists it, with the shared cadence.
    let resp = list_active_memos_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Query(ActiveMemosQuery {
            terminal_id: terminal.clone(),
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["memos"].as_array().unwrap().len(), 1);
    assert_eq!(json["memos"][0]["id"], memo_id);
    assert_eq!(json["memos"][0]["delivery_status"], "pending");
    let base = json["cadence"]["base_interval_secs"].as_i64().unwrap();
    assert_eq!(
        base,
        kasirmu_core::memo::NOTIFICATION_BASE_INTERVAL_SECS,
        "cadence comes from the shared core constant"
    );
    assert_eq!(
        json["cadence"]["kds_interval_secs"].as_i64().unwrap(),
        base * 2
    );

    // Another tenant's terminal token sees nothing and acks nothing,
    // even naming the same terminal id.
    let resp = list_active_memos_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&other_tenant), Some(&terminal))),
        Query(ActiveMemosQuery {
            terminal_id: terminal.clone(),
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["memos"].as_array().unwrap().len(), 0);
    let resp = ack_memo_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&other_tenant), Some(&terminal))),
        Path(memo_id.clone()),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some("intruder".into()),
        })),
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::NOT_FOUND,
        "a cross-tenant ack must not move this tenant's recipient row"
    );
    assert_eq!(body_json(resp).await["error"], "recipient_not_found");

    // Ack with a padded acknowledged_by: trimmed before it is stored.
    let resp = ack_memo_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Path(memo_id.clone()),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some("  user-staff  ".into()),
        })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["changed"].as_bool(), Some(true));
    assert_eq!(json["delivery_status"], "acknowledged");
    assert_eq!(json["terminal_id"], terminal);
    {
        let client = pool.get().await.unwrap();
        let acked_by: Option<String> = client
            .query_one(
                "SELECT acknowledged_by FROM memo_recipients WHERE memo_id = $1",
                &[&memo_id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(acked_by.as_deref(), Some("user-staff"), "stored trimmed");
    }

    // Re-ack with a blank acknowledged_by is a no-op success and does
    // not erase who acknowledged first.
    let resp = ack_memo_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Path(memo_id.clone()),
        Some(Json(MemoAckRequest {
            acknowledged_by: Some("   ".into()),
        })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["changed"].as_bool(), Some(false));
    {
        let client = pool.get().await.unwrap();
        let acked_by: Option<String> = client
            .query_one(
                "SELECT acknowledged_by FROM memo_recipients WHERE memo_id = $1",
                &[&memo_id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(acked_by.as_deref(), Some("user-staff"));
    }

    // Unknown memo for this terminal → 404 recipient_not_found.
    let resp = ack_memo_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Path("memo-does-not-exist".into()),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(resp).await["error"], "recipient_not_found");

    // Delete-by-omission: an empty snapshot removes the memo.
    let resp = sync_memos_handler(
        State(pg_state(pool.clone())),
        headers(Some("operator-secret")),
        Extension(claims(Some(&tenant), None)),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["deleted"], 1);
    let resp = list_active_memos_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Query(ActiveMemosQuery {
            terminal_id: terminal.clone(),
        }),
    )
    .await;
    assert_eq!(body_json(resp).await["memos"].as_array().unwrap().len(), 0);

    // Pool-error arms: a broken schema answers 500 on every handler.
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "DROP TABLE memo_recipients; DROP TABLE memo_locations; DROP TABLE memos CASCADE;",
            )
            .await
            .unwrap();
    }
    let resp = sync_memos_handler(
        State(pg_state(pool.clone())),
        headers(Some("operator-secret")),
        Extension(claims(Some(&tenant), None)),
        empty_sync(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let resp = list_active_memos_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Query(ActiveMemosQuery {
            terminal_id: terminal.clone(),
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let resp = ack_memo_handler(
        State(pg_state(pool.clone())),
        Extension(claims(Some(&tenant), Some(&terminal))),
        Path(memo_id.clone()),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

//! Shared test helpers for the sync crate.
//!
//! These helpers are re-exported from the crate root under `#[cfg(test)]`
//! so every test module can use them without duplication.
//!
//! ## Why [`scratch_dir`] exists
//!
//! `std::env::temp_dir()` resolves `TEMP`/`TMP`, and on this project's Windows
//! machines the MACHINE-level value is `C:\WINDOWS\TEMP` — a directory an ordinary
//! user may create inside but cannot delete from. A fixture there can never be
//! cleaned up, and once a stale entry exists the create itself fails with
//! `PermissionDenied`, which reads as a broken test rather than as a hostile
//! environment. Measured 2026-10-21: three `image_push` tests failed that way.
//!
//! `target/` is already gitignored (`.gitignore:2`), so nothing created here can be
//! committed, and the per-call UUID keeps parallel tests apart. The workspace root is
//! found by walking up from `CARGO_MANIFEST_DIR` rather than from the process CWD,
//! because tests run from the crate directory while `target/` lives at the root.

use std::path::PathBuf;

/// A fresh, uniquely-named scratch directory under the gitignored `target/` tree.
///
/// Use this instead of `std::env::temp_dir()` or `tempfile::tempdir()` for any
/// fixture that needs a real path on disk. See the module docs for why.
///
/// # Panics
///
/// Panics if the directory cannot be created: a test that cannot obtain its scratch
/// space has nothing further it can usefully do.
pub fn scratch_dir(prefix: &str) -> PathBuf {
    // Delegates to the shared helper rather than carrying a fifth copy of the
    // workspace-root walk-up. The copy that used to live here drifted from the
    // others (no ScratchDir guard available, its own ancestor search) and was
    // one of four places the same "find target/ above CARGO_MANIFEST_DIR" logic
    // was written out by hand. kasirmu_test_support is the one definition;
    // see its module docs for the Windows TEMP trap these all exist to avoid.
    kasirmu_test_support::scratch_dir(prefix)
}

/// Spawn a mock server that returns HTTP 421 + `server_migrated` JSON on
/// the push, pull, and snapshot endpoints (ADR #11).
///
/// Returns the server's URL (e.g. `http://localhost:12345`).
pub async fn spawn_redirect_server(new_url: &str) -> String {
    use axum::{
        Json, Router,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let redirect_url = new_url.to_owned();

    async fn handler(axum::extract::State(url): axum::extract::State<String>) -> impl IntoResponse {
        (
            StatusCode::MISDIRECTED_REQUEST,
            Json(serde_json::json!({
                "error": "server_migrated",
                "new_url": url,
            })),
        )
    }

    async fn health_handler() -> impl IntoResponse {
        (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
    }

    let app = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/sync/push", post(handler))
        .route("/api/sync/pull", post(handler))
        .route("/api/sync/snapshot", get(handler))
        .with_state(redirect_url);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server that returns HTTP 410 Gone on the pull endpoint
/// (to trigger `AnchorExpired`) and HTTP 421 on the snapshot endpoint
/// (to trigger `ServerMigrated`). The push endpoint also returns 421.
///
/// Used to test that `run_sync_cycle` propagates `ServerMigrated`
/// through the snapshot recovery path (ADR #11).
///
/// Returns the server's URL.
pub async fn spawn_anchor_then_redirect_server(new_url: &str) -> String {
    use axum::{
        Json, Router,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let redirect_url = new_url.to_owned();

    async fn push_handler(Json(items): Json<Vec<serde_json::Value>>) -> impl IntoResponse {
        // Accept all items so push succeeds — we want to exercise the
        // pull→AnchorExpired→snapshot→ServerMigrated chain.
        Json(serde_json::json!({
            "results": vec![serde_json::json!({"outcome": "accepted"}); items.len()]
        }))
    }

    async fn pull_handler() -> impl IntoResponse {
        // Return 410 Gone to trigger AnchorExpired → snapshot path.
        (
            StatusCode::GONE,
            Json(serde_json::json!({
                "oldest_available": "2026-01-01T00:00:00Z"
            })),
        )
    }

    async fn snapshot_handler(
        axum::extract::State(url): axum::extract::State<String>,
    ) -> impl IntoResponse {
        (
            StatusCode::MISDIRECTED_REQUEST,
            Json(serde_json::json!({
                "error": "server_migrated",
                "new_url": url,
            })),
        )
    }

    async fn health_handler() -> impl IntoResponse {
        (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
    }

    let app = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/sync/push", post(push_handler))
        .route("/api/sync/pull", post(pull_handler))
        .route("/api/sync/snapshot", get(snapshot_handler))
        .with_state(redirect_url);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server like [`spawn_redirect_server`] but answering with **an
/// arbitrary status code** instead of always 421, still carrying the ADR #11
/// `{"error":"server_migrated","new_url":...}` body.
///
/// Additive on purpose: the existing ADR #11 tests depend on
/// [`spawn_redirect_server`]'s exact shape, so this sibling exists to let a test
/// ask the one question that helper cannot — does the client check the status at
/// all? Returns the server's URL.
pub async fn spawn_status_migration_server(new_url: &str, status: u16) -> String {
    use axum::{
        Json, Router,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = (new_url.to_owned(), status);

    async fn handler(
        axum::extract::State((url, status)): axum::extract::State<(String, u16)>,
    ) -> impl IntoResponse {
        (
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::json!({
                "error": "server_migrated",
                "new_url": url,
            })),
        )
    }

    async fn health_handler() -> impl IntoResponse {
        (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
    }

    let app = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/sync/push", post(handler))
        .route("/api/sync/pull", post(handler))
        .route("/api/sync/snapshot", get(handler))
        .with_state(state);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server whose pull endpoint NEVER advances: it always returns
/// the same single `stock.adjusted` page with the same non-null `next_cursor`,
/// whatever cursor the client sent — the shape of a buggy proxy or a server
/// that ignores `cursor`. Used to prove the engine's forward-progress guard.
pub async fn spawn_stuck_cursor_server() -> String {
    use axum::{
        Json, Router,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> Json<crate::transport::PushResponse> {
        Json(crate::transport::PushResponse {
            results: vec![crate::transport::PushOutcome::Accepted; items.len()],
        })
    }

    async fn handle_pull() -> Json<crate::transport::PullResponse> {
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":1}"#,
        );
        item.id = "stuck-page-item".into();
        item.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(crate::transport::PullResponse {
            items: vec![item],
            // Always Some and always the same: the client must stop, not loop.
            next_cursor: Some("stuck-cursor".into()),
        })
    }

    async fn handle_health() -> &'static str {
        "ok"
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server whose pull cursors cycle A -> B -> A -> B
/// for ever, never repeating the cursor just sent. The page item is
/// the same id every time, so the idempotency ledger absorbs every
/// replay and stock moves once; only the pagination can spin.
pub async fn spawn_cycling_cursor_server() -> String {
    use axum::{
        Json, Router,
        extract::State,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pulls = Arc::new(AtomicUsize::new(0));

    async fn handle_push(
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> Json<crate::transport::PushResponse> {
        Json(crate::transport::PushResponse {
            results: vec![crate::transport::PushOutcome::Accepted; items.len()],
        })
    }

    async fn handle_pull(
        State(pulls): State<Arc<AtomicUsize>>,
    ) -> Json<crate::transport::PullResponse> {
        let n = pulls.fetch_add(1, Ordering::SeqCst);
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":1}"#,
        );
        item.id = "cycling-page-item".into();
        item.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(crate::transport::PullResponse {
            items: vec![item],
            next_cursor: Some(if n % 2 == 0 { "cursor-a" } else { "cursor-b" }.into()),
        })
    }

    async fn handle_health() -> &'static str {
        "ok"
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(pulls);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server whose second pull page regresses to a
/// cursor behind the one it was fetched from — a position this
/// cycle never stood on, so a revisit-only guard does not fire.
/// Page 1 advances to `2026-01-04...|engine-regress-3`, page 2
/// hands back `2026-01-03...|engine-regress-2`, and a third page
/// (delta 100, stream-ending) must never be requested. Returns the
/// pull-request counter so a test can prove where the pull stopped.
pub async fn spawn_regressing_cursor_server()
-> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use axum::{
        Json, Router,
        extract::State,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pulls = Arc::new(AtomicUsize::new(0));

    async fn handle_push(
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> Json<crate::transport::PushResponse> {
        Json(crate::transport::PushResponse {
            results: vec![crate::transport::PushOutcome::Accepted; items.len()],
        })
    }

    async fn handle_pull(
        State(pulls): State<Arc<AtomicUsize>>,
    ) -> Json<crate::transport::PullResponse> {
        let n = pulls.fetch_add(1, Ordering::SeqCst);
        let (id, delta, created_at, next_cursor) = match n {
            0 => (
                "engine-regress-1",
                10,
                "2026-01-04T00:00:00.000Z",
                Some("2026-01-04T00:00:00.000Z|engine-regress-3"),
            ),
            1 => (
                "engine-regress-2",
                5,
                "2026-01-03T00:00:00.000Z",
                Some("2026-01-03T00:00:00.000Z|engine-regress-2"),
            ),
            _ => ("engine-regress-4", 100, "2026-01-05T00:00:00.000Z", None),
        };
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            format!(r#"{{"sku":"COFFEE","delta":{delta}}}"#),
        );
        item.id = id.into();
        item.created_at = created_at.into();
        Json(crate::transport::PullResponse {
            items: vec![item],
            next_cursor: next_cursor.map(str::to_owned),
        })
    }

    async fn handle_health() -> &'static str {
        "ok"
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(pulls.clone());

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), pulls)
}

/// Spawn a mock server that accepts every push and counts how many push
/// REQUESTS it received, so a test can prove the push path batches a backlog
/// instead of sending one request per item.
pub async fn spawn_counting_push_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>)
{
    use axum::{
        Json, Router,
        extract::State,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(AtomicUsize::new(0));

    async fn handle_push(
        State(requests): State<Arc<AtomicUsize>>,
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> Json<crate::transport::PushResponse> {
        requests.fetch_add(1, Ordering::SeqCst);
        Json(crate::transport::PushResponse {
            results: vec![crate::transport::PushOutcome::Accepted; items.len()],
        })
    }

    async fn handle_pull() -> Json<crate::transport::PullResponse> {
        Json(crate::transport::PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    async fn handle_health() -> &'static str {
        "ok"
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(requests.clone());

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), requests)
}

/// State shared with [`spawn_scripted_auth_server`]: item ids per push request,
/// and how many times the token endpoint was hit.
pub struct ScriptedAuthState {
    /// Ids of the items in each push request, in request order.
    pub pushes: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    /// Whether each recorded push request was answered with the 401.
    pub rejected: std::sync::Arc<std::sync::Mutex<Vec<bool>>>,
    /// Token-mint hits.
    pub tokens: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

/// Spawn a mock sync server that accepts the FIRST push request, rejects the
/// SECOND with 401 `invalid_token`, then accepts everything after a token
/// re-mint from `POST /api/v1/tokens`.
///
/// This is the fixture the auth-refresh retry needs: it records which items were
/// in each request, so a test can prove the retry resumed at the failed batch
/// instead of re-uploading the acknowledged ones.
pub async fn spawn_scripted_auth_server() -> (String, ScriptedAuthState) {
    use axum::{
        Json, Router,
        extract::State,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pushes: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let rejected: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let tokens = Arc::new(AtomicUsize::new(0));

    #[derive(Clone)]
    struct AppState {
        pushes: Arc<Mutex<Vec<Vec<String>>>>,
        rejected: Arc<Mutex<Vec<bool>>>,
        tokens: Arc<AtomicUsize>,
    }

    async fn handle_push(
        State(AppState {
            pushes, rejected, ..
        }): State<AppState>,
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> impl IntoResponse {
        let ids: Vec<String> = items
            .iter()
            .map(|i| i["id"].as_str().unwrap_or_default().to_owned())
            .collect();
        let index = {
            let mut guard = pushes.lock().unwrap();
            guard.push(ids.clone());
            guard.len() - 1
        };
        rejected.lock().unwrap().push(index == 1);
        if index == 1 {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"error": "token_expired"})),
            )
                .into_response();
        }
        let results = vec![crate::transport::PushOutcome::Accepted; ids.len()];
        (
            StatusCode::OK,
            Json(serde_json::json!({ "results": results })),
        )
            .into_response()
    }

    async fn handle_pull() -> Json<crate::transport::PullResponse> {
        Json(crate::transport::PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    async fn handle_token(State(AppState { tokens, .. }): State<AppState>) -> impl IntoResponse {
        tokens.fetch_add(1, Ordering::SeqCst);
        (
            StatusCode::OK,
            Json(serde_json::json!({"token": {"token": "fresh-key", "expires_at": null}})),
        )
    }

    async fn handle_health() -> &'static str {
        "ok"
    }

    let app: Router = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .route("/api/v1/tokens", post(handle_token))
        .with_state(AppState {
            pushes: pushes.clone(),
            rejected: rejected.clone(),
            tokens: tokens.clone(),
        });

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (
        format!("http://localhost:{port}"),
        ScriptedAuthState {
            pushes,
            rejected,
            tokens,
        },
    )
}

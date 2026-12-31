//! Tests for the M3 token revocation record and its request-path check.
//!
//! Two layers, on purpose:
//!
//! * the TABLE tests are pure — they pin what "revoked" MEANS (cutoff
//!   arithmetic, JSON shape), so a refactor cannot quietly change it;
//! * the WIRING tests drive the real `auth_middleware_with_state` over a
//!   migrated in-memory database, because the security claim is not "the table
//!   says so" but "the NEXT request is refused". A table-only suite would pass
//!   with the middleware call deleted.
//!
//! Every wiring test uses its own signing secret. The snapshot map is keyed by
//! the resolved secret (the same partition `JWT_CACHE` uses), so distinct
//! secrets give distinct records: the tests cannot see each other's revokes
//! even though they share one process.

use super::*;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use tower::ServiceExt;

use crate::AppState;
use crate::auth::{
    AuthState, auth_middleware_with_state, create_token_full, validate_token_with_secret,
};

// ── Fixtures ─────────────────────────────────────────────────────────

/// A mount-shaped state over a MIGRATED in-memory database.
///
/// The migration matters: the record lives in the existing `settings` table, so
/// a bare `open_in_memory()` connection would make every store write fail. That
/// this fixture works at all is the proof no schema change was needed.
fn state_with(secret: &str) -> AppState {
    AppState {
        api_secret: secret.to_string(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        ..AppState::test(kasirmu_core::migrations::fresh_db())
    }
}

/// `AuthState` for the middleware, from the same secret the validator resolves.
fn auth_state(secret: &str) -> AuthState {
    AuthState {
        secret: std::sync::Arc::new(secret.to_string()),
    }
}

/// A one-route protected app: 200 "ok" when the middleware passes the request,
/// the middleware's 401 body otherwise.
fn protected_app(state: AppState, secret: &str) -> Router {
    Router::new()
        .route("/x", get(|| async { "ok" }))
        .layer(axum::middleware::from_fn_with_state(
            auth_state(secret),
            auth_middleware_with_state,
        ))
        .with_state(state)
}

/// Issue a token and register the state's store for its secret.
fn issued(state: &AppState, secret: &str, label: &str, terminal: Option<&str>) -> String {
    install_backend(secret, state_backend(state));
    create_token_full(label, Some(1), None, terminal, None, Some(secret))
        .expect("minting a test token")
        .token
}

/// Hand-encoded claims, for the cases a real mint cannot produce (an `iat` in
/// the future, a token minted a second after a cutoff).
fn claim(jti: &str, iat: i64, terminal: Option<&str>) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: "hand-encoded".into(),
        jti: jti.to_owned(),
        iat: iat as usize,
        exp: (iat + 3600) as usize,
        tenant_id: None,
        terminal_id: terminal.map(str::to_owned),
        permissions: None,
    }
}

/// Hand-sign a token with the given secret.
fn sign(secret: &str, claims: &ApiTokenClaims) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token")
}

/// Call the protected app and return the status plus the response body.
async fn call(app: &Router, token: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .uri("/x")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("building a test request");
    let resp = app.clone().oneshot(req).await.expect("router call");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("reading a test response body");
    (status, String::from_utf8_lossy(&bytes).to_string())
}

/// Admin-key headers, as an operator would send them.
fn admin_headers(key: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-admin-key", key.parse().expect("ascii header value"));
    headers
}

// ── What the record means ────────────────────────────────────────────

#[test]
fn an_empty_record_revokes_nothing() {
    let table = RevocationTable::default();
    assert!(table.is_empty(), "a fresh record must revoke nothing");
    assert_eq!(table.reason(&claim("a", 100, Some("t1"))), None);
    assert_eq!(table.reason(&claim("a", 100, None)), None);
}

#[test]
fn a_denied_jti_revokes_exactly_that_token() {
    let mut table = RevocationTable::default();
    table.deny_at("leaked", 1_000);
    assert_eq!(
        table.reason(&claim("leaked", 100, Some("t1"))),
        Some(RevocationCause::Token)
    );
    assert_eq!(
        table.reason(&claim("sibling", 100, Some("t1"))),
        None,
        "a sibling minted in the same second for the same device keeps working"
    );
}

#[test]
fn a_terminal_cutoff_covers_its_own_tokens_only() {
    let mut table = RevocationTable::default();
    table.revoke_terminal_at("till-a", 100);
    assert_eq!(
        table.reason(&claim("x", 100, Some("till-a"))),
        Some(RevocationCause::Terminal),
        "a token minted in the cutoff second is refused (fail-closed)"
    );
    assert_eq!(
        table.reason(&claim("x", 101, Some("till-a"))),
        None,
        "a token minted after the cutoff second is accepted"
    );
    assert_eq!(
        table.reason(&claim("x", 50, Some("till-b"))),
        None,
        "another device is untouched"
    );
    assert_eq!(
        table.reason(&claim("x", 50, None)),
        None,
        "a web token carries no terminal id, so a device cutoff cannot reach it"
    );
}

#[test]
fn a_global_cutoff_covers_everything_issued_up_to_it() {
    let mut table = RevocationTable::default();
    table.revoke_all_at(100);
    assert_eq!(
        table.reason(&claim("a", 50, None)),
        Some(RevocationCause::Global)
    );
    assert_eq!(
        table.reason(&claim("b", 100, Some("till-a"))),
        Some(RevocationCause::Global)
    );
    assert_eq!(table.reason(&claim("c", 101, None)), None);
}

#[test]
fn a_cutoff_never_moves_backwards() {
    let mut table = RevocationTable::default();
    assert_eq!(table.revoke_all_at(200), 200);
    assert_eq!(
        table.revoke_all_at(100),
        200,
        "repeating a revoke must not resurrect a token minted in between"
    );
    table.revoke_terminal_at("till-a", 300);
    assert_eq!(table.revoke_terminal_at("till-a", 250), 300);
}

#[test]
fn pruning_drops_expired_denials_and_keeps_live_ones() {
    let mut table = RevocationTable::default();
    table.deny_at("expired", 100);
    table.deny_at("live", 900);
    table.prune(200);
    assert!(
        !table.denied.contains_key("expired"),
        "an expired denial is dropped"
    );
    assert!(table.denied.contains_key("live"), "a live denial is kept");
}

#[test]
fn pruning_drops_a_terminal_cutoff_only_once_its_tokens_have_expired() {
    let mut table = RevocationTable::default();
    table.revoke_terminal_at("till-a", 1_000);
    let claims = claim("j-terminal", 1_000, Some("till-a"));
    assert_eq!(table.reason(&claims), Some(RevocationCause::Terminal));

    // One second inside the horizon the covered token could still be alive:
    // exp = iat + cap, so the cutoff must stay.
    table.prune(1_000 + TERMINAL_CUTOFF_HORIZON_SECS - 1);
    assert!(
        table.terminals.contains_key("till-a"),
        "a cutoff is kept while a token it covers may still be unexpired"
    );

    // At the horizon every token the cutoff covers is at or past its own exp.
    table.prune(1_000 + TERMINAL_CUTOFF_HORIZON_SECS);
    assert!(
        table.terminals.is_empty(),
        "a cutoff older than the terminal lifetime cap revokes nothing: {table:?}"
    );
    assert_eq!(table.reason(&claims), None);
}

/// Denying an already-denied jti is documented idempotent with the
/// same effect, and the cutoff twins (`revoke_all_at`,
/// `revoke_terminal_at`) never move backwards. `deny_at` must not
/// either: a second deny carrying a smaller (or past) `exp` used to
/// overwrite the horizon, so the next prune dropped the entry and
/// the revoked token validated again until its real expiry.
#[test]
fn a_repeated_denial_never_shrinks_its_horizon() {
    let mut table = RevocationTable::default();
    table.deny_at("leaked", 10_000);
    table.deny_at("leaked", 500);
    table.prune(1_000);
    assert_eq!(
        table.reason(&claim("leaked", 100, None)),
        Some(RevocationCause::Token),
        "a repeated denial with a smaller exp must not resurrect the token"
    );
}

/// The same resurrection through the operator door: a supplied `exp`
/// already in the past (a typo, a stale mint response) must not make
/// the denial evaporate at the next prune while the token itself is
/// still live. An unusable horizon falls back to the unknown-exp
/// horizon, exactly as if none had been supplied.
#[tokio::test]
async fn a_denial_with_a_past_exp_still_revokes() {
    let secret = "revoke-past-exp-secret-0007";
    let state = state_with(secret);
    let backend = state_backend(&state);
    install_backend(secret, backend.clone());
    revoke_token(&backend, secret, "leaked", Some(1))
        .await
        .unwrap();
    let raw = {
        let db = state.db.lock().await;
        kasirmu_core::Settings::get(&db, SETTINGS_KEY)
            .unwrap()
            .expect("the revocation record must persist")
    };
    let mut table = RevocationTable::parse(&raw).unwrap();
    table.prune(chrono::Utc::now().timestamp());
    assert_eq!(
        table.reason(&claim("leaked", 100, None)),
        Some(RevocationCause::Token),
        "a past supplied exp must not let prune drop a live denial"
    );
}

#[test]
fn a_later_terminal_revoke_sweeps_cutoffs_that_have_run_out() {
    let now = 40 * 24 * 3600;
    let mut table = RevocationTable::default();
    table.revoke_terminal_at("till-stale", 0);
    table.revoke_terminal_at("till-a", now);
    assert!(
        table.terminals.contains_key("till-a"),
        "the live cutoff survives the write"
    );
    assert!(
        !table.terminals.contains_key("till-stale"),
        "a write prunes the entries that can no longer revoke anything: {table:?}"
    );
}

#[test]
fn the_record_round_trips_through_its_json_document() {
    let mut table = RevocationTable::default();
    table.revoke_all_at(10);
    table.revoke_terminal_at("till-a", 20);
    table.deny_at("leaked", 30);
    let parsed = RevocationTable::parse(&table.to_json()).expect("round trip must parse");
    assert_eq!(parsed, table);
}

#[test]
fn a_corrupt_document_is_an_error_and_not_an_empty_record() {
    // Treating a corrupt row as "nothing revoked" would silently un-revoke a
    // leaked credential; the caller keeps its previous snapshot instead.
    assert!(RevocationTable::parse("not json").is_err());
    assert!(RevocationTable::parse(r#"{"global_cutoff": "soon"}"#).is_err());
}

#[test]
fn a_missing_section_parses_as_nothing_revoked_in_that_dimension() {
    let table = RevocationTable::parse(r#"{"global_cutoff": 42}"#).expect("partial document");
    assert_eq!(table.global_cutoff, 42);
    assert!(table.terminals.is_empty());
    assert!(table.denied.is_empty());
}

// ── The wiring: the NEXT authenticated request is refused ────────────

#[tokio::test]
async fn a_revoked_token_is_rejected_on_its_next_request() {
    let secret = "revoke-next-request-secret-0001";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let token = issued(&state, secret, "leaked", None);
    let claims = validate_token_with_secret(&token, Some(secret))
        .await
        .expect("the token validates before the revoke");
    let app = protected_app(state, secret);

    assert_eq!(
        call(&app, &token).await.0,
        StatusCode::OK,
        "the live token is accepted first"
    );

    revoke_token(&backend, secret, &claims.jti, None)
        .await
        .expect("recording the revocation");

    let (status, body) = call(&app, &token).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the next request is refused"
    );
    assert!(
        body.contains("token_revoked"),
        "the client must be told the credential was revoked, not that it expired; got {body}"
    );

    // And it stays refused: the JWT cache must not outrun the record.
    assert_eq!(call(&app, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_non_revoked_sibling_is_still_accepted() {
    let secret = "revoke-sibling-secret-0002";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let revoked = issued(&state, secret, "web", None);
    let sibling = issued(&state, secret, "web", None);
    let claims = validate_token_with_secret(&revoked, Some(secret))
        .await
        .unwrap();
    let app = protected_app(state, secret);

    revoke_token(&backend, secret, &claims.jti, None)
        .await
        .unwrap();

    assert_eq!(call(&app, &revoked).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        call(&app, &sibling).await.0,
        StatusCode::OK,
        "revoking one token must not revoke its siblings"
    );
}

#[tokio::test]
async fn revoking_one_terminals_tokens_leaves_another_device_working() {
    let secret = "revoke-device-secret-0003";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let till_a = issued(&state, secret, "till-a", Some("till-a"));
    let till_b = issued(&state, secret, "till-b", Some("till-b"));
    let app = protected_app(state, secret);

    revoke_terminal(&backend, secret, "till-a").await.unwrap();

    let (status, body) = call(&app, &till_a).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the revoked device is refused"
    );
    assert!(body.contains("token_revoked"), "got {body}");
    assert_eq!(
        call(&app, &till_b).await.0,
        StatusCode::OK,
        "the other device keeps selling"
    );
}

#[tokio::test]
async fn a_global_revocation_kills_outstanding_tokens_but_not_a_later_one() {
    let secret = "revoke-all-secret-0004";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let outstanding = issued(&state, secret, "web", None);
    let device = issued(&state, secret, "till", Some("till-a"));
    let app = protected_app(state, secret);

    let outcome = revoke_all(&backend, secret).await.unwrap();
    assert_eq!(outcome.scope, "all");

    assert_eq!(call(&app, &outstanding).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        call(&app, &device).await.0,
        StatusCode::UNAUTHORIZED,
        "a global revoke spares no class"
    );

    // A token minted in a LATER second survives the cutoff. Hand-encoded
    // because a real mint in the same second is (correctly, fail-closed) also
    // refused, and the test must not depend on the wall clock.
    let later = sign(secret, &claim("after-the-bump", outcome.cutoff + 1, None));
    assert_eq!(
        call(&app, &later).await.0,
        StatusCode::OK,
        "a token minted after the bump must work"
    );

    // ... and one minted exactly AT the cutoff second is refused: the coarse
    // comparison errs towards revoking.
    let same_second = sign(secret, &claim("at-the-bump", outcome.cutoff, None));
    assert_eq!(call(&app, &same_second).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn revocation_is_idempotent() {
    let secret = "revoke-idempotent-secret-0005";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let token = issued(&state, secret, "web", None);
    let claims = validate_token_with_secret(&token, Some(secret))
        .await
        .unwrap();
    let app = protected_app(state, secret);

    let first = revoke_token(&backend, secret, &claims.jti, None)
        .await
        .unwrap();
    let second = revoke_token(&backend, secret, &claims.jti, None)
        .await
        .unwrap();
    assert_eq!(first.jti, second.jti);

    // A repeated global revoke is a success too, and never un-revokes.
    let a = revoke_all(&backend, secret).await.unwrap();
    let b = revoke_all(&backend, secret).await.unwrap();
    assert_eq!(a.cutoff, b.cutoff);
    assert_eq!(call(&app, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_revocation_survives_a_process_restart() {
    let secret = "revoke-restart-secret-0006";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let token = issued(&state, secret, "web", None);
    let claims = validate_token_with_secret(&token, Some(secret))
        .await
        .unwrap();
    let app = protected_app(state, secret);

    revoke_token(&backend, secret, &claims.jti, None)
        .await
        .unwrap();

    // A restart loses only the in-memory snapshot; the record is in the store.
    forget_cache(secret);

    assert_eq!(
        call(&app, &token).await.0,
        StatusCode::UNAUTHORIZED,
        "a restart must not resurrect a revoked token"
    );
}

#[tokio::test]
async fn the_record_lands_in_the_existing_settings_store() {
    let secret = "revoke-persistence-secret-0007";
    let state = state_with(secret);
    let backend = state_backend(&state);
    let db = state.db.clone();

    revoke_token(&backend, secret, "persisted-jti", None)
        .await
        .unwrap();

    let raw = {
        let conn = db.lock().await;
        kasirmu_core::Settings::get(&conn, SETTINGS_KEY).expect("reading the settings row")
    };
    assert!(
        raw.as_deref().unwrap_or_default().contains("persisted-jti"),
        "the record must be one row in the EXISTING settings table; got {raw:?}"
    );
}

// ── The operator doors ───────────────────────────────────────────────

#[tokio::test]
async fn the_revoke_endpoint_requires_the_admin_key() {
    let secret = "handler-gate-secret-0008";
    let state = AppState {
        admin_key: Some("op-key".into()),
        ..state_with(secret)
    };
    let resp = crate::routes::tokens::revoke_token_handler(
        State(state),
        HeaderMap::new(),
        axum::Json(crate::routes::tokens::RevokeTokenRequest {
            jti: "jti".into(),
            exp: None,
        }),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_revoke_endpoint_records_the_denial() {
    let secret = "handler-token-secret-0009";
    let state = AppState {
        admin_key: Some("op-key".into()),
        ..state_with(secret)
    };
    let token = issued(&state, secret, "leaked", None);
    let claims = validate_token_with_secret(&token, Some(secret))
        .await
        .unwrap();
    let app = protected_app(state.clone(), secret);

    let resp = crate::routes::tokens::revoke_token_handler(
        State(state),
        admin_headers("op-key"),
        axum::Json(crate::routes::tokens::RevokeTokenRequest {
            jti: claims.jti.clone(),
            exp: None,
        }),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        call(&app, &token).await.0,
        StatusCode::UNAUTHORIZED,
        "the endpoint's record must be the one the request path reads"
    );
}

#[tokio::test]
async fn the_revoke_all_endpoint_records_a_cutoff() {
    let secret = "handler-all-secret-0010";
    let state = AppState {
        admin_key: Some("op-key".into()),
        ..state_with(secret)
    };
    let token = issued(&state, secret, "web", None);
    let app = protected_app(state.clone(), secret);

    let resp =
        crate::routes::tokens::revoke_all_tokens_handler(State(state), admin_headers("op-key"))
            .await
            .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(call(&app, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_terminal_revoke_endpoint_rejects_an_invalid_id() {
    let secret = "handler-bad-id-secret-0011";
    let state = AppState {
        admin_key: Some("op-key".into()),
        ..state_with(secret)
    };
    let resp = crate::routes::terminals::revoke_terminal_handler(
        State(state),
        admin_headers("op-key"),
        Path("not a terminal id".to_string()),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_terminal_revoke_endpoint_records_a_device_cutoff() {
    let secret = "handler-device-secret-0012";
    let state = AppState {
        admin_key: Some("op-key".into()),
        ..state_with(secret)
    };
    let device = issued(&state, secret, "till-a", Some("till-a"));
    let app = protected_app(state.clone(), secret);

    let resp = crate::routes::terminals::revoke_terminal_handler(
        State(state),
        admin_headers("op-key"),
        Path("till-a".to_string()),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        call(&app, &device).await.0,
        StatusCode::UNAUTHORIZED,
        "the device's tokens are refused from the next request"
    );
}

/// A revocation record written by a build that knew only `global_cutoff` still
/// parses (forward compatibility of the one JSON document).
#[test]
fn an_older_document_shape_still_parses() {
    let table =
        RevocationTable::parse(r#"{"global_cutoff": 7, "terminals": {}}"#).expect("older shape");
    assert_eq!(
        table.reason(&claim("x", 7, None)),
        Some(RevocationCause::Global)
    );
}

/// The cause labels are a wire/log contract (401 body + audit log):
/// renaming one silently breaks clients and log queries keyed on
/// them, so pin all three spellings.
#[test]
fn revocation_cause_labels_are_stable() {
    assert_eq!(RevocationCause::Global.as_str(), "global");
    assert_eq!(RevocationCause::Terminal.as_str(), "terminal");
    assert_eq!(RevocationCause::Token.as_str(), "token");
}

/// Failure injection at cold start: the store cannot be read (no
/// settings table yet) and there is no last-known snapshot. The
/// module promises a read failure never silently un-revokes, so the
/// cold failure must fail closed — and must not be cached as an
/// empty record, or revocations stay invisible for the snapshot TTL
/// after the store recovers.
#[tokio::test]
async fn a_cold_store_read_failure_fails_closed_and_retries() {
    let secret = "revoke-cold-load-secret-0008";
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
    let backend = Backend::Sqlite(Arc::new(AsyncMutex::new(conn)));
    install_backend(secret, backend.clone());
    let now = chrono::Utc::now().timestamp();

    assert_eq!(
        revoked_reason(Some(secret), &claim("leaked", now, None)).await,
        Some(RevocationCause::Global),
        "an unreadable revocation store at cold start must refuse, not un-revoke"
    );

    // The store recovers, holding a denial for exactly one token.
    // The very next read must see it: the failure was not cached as
    // an empty (or fail-closed) snapshot.
    if let Backend::Sqlite(db) = &backend {
        let db = db.lock().await;
        db.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '');",
        )
        .expect("creating the settings table");
        let mut table = RevocationTable::default();
        table.deny_at("leaked", now + 3600);
        kasirmu_core::Settings::set(&db, SETTINGS_KEY, &table.to_json())
            .expect("writing the revocation record");
    }
    assert_eq!(
        revoked_reason(Some(secret), &claim("leaked", now, None)).await,
        Some(RevocationCause::Token),
        "the recovered store must be read on the next request"
    );
    assert_eq!(
        revoked_reason(Some(secret), &claim("sibling", now, None)).await,
        None,
        "recovery must restore normal service, not stay fail-closed"
    );
}

use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use axum::body::to_bytes;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use std::sync::Arc;
use tokio::sync::Mutex;

fn state_with_admin_key(key: Option<&str>) -> AppState {
    AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: key.map(|s| s.to_owned()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    }
}

fn request_body() -> CreateTokenRequest {
    CreateTokenRequest {
        label: "test-client".into(),
        expiry_hours: Some(24),
        tenant_id: None,
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: None,
        read_permissions: None,
    }
}

fn register_terminal(conn: &rusqlite::Connection, id: &str, secret: &str) {
    conn.execute(
        "INSERT INTO sync_terminals (terminal_id, secret_hash, label)
         VALUES (?1, ?2, 'front')
         ON CONFLICT(terminal_id) DO UPDATE SET secret_hash = excluded.secret_hash",
        rusqlite::params![id, crate::routes::terminals::hash_secret(secret)],
    )
    .unwrap();
}

fn body_with_credentials(label: &str, client_id: &str, client_secret: &str) -> CreateTokenRequest {
    CreateTokenRequest {
        label: label.into(),
        expiry_hours: Some(24),
        tenant_id: None,
        client_id: Some(client_id.into()),
        client_secret: Some(client_secret.into()),
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: None,
        read_permissions: None,
    }
}

fn request_with_header(key: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(k) = key {
        headers.insert(
            header::HeaderName::from_static(ADMIN_KEY_HEADER),
            k.parse().unwrap(),
        );
    }
    headers
}

#[tokio::test]
async fn token_minting_is_open_when_no_admin_key_configured() {
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(request_body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(json["token"]["token"].as_str().unwrap().len() > 20);
}

#[tokio::test]
async fn token_minting_rejects_missing_admin_key_when_configured() {
    let response = create_token_handler(
        State(state_with_admin_key(Some("sekret"))),
        HeaderMap::new(),
        None,
        Json(request_body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn token_minting_rejects_wrong_admin_key() {
    let response = create_token_handler(
        State(state_with_admin_key(Some("sekret"))),
        request_with_header(Some("wrong-key")),
        None,
        Json(request_body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn token_minting_allows_matching_admin_key() {
    let response = create_token_handler(
        State(state_with_admin_key(Some("sekret"))),
        request_with_header(Some("sekret")),
        None,
        Json(request_body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn create_token_returns_200_with_jwt() {
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(request_body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(json["token"]["token"].as_str().unwrap().len() > 20);
    assert_eq!(json["token"]["token_id"].as_str().unwrap().len(), 36); // UUID
}

#[tokio::test]
async fn terminal_credentials_mint_token_without_admin_key() {
    // ADR sync-auth-hardening P3: a registered terminal mints its own
    // scoped token with client credentials — even when the server is
    // gated with an admin key and none is presented.
    let state = state_with_admin_key(Some("sekret"));
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }

    let response = create_token_handler(
        State(state),
        HeaderMap::new(), // no admin key
        None,
        Json(body_with_credentials(
            "pos-terminal",
            "term-1",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(json["token"]["token"].as_str().unwrap().len() > 20);
}

#[tokio::test]
async fn terminal_credentials_rejected_when_secret_wrong() {
    let state = state_with_admin_key(None);
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }

    let response = create_token_handler(
        State(state),
        HeaderMap::new(),
        None,
        Json(body_with_credentials(
            "pos-terminal",
            "term-1",
            "wrong-secret",
        )),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn terminal_credentials_rejected_for_unknown_terminal() {
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(body_with_credentials("pos-terminal", "ghost", "any-secret")),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn create_token_defaults_expiry() {
    let body = CreateTokenRequest {
        label: "default-expiry".into(),
        expiry_hours: None,
        tenant_id: None,
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: None,
        read_permissions: None,
    };
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    // expires_at should be present and non-empty
    assert!(!json["token"]["expires_at"].as_str().unwrap().is_empty());
}

#[test]
fn create_token_request_deserialization() {
    let json = r#"{"label":"my-token","expiry_hours":12}"#;
    let req: CreateTokenRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.label, "my-token");
    assert_eq!(req.expiry_hours, Some(12));
    assert_eq!(req.tenant_id, None);
    assert_eq!(req.preset, None);
    assert_eq!(req.permissions, None);
    assert_eq!(req.full_access, None);
    assert_eq!(req.read_preset, None);
    assert_eq!(req.read_permissions, None);
}

#[test]
fn create_token_response_is_serializable() {
    let resp = CreateTokenResponse {
        token: TokenResponse {
            token: "fake.jwt.token".into(),
            expires_at: "2026-07-07T00:00:00Z".into(),
            token_id: "abc-123".into(),
        },
    };
    let json = serde_json::to_string(&resp).unwrap();
    assert!(json.contains("fake.jwt.token"));
}

// ── API-2: constant-time admin-key comparison ─────────────────────

#[test]
fn admin_key_compare_accepts_exact_match() {
    let headers = request_with_header(Some("sekret"));
    assert!(admin_key_authorised(&headers, Some("sekret")));
}

#[test]
fn admin_key_compare_rejects_wrong_key_and_prefixes() {
    // Wrong key of the same length, and shorter prefixes/suffixes of the
    // real key — all must be rejected (the HMAC compare makes the timing
    // of these branches uniform).
    for probe in ["wrong-key-length", "sek", "sekret-extra", ""] {
        let headers = request_with_header(Some(probe));
        assert!(
            !admin_key_authorised(&headers, Some("sekret")),
            "probe '{probe}' must be rejected"
        );
    }
}

#[test]
fn admin_key_compare_dev_mode_still_open_without_configured_key() {
    let headers = request_with_header(Some("anything"));
    assert!(admin_key_authorised(&headers, None));
    let empty = request_with_header(None);
    assert!(admin_key_authorised(&empty, None));
}

#[test]
fn admin_key_compare_rejects_missing_header_when_configured() {
    let headers = request_with_header(None);
    assert!(!admin_key_authorised(&headers, Some("sekret")));
}

/// The admin factor is a credential header like `Authorization`:
/// a repeated `X-Admin-Key` must refuse rather than first-wins,
/// so no intermediary reading a different value can disagree with
/// this door about which key was presented.
#[test]
fn admin_key_compare_rejects_duplicate_header() {
    for values in [
        ["sekret", "wrong"],
        ["wrong", "sekret"],
        ["sekret", "sekret"],
    ] {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(
                header::HeaderName::from_static(ADMIN_KEY_HEADER),
                value.parse().unwrap(),
            );
        }
        assert!(
            !admin_key_authorised(&headers, Some("sekret")),
            "duplicate X-Admin-Key {values:?} must refuse"
        );
    }
}

// ── Read-tier mint authz (spec 0047 F2) ─────────────────────────────

#[tokio::test]
async fn admin_mint_with_read_preset_carries_permissions() {
    let state = state_with_admin_key(None);
    let body = CreateTokenRequest {
        label: "dashboard-client".into(),
        expiry_hours: Some(1),
        tenant_id: Some("tenant-a".into()),
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: Some("dashboard".into()),
        read_permissions: None,
    };
    let response = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
        .await
        .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let token_str = json["token"]["token"].as_str().unwrap();
    let claims = crate::auth::validate_token(token_str).await.unwrap();
    let perms = claims.permissions.unwrap();
    assert!(perms.contains(&"products:read".to_string()));
    assert!(perms.contains(&"reports:view".to_string()));
    assert!(perms.contains(&"analytics:view".to_string()));
    assert!(!perms.contains(&"sales:view".to_string())); // PII-excluded
}

#[tokio::test]
async fn admin_mint_with_unknown_preset_returns_422() {
    let state = state_with_admin_key(None);
    let body = CreateTokenRequest {
        label: "bad-client".into(),
        expiry_hours: Some(1),
        tenant_id: None,
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: Some("superuser".into()),
        read_permissions: None,
    };
    let response = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
        .await
        .into_response();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "unknown_preset");
}

#[tokio::test]
async fn admin_mint_with_unknown_permission_returns_422() {
    let state = state_with_admin_key(None);
    let body = CreateTokenRequest {
        label: "bad-client".into(),
        expiry_hours: Some(1),
        tenant_id: None,
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: None,
        read_permissions: Some(vec!["products:read".into(), "not:a_key".into()]),
    };
    let response = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
        .await
        .into_response();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "unknown_permission");
}

/// ADR-87 D8 at the mint door: an explicit list naming a registered
/// but never-grantable key, a wildcard, or an operator key is refused
/// 422 and names the rejected key; no token is minted. Before the
/// allowlist all three minted.
#[tokio::test]
async fn admin_mint_rejects_non_allowlisted_permissions_422() {
    for key in ["sales:void", "reference:*", "settings:edit"] {
        let mut body = request_body();
        body.read_permissions = Some(vec![key.into()]);
        let response = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            None,
            Json(body),
        )
        .await
        .into_response();
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{key} must not mint"
        );
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "unknown_permission", "{key}");
        assert_eq!(
            json["rejected"],
            serde_json::json!([key]),
            "the refusal names the rejected key"
        );
        assert!(json.get("token").is_none(), "no token may be minted");
    }
}

/// The grantable side of the allowlist mints through the same field:
/// the three ADR-87 D7 write keys, the order-push pair, the read-class
/// topology key, and the pending-read three, carried verbatim.
#[tokio::test]
async fn admin_mint_accepts_allowlisted_write_and_pending_read_keys() {
    let keys = [
        "reference:write",
        "sales:status_update",
        "products:upload_images",
        "sales:process",
        "sales:override_price",
        "topology:read",
        "reports:view",
        "analytics:view",
        "audit:view",
    ];
    let mut body = request_body();
    body.read_permissions = Some(keys.iter().map(|k| k.to_string()).collect());
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let claims = crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(
        claims.permissions.expect("explicit list must be carried"),
        keys.iter().map(|k| k.to_string()).collect::<Vec<_>>()
    );
}

/// Every named preset — read and integration alike — mints and
/// carries exactly its server-side key list.
#[tokio::test]
async fn admin_mint_each_preset_carries_its_key_list() {
    for name in crate::read_tiers::PRESET_NAMES {
        let preset = crate::read_tiers::resolve_preset(name).unwrap();
        let mut body = request_body();
        body.read_preset = Some(name.into());
        let response = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            None,
            Json(body),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::OK, "preset {name}");
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let claims = crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(
            claims.permissions.expect("preset must be carried"),
            preset.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
            "preset {name}"
        );
    }
}

#[tokio::test]
async fn terminal_mint_binds_terminal_preset() {
    let state = state_with_admin_key(Some("sekret"));
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }

    let response = create_token_handler(
        State(state),
        HeaderMap::new(), // no admin key — terminal path
        None,
        Json(body_with_credentials(
            "pos-terminal",
            "term-1",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let token_str = json["token"]["token"].as_str().unwrap();
    let claims = crate::auth::validate_token(token_str).await.unwrap();
    let perms = claims
        .permissions
        .expect("terminal token must carry permissions");
    assert!(perms.contains(&"products:read".to_string()));
    assert!(perms.contains(&"categories:read".to_string()));
    assert!(perms.contains(&"reference:read".to_string()));
    assert!(perms.contains(&"plan:read".to_string()));
    // Terminal preset must never carry PII-scoped keys.
    assert!(!perms.contains(&"sales:view".to_string()));
}

// ── C39: the single-tenant surface must not accept a tenant label ──────

/// A request body carrying a non-default tenant, minted through the ADMIN
/// path with a matching key — the exact shape the embedded surface accepts
/// today.
fn body_with_tenant(label: &str, tenant: &str) -> CreateTokenRequest {
    CreateTokenRequest {
        label: label.into(),
        expiry_hours: Some(1),
        tenant_id: Some(tenant.into()),
        client_id: None,
        client_secret: None,
        preset: None,
        permissions: None,
        full_access: None,
        read_preset: None,
        read_permissions: None,
    }
}

/// THE EMBEDDED SURFACE (C39): the marker is present, so a caller-supplied
/// non-default tenant is REFUSED — the token is never minted, which is what
/// makes the C34 trap unreachable rather than merely fenced at the write.
///
/// Refusal (not silent dropping) is deliberate: a dropped claim would mint a
/// token whose scope differs from what the caller asked for, and every later
/// request would be judged against a tenant the caller never agreed to.
#[tokio::test]
async fn single_tenant_surface_refuses_a_caller_supplied_tenant() {
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Some(Extension(SingleTenantSurface)),
        Json(body_with_tenant("script", "tenant-other")),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "the single-tenant surface must not mint a token scoped to another tenant"
    );
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "tenant_claim_not_supported");
}

/// The refusal must not break the surface's own tokens: the UI mint passes no
/// tenant at all, and an explicit `"default"` is the one value this store can
/// honour. Both must still mint.
#[tokio::test]
async fn single_tenant_surface_still_mints_without_a_foreign_tenant() {
    for tenant in [None, Some("default")] {
        let body = CreateTokenRequest {
            label: "ui-script".into(),
            expiry_hours: Some(1),
            tenant_id: tenant.map(|t| t.to_string()),
            client_id: None,
            client_secret: None,
            preset: None,
            permissions: None,
            full_access: None,
            read_preset: None,
            read_permissions: None,
        };
        let response = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            Some(Extension(SingleTenantSurface)),
            Json(body),
        )
        .await
        .into_response();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "tenant {tenant:?} must still mint on the single-tenant surface"
        );
    }
}

/// THE CLOUD SURFACE MUST KEEP WORKING — asserted, not assumed, because
/// breaking the cloud mint would be a far worse defect than the one being
/// fixed. The cloud server never inserts the marker, so the handler receives
/// `None` and the caller-supplied tenant is minted into the claims exactly as
/// before.
#[tokio::test]
async fn multi_tenant_surface_still_accepts_a_caller_supplied_tenant() {
    let response = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None, // no marker: the cloud surface
        Json(body_with_tenant("cloud-script", "tenant-other")),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "the cloud surface must still mint a tenant-scoped token"
    );

    // The claim actually reaches the token — not just a 200.
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let token_str = json["token"]["token"].as_str().unwrap();
    let claims = crate::auth::validate_token(token_str).await.unwrap();
    assert_eq!(
        claims.tenant_id.as_deref(),
        Some("tenant-other"),
        "the cloud mint must carry the caller-supplied tenant into the claims"
    );
}

/// Admin mint must refuse a blank/padded (or otherwise invalid) tenant
/// claim instead of minting it verbatim into the JWT: a padded tenant
/// scopes the token to a tenant no other door will ever name.
#[tokio::test]
async fn admin_mint_refuses_blank_or_padded_tenant() {
    for tenant in ["", "   ", " tenant-a", "tenant-a ", "tenant a"] {
        let response = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            None,
            Json(body_with_tenant("script", tenant)),
        )
        .await
        .into_response();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "tenant {tenant:?} must be refused, not minted"
        );
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "invalid_tenant", "tenant {tenant:?}");
    }
}

/// The terminal client-credentials path takes its tenant from the registered
/// `sync_terminals` row, never the body — so it is unaffected by the C39
/// refusal, and it is already closed on the embedded surface by
/// `allow_terminal_credentials = false`. This pins that the marker does not
/// accidentally start gating it here.
#[tokio::test]
async fn terminal_credentials_path_is_unaffected_by_the_single_tenant_marker() {
    let state = state_with_admin_key(Some("sekret"));
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }

    let response = create_token_handler(
        State(state),
        HeaderMap::new(), // no admin key — terminal path
        Some(Extension(SingleTenantSurface)),
        Json(body_with_credentials(
            "pos-terminal",
            "term-1",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
}

/// A broken sync_terminals table during client-credentials mint is a
/// 500 — never a 401 (which would tell a healthy terminal its secret
/// is wrong and send the operator rotating credentials) and never a
/// token.
#[tokio::test]
async fn terminal_verify_db_failure_is_500_not_401() {
    let state = state_with_admin_key(None);
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE sync_terminals").unwrap();
    }
    let resp = create_token_handler(
        State(state),
        HeaderMap::new(),
        None,
        Json(body_with_credentials("till", "term-1", "device-secret")),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "token generation failed");
}

// ── Mint/revoke refusal and failure arms ─────────────────────────────

/// The embedder opt-out is a refusal, not a fallback: even VALID terminal
/// credentials mint nothing on a surface that disabled the path, and the
/// answer names the reason instead of looking like a wrong secret (401).
#[tokio::test]
async fn terminal_credentials_disabled_refuses_even_valid_credentials() {
    let mut state = state_with_admin_key(None);
    state.allow_terminal_credentials = false;
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }
    let resp = create_token_handler(
        State(state),
        HeaderMap::new(),
        None,
        Json(body_with_credentials(
            "pos-terminal",
            "term-1",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "terminal_credentials_disabled");
    assert!(json.get("token").is_none(), "no token may be minted");
}

/// A blank or oversized jti names no token this server minted: refuse it
/// as a client error rather than recording a denial that can never match
/// (and reporting success for a revocation that revoked nothing).
#[tokio::test]
async fn revoke_token_rejects_blank_and_oversized_jti() {
    let mut state = state_with_admin_key(Some("op-key"));
    state.api_secret = "revoke-bad-jti-secret-0723".into();
    for jti in ["".to_string(), "   ".to_string(), "x".repeat(129)] {
        let resp = revoke_token_handler(
            State(state.clone()),
            request_with_header(Some("op-key")),
            Json(RevokeTokenRequest { jti, exp: None }),
        )
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "invalid_jti");
    }
}

/// The operator pasting a jti with surrounding whitespace still revokes
/// that token: the handler trims before recording, and the answer names
/// the trimmed id that was actually denied.
#[tokio::test]
async fn revoke_token_trims_a_padded_jti() {
    let mut state = state_with_admin_key(Some("op-key"));
    state.api_secret = "revoke-padded-jti-secret-0723".into();
    let resp = revoke_token_handler(
        State(state),
        request_with_header(Some("op-key")),
        Json(RevokeTokenRequest {
            jti: "  padded-jti-0723  ".into(),
            exp: None,
        }),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["revoked"], "token");
    assert_eq!(json["jti"], "padded-jti-0723");
}

/// Revoke-all is the signing-secret-compromised door: without the admin
/// key it must refuse exactly like minting, never stamp a cutoff for an
/// unauthenticated caller.
#[tokio::test]
async fn revoke_all_requires_the_admin_key() {
    let mut state = state_with_admin_key(Some("op-key"));
    state.api_secret = "revoke-all-gate-secret-0723".into();
    for headers in [HeaderMap::new(), request_with_header(Some("wrong-key"))] {
        let resp = revoke_all_tokens_handler(State(state.clone()), headers)
            .await
            .into_response();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "invalid_admin_key");
    }
}

/// A revocation that cannot persist is not a revocation: when the record
/// store is broken the endpoint answers 500, never a 200 that would leave
/// a live credential behind while the operator believes it dead.
#[tokio::test]
async fn revoke_token_store_failure_is_500_not_success() {
    let mut state = state_with_admin_key(Some("op-key"));
    state.api_secret = "revoke-store-fail-secret-0723".into();
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let resp = revoke_token_handler(
        State(state),
        request_with_header(Some("op-key")),
        Json(RevokeTokenRequest {
            jti: "leaked-jti-0723".into(),
            exp: None,
        }),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "revocation_failed");
}

/// Same contract on the revoke-all door: a broken store is a loud 500,
/// not a cutoff that exists only in this process's memory.
#[tokio::test]
async fn revoke_all_store_failure_is_500_not_success() {
    let mut state = state_with_admin_key(Some("op-key"));
    state.api_secret = "revoke-all-store-fail-secret-0723".into();
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let resp = revoke_all_tokens_handler(State(state), request_with_header(Some("op-key")))
        .await
        .into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "revocation_failed");
}

// ── Expiry floor + terminal self-elevation ───────────────────────────

/// The IPC mint door clamps expiry to `1..=MAX`; the HTTP doors passed the
/// caller's value straight to the funnel, whose only bound is the ceiling.
/// A zero/negative expiry therefore minted an already-dead token, and an
/// extreme negative overflowed chrono's duration arithmetic in the handler
/// — a panic a mere terminal credential could trigger at will. Both HTTP
/// doors now floor the request at one hour, mirroring the ceiling clamp.
#[tokio::test]
async fn mint_floors_a_non_positive_expiry_at_one_hour() {
    for expiry in [0, -1, i64::MIN] {
        let mut body = request_body();
        body.expiry_hours = Some(expiry);
        let resp = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            None,
            Json(body),
        )
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK, "expiry_hours={expiry}");
        let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let claims = crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
            .await
            .expect("a floored token must validate, not be born expired");
        assert_eq!(
            claims.exp - claims.iat,
            3600,
            "expiry_hours={expiry} must floor at exactly one hour"
        );
    }
}

/// Same floor on the terminal client-credentials door: the credential is
/// the lower-privilege one, so it is the door that must not be able to
/// panic the handler with an extreme expiry.
#[tokio::test]
async fn terminal_mint_floors_a_non_positive_expiry_at_one_hour() {
    let state = state_with_admin_key(Some("sekret"));
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }
    let mut body = body_with_credentials("pos-terminal", "term-1", "device-secret-abc");
    body.expiry_hours = Some(i64::MIN);
    let resp = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
        .await
        .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let claims = crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
        .await
        .expect("a floored terminal token must validate");
    assert_eq!(claims.exp - claims.iat, 3600);
    assert_eq!(claims.terminal_id.as_deref(), Some("term-1"));
}

/// A terminal credential binds the `terminal` preset and its registered
/// tenant server-side: scope fields (primary, alias, and the
/// full-access opt-in alike) and a tenant claim in the body are
/// the admin door's vocabulary and must not widen a device token, however
/// the caller spells them.
#[tokio::test]
async fn terminal_mint_cannot_self_elevate_via_body_fields() {
    let state = state_with_admin_key(Some("sekret"));
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-1", "device-secret-abc");
    }
    let mut body = body_with_credentials("pos-terminal", "term-1", "device-secret-abc");
    body.tenant_id = Some("someone-elses-store".into());
    body.preset = Some("accounting".into());
    body.permissions = Some(vec!["sales:view".into(), "reports:view".into()]);
    body.full_access = Some(true);
    body.read_preset = Some("dashboard".into());
    body.read_permissions = Some(vec!["sales:view".into()]);
    let resp = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
        .await
        .into_response();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let claims = crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(
        claims.permissions.expect("terminal preset must be bound"),
        crate::read_tiers::TERMINAL_PRESET
            .iter()
            .map(|k| k.to_string())
            .collect::<Vec<_>>(),
        "body read fields must not widen a terminal token"
    );
    assert_eq!(
        claims.tenant_id, None,
        "tenant comes from the registration, never the body"
    );
    assert_eq!(claims.terminal_id.as_deref(), Some("term-1"));
}

/// Half a credential pair is not a credential: a lone `client_id` (or lone
/// secret) must not enter the terminal path at all — with an admin key
/// configured it is judged as an unauthenticated admin mint and refused,
/// naming the admin key rather than the device secret.
#[tokio::test]
async fn half_a_terminal_credential_pair_does_not_open_the_terminal_path() {
    for (client_id, client_secret) in [(Some("term-1"), None), (None, Some("device-secret-abc"))] {
        let state = state_with_admin_key(Some("sekret"));
        {
            let conn = state.db.lock().await;
            register_terminal(&conn, "term-1", "device-secret-abc");
        }
        let mut body = request_body();
        body.client_id = client_id.map(str::to_owned);
        body.client_secret = client_secret.map(str::to_owned);
        let resp = create_token_handler(State(state), HeaderMap::new(), None, Json(body))
            .await
            .into_response();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "invalid_admin_key");
        assert!(json.get("token").is_none(), "no token may be minted");
    }
}

/// ADR-87 D4 pin: `POST /api/v1/tokens` mints JWTs only. There is
/// no HTTP door that creates a named API key — a script holding
/// the admin key must not be able to create a persistent
/// credential; key mint/list/revoke are IPC-only. Even an
/// admin-key mint with a preset writes no `api_keys` row and the
/// returned credential is never `kasir_`-shaped.
#[tokio::test]
async fn token_mint_never_creates_an_api_key() {
    let state = state_with_admin_key(Some("sekret"));
    let mut body = request_body();
    body.read_preset = Some("dashboard".into());
    let response = create_token_handler(
        State(state.clone()),
        request_with_header(Some("sekret")),
        None,
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let minted = json["token"]["token"].as_str().unwrap();
    assert!(
        !minted.starts_with("kasir_"),
        "HTTP mint must never return a named API key"
    );
    let db = state.db.lock().await;
    let keys: i64 = db
        .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(keys, 0, "HTTP mint must not write api_keys rows");
}

// ── Unified mint scope fields (ADR-87 D8/D9 Stage A, slice 5C) ──────
//
// Bodies are built from JSON so the wire field names themselves are
// pinned: `preset` / `permissions` / `full_access` are primary,
// `read_preset` / `read_permissions` deprecated aliases.

async fn mint_json(mut body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    body["label"] = serde_json::json!("unified-mint");
    let body: CreateTokenRequest = serde_json::from_value(body).unwrap();
    let resp = create_token_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        None,
        Json(body),
    )
    .await
    .into_response();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn minted_permissions(json: &serde_json::Value) -> Option<Vec<String>> {
    crate::auth::validate_token(json["token"]["token"].as_str().unwrap())
        .await
        .unwrap()
        .permissions
}

fn dashboard_permissions() -> Option<Vec<String>> {
    Some(
        crate::read_tiers::DASHBOARD_PRESET
            .iter()
            .map(|k| k.to_string())
            .collect(),
    )
}

/// Stage A (ADR-87 D9): a scopeless admin mint defaults to the
/// `dashboard` read preset instead of legacy full access;
/// `full_access: false` alone is the same scopeless request.
#[tokio::test]
async fn scopeless_mint_defaults_to_dashboard_preset() {
    for body in [
        serde_json::json!({}),
        serde_json::json!({"full_access": false}),
    ] {
        let (status, json) = mint_json(body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            minted_permissions(&json).await,
            dashboard_permissions(),
            "scopeless mint {body} must carry the dashboard preset"
        );
    }
}

/// Legacy full access survives Stage A only as the explicit,
/// warned opt-in: `full_access: true` alone mints `permissions:
/// None`.
#[tokio::test]
async fn full_access_true_alone_mints_legacy() {
    let (status, json) = mint_json(serde_json::json!({"full_access": true})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(minted_permissions(&json).await, None);
}

/// Primary fields mint exactly what they name, under the same
/// allowlist/preset validation as the deprecated aliases.
#[tokio::test]
async fn primary_preset_and_permissions_fields_mint() {
    let (status, json) = mint_json(serde_json::json!({"preset": "accounting"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        minted_permissions(&json).await,
        Some(vec![
            "sales:view".to_string(),
            "inventory:view".to_string(),
            "reports:view".to_string(),
        ])
    );

    let (status, json) =
        mint_json(serde_json::json!({"permissions": ["sales:view", "inventory:adjust"]})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        minted_permissions(&json).await,
        Some(vec![
            "sales:view".to_string(),
            "inventory:adjust".to_string()
        ])
    );

    let (status, json) = mint_json(serde_json::json!({"preset": "superuser"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json["error"], "unknown_preset");

    let (status, json) = mint_json(serde_json::json!({"permissions": ["sales:void"]})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json["error"], "unknown_permission");
    assert_eq!(json["rejected"], serde_json::json!(["sales:void"]));
}

/// Preset + explicit list is a conflict under every naming — the
/// old "explicit list silently overrides the preset" rule is gone,
/// because a scope the caller wrote two ways is a scope nobody
/// reviewed. No token is minted.
#[tokio::test]
async fn preset_and_permissions_together_conflict_422() {
    for body in [
        serde_json::json!({"preset": "dashboard", "permissions": ["products:read"]}),
        serde_json::json!({"read_preset": "dashboard", "permissions": ["products:read"]}),
        serde_json::json!({"preset": "dashboard", "read_permissions": ["products:read"]}),
        serde_json::json!({"read_preset": "superuser", "read_permissions": ["products:read"]}),
    ] {
        let (status, json) = mint_json(body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(json["error"], "conflicting_scope_fields", "{body}");
        assert!(
            json.get("token").is_none(),
            "no token may be minted: {body}"
        );
    }
}

/// The deprecated aliases may repeat the primary field only with
/// the identical value; a differing duplicate is a conflict, never
/// a silent winner.
#[tokio::test]
async fn alias_duplicates_must_agree() {
    let (status, json) =
        mint_json(serde_json::json!({"preset": "dashboard", "read_preset": "dashboard"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(minted_permissions(&json).await, dashboard_permissions());

    let (status, json) = mint_json(serde_json::json!({
        "permissions": ["products:read"],
        "read_permissions": ["products:read"],
    }))
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        minted_permissions(&json).await,
        Some(vec!["products:read".to_string()])
    );

    for body in [
        serde_json::json!({"preset": "dashboard", "read_preset": "audit"}),
        serde_json::json!({
            "permissions": ["products:read"],
            "read_permissions": ["sales:view"],
        }),
    ] {
        let (status, json) = mint_json(body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(json["error"], "conflicting_scope_fields", "{body}");
        assert!(
            json.get("token").is_none(),
            "no token may be minted: {body}"
        );
    }
}

/// `full_access: true` combined with any scope field is a
/// conflict: the caller must choose legacy or scoped, explicitly.
#[tokio::test]
async fn full_access_true_with_any_scope_conflicts_422() {
    for body in [
        serde_json::json!({"full_access": true, "preset": "dashboard"}),
        serde_json::json!({"full_access": true, "read_preset": "dashboard"}),
        serde_json::json!({"full_access": true, "permissions": ["products:read"]}),
        serde_json::json!({"full_access": true, "read_permissions": ["products:read"]}),
    ] {
        let (status, json) = mint_json(body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(json["error"], "conflicting_scope_fields", "{body}");
        assert!(
            json.get("token").is_none(),
            "no token may be minted: {body}"
        );
    }
    // `full_access: false` alongside a scope is not a conflict.
    let (status, json) =
        mint_json(serde_json::json!({"full_access": false, "preset": "audit"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        minted_permissions(&json).await,
        Some(vec!["audit:view".to_string(), "reports:view".to_string()])
    );
}

/// An explicitly empty permission list names no scope at all:
/// refused, rather than minting a token that can do nothing (or,
/// worse, falling through to a default the caller did not ask for).
#[tokio::test]
async fn empty_permissions_list_is_422() {
    for body in [
        serde_json::json!({"permissions": []}),
        serde_json::json!({"read_permissions": []}),
    ] {
        let (status, json) = mint_json(body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(json["error"], "empty_permissions", "{body}");
        assert!(
            json.get("token").is_none(),
            "no token may be minted: {body}"
        );
    }
}

/// A legacy `sync_terminals` row carrying a blank tenant (registered
/// before the register door refused one, or written directly) must not
/// keep minting: the token would carry the shared blank-tenant claim
/// every other door refuses. The mint answers the same
/// `invalid_credentials` as a secret mismatch -- the registration, not
/// the presented secret, is what an operator must fix, and naming the
/// stored shape would confirm the row exists to a credential holder.
#[tokio::test]
async fn terminal_credentials_with_a_blank_stored_tenant_mint_nothing() {
    let state = state_with_admin_key(None);
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO sync_terminals (terminal_id, secret_hash, label, tenant_id)
             VALUES ('term-blank-tenant', ?1, 'front', '')",
            rusqlite::params![crate::routes::terminals::hash_secret("device-secret-abc")],
        )
        .unwrap();
    }
    let response = create_token_handler(
        State(state),
        HeaderMap::new(),
        None,
        Json(body_with_credentials(
            "pos-terminal",
            "term-blank-tenant",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "a blank stored tenant must not mint a blank-tenant token"
    );
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "invalid_credentials");
}

/// A blank label mints a blank `sub`: the actor every write-audit row
/// and topology publish would record as nobody. The local mint door
/// defaults a blank label; this door refuses it instead of minting a
/// credential validation will not honour -- on both the admin and
/// the terminal-credentials paths, since the label is caller-chosen
/// on each.
#[tokio::test]
async fn a_blank_label_mints_nothing_on_either_path() {
    for label in ["", "   "] {
        let mut body = request_body();
        body.label = label.into();
        let response = create_token_handler(
            State(state_with_admin_key(None)),
            HeaderMap::new(),
            None,
            Json(body),
        )
        .await
        .into_response();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "admin mint with label {label:?} must be refused"
        );
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "invalid_label");
    }

    let state = state_with_admin_key(None);
    {
        let conn = state.db.lock().await;
        register_terminal(&conn, "term-blank-label", "device-secret-abc");
    }
    let response = create_token_handler(
        State(state),
        HeaderMap::new(),
        None,
        Json(body_with_credentials(
            "  ",
            "term-blank-label",
            "device-secret-abc",
        )),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "terminal mint with a blank label must be refused"
    );
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "invalid_label");
}

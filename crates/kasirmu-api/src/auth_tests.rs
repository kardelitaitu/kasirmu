use super::*;
use crate::AppState;

#[tokio::test]
async fn create_and_validate() {
    let resp = create_token("test-script", Some(1), Some("default"), None).unwrap();
    let claims = validate_token(&resp.token).await.unwrap();
    assert_eq!(claims.sub, "test-script");
    assert_eq!(claims.jti, resp.token_id);
}

#[tokio::test]
async fn bad_token_is_rejected() {
    assert!(validate_token("not.a.jwt").await.is_err());
}

#[tokio::test]
async fn tampered_token_is_rejected() {
    let resp = create_token("tamper", Some(24), Some("default"), None).unwrap();
    // Append junk to invalidate the signature.
    let bad = format!("{}x", resp.token);
    assert!(validate_token(&bad).await.is_err());
}

#[tokio::test]
async fn expired_token_is_rejected() {
    // Create a token that was already expired 1 hour ago.
    let resp = create_token("expired", Some(-1), None, None).unwrap();
    let result = validate_token(&resp.token).await;
    assert!(result.is_err(), "expired token should be rejected");
}

/// A cached token must not be served past its own `exp`.
///
/// This is the one defect the other expiry tests structurally cannot reach.
/// `cache.insert` (auth.rs) runs only AFTER `decode` succeeds, so an
/// already-expired token is never cached and re-validating one proves
/// nothing. The cache was bounded only by JWT_CACHE_TTL_SECS (60s), so the
/// defect needed a token that was cached while still VALID and then expired
/// while its entry was still inside the TTL -- valid-then-expired, with the
/// entry surviving. That is the window this test constructs directly.
///
/// The entry is seeded into JWT_CACHE by hand (the same shape
/// `validate_token_with_secret` writes: claims plus a fresh `Instant`), with
/// an `exp` one second in the past and a `cached_at` of now -- i.e. exactly
/// the state the old code would have honoured for another minute. The secret
/// must match what `validate_token` resolves, so the cache key lines up.
#[tokio::test]
async fn a_cached_entry_is_not_served_past_the_tokens_expiry() {
    let secret = signing_secret_for_tests();
    let token = "seeded-expiring-token";
    let now = chrono::Utc::now();

    // Claims whose `exp` is already in the past, cached as if just validated
    // a moment before expiry. This is the exact overlap the old TTL-only
    // guard got wrong.
    let claims = ApiTokenClaims {
        sub: "cache-seeded".into(),
        jti: uuid::Uuid::now_v7().to_string(),
        exp: (now.timestamp() - 1) as usize,
        iat: (now.timestamp() - 3600) as usize,
        tenant_id: None,
        terminal_id: None,
        permissions: None,
    };
    {
        let mut cache = JWT_CACHE.write().await;
        cache.insert(&secret, token, claims.clone(), std::time::Instant::now());
    }

    // The seeded entry is fresh and unexpired-by-TTL, so ONLY the `exp`
    // check can reject it. Without that check this returns the cached claims
    // and the assertion fails -- which is what makes this a regression test.
    let result = validate_token(token).await;
    assert!(
        result.is_err(),
        "a cached entry past the token's exp must be rejected, not served"
    );

    // Clean up so the seeded entry cannot leak into another test in this
    // process (JWT_CACHE is a process-global static).
    let mut cache = JWT_CACHE.write().await;
    cache.remove(&secret, token);
}

#[tokio::test]
async fn empty_token_is_rejected() {
    assert!(validate_token("").await.is_err());
}

#[tokio::test]
async fn whitespace_only_token_is_rejected() {
    assert!(validate_token("   ").await.is_err());
}

#[tokio::test]
async fn create_token_default_expiry_works() {
    // None expiry should default to 24 hours and produce a valid token.
    let resp = create_token("default-exp", None, Some("default"), None).unwrap();
    assert!(!resp.token.is_empty());
    assert!(!resp.expires_at.is_empty());
    assert!(!resp.token_id.is_empty());
    let claims = validate_token(&resp.token).await.unwrap();
    assert_eq!(claims.sub, "default-exp");
}

#[test]
fn token_id_is_uuid_v4_format() {
    let resp = create_token("uuid-test", Some(1), Some("default"), None).unwrap();
    assert_eq!(resp.token_id.len(), 36, "UUID v4 should be 36 chars");
    assert_eq!(
        resp.token_id.matches('-').count(),
        4,
        "UUID should have 4 hyphens"
    );
}

#[test]
fn expires_at_is_valid_rfc3339() {
    let resp = create_token("rfc3339", Some(1), Some("default"), None).unwrap();
    // RFC 3339: "2025-01-15T10:30:00+00:00" or "2025-01-15T10:30:00Z"
    assert!(
        resp.expires_at.contains('T'),
        "should contain 'T' separator"
    );
    assert!(
        resp.expires_at.ends_with('Z') || resp.expires_at.contains('+'),
        "should end with Z or contain timezone offset"
    );
    // Should be parseable by chrono.
    let parsed = chrono::DateTime::parse_from_rfc3339(&resp.expires_at);
    assert!(
        parsed.is_ok(),
        "expires_at should parse as RFC 3339: {}",
        resp.expires_at
    );
}

#[tokio::test]
async fn claims_have_non_empty_fields() {
    let resp = create_token("fields", Some(1), Some("default"), None).unwrap();
    let claims = validate_token(&resp.token).await.unwrap();
    assert!(!claims.sub.is_empty());
    assert!(!claims.jti.is_empty());
    assert!(claims.exp > 0);
    assert!(claims.iat > 0);
}

#[tokio::test]
async fn claims_exp_is_after_iat() {
    let resp = create_token("time-order", Some(1), Some("default"), None).unwrap();
    let claims = validate_token(&resp.token).await.unwrap();
    assert!(claims.exp > claims.iat, "exp should be after iat");
}

#[test]
fn two_tokens_have_different_ids() {
    let a = create_token("a", Some(1), Some("default"), None).unwrap();
    let b = create_token("b", Some(1), Some("default"), None).unwrap();
    assert_ne!(a.token_id, b.token_id, "each token should have a unique ID");
    assert_ne!(a.token, b.token, "each token should have a unique JWT");
}

#[test]
fn token_response_serialization() {
    let resp = TokenResponse {
        token: "fake.jwt.here".into(),
        expires_at: "2025-06-15T12:00:00Z".into(),
        token_id: "550e8400-e29b-41d4-a716-446655440000".into(),
    };
    let json = serde_json::to_string(&resp).unwrap();
    assert!(json.contains("\"token\":\"fake.jwt.here\""));
    assert!(json.contains("\"expires_at\":\"2025-06-15T12:00:00Z\""));
    assert!(json.contains("\"token_id\":\"550e8400-e29b-41d4-a716-446655440000\""));
}

#[test]
fn token_with_zero_hour_expiry_is_well_formed() {
    // 0-hour expiry: token may or may not be valid depending on
    // clock precision, but it should always be structurally correct.
    let resp = create_token("zero", Some(0), Some("default"), None).unwrap();
    assert!(!resp.token.is_empty());
    assert!(!resp.token_id.is_empty());
    assert!(!resp.expires_at.is_empty());
}

// ── Per-state secret resolution (desktop local API) ─────────────────

#[tokio::test]
async fn custom_secret_roundtrip() {
    let secret = "per-install-secret-a7f3";
    let resp = create_token_full("custom", Some(1), None, None, None, Some(secret)).unwrap();
    let claims = validate_token_with_secret(&resp.token, Some(secret))
        .await
        .unwrap();
    assert_eq!(claims.sub, "custom");
}

#[tokio::test]
async fn custom_secret_token_rejected_by_default_resolution() {
    // A token signed with a per-install secret must NOT validate under
    // the env/dev-fallback resolution — otherwise the desktop secret
    // buys nothing against the known dev constant.
    let secret = "per-install-secret-b8e4";
    let resp = create_token_full("custom", Some(1), None, None, None, Some(secret)).unwrap();
    assert!(validate_token(&resp.token).await.is_err());
}

#[tokio::test]
async fn dev_secret_token_rejected_by_custom_secret() {
    // The reverse direction: a token forged with the known dev constant
    // must not pass validation on a server configured with a real secret.
    let secret = "per-install-secret-c9f5";
    let forged = create_token("forged", Some(1), Some("default"), None).unwrap();
    assert!(
        validate_token_with_secret(&forged.token, Some(secret))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn stateful_middleware_uses_state_secret() {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use tower::ServiceExt;

    let secret = "middleware-secret-d1a6";
    let state = AppState {
        api_secret: secret.to_string(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        ..AppState::test(rusqlite::Connection::open_in_memory().unwrap())
    };
    async fn protected() -> &'static str {
        "ok"
    }
    let app = Router::new()
        .route("/x", get(protected))
        .layer(axum::middleware::from_fn_with_state(
            AuthState {
                secret: std::sync::Arc::new(secret.to_string()),
            },
            auth_middleware_with_state,
        ))
        .with_state(state);

    let good = create_token_full("ok", Some(1), None, None, None, Some(secret))
        .unwrap()
        .token;
    let forged = create_token("forged", Some(1), Some("default"), None)
        .unwrap()
        .token;

    let req = Request::builder()
        .uri("/x")
        .header("authorization", format!("Bearer {good}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "state-secret token accepted");

    let req = Request::builder()
        .uri("/x")
        .header("authorization", format!("Bearer {forged}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "dev-constant token rejected on a state-secret server"
    );

    let req = Request::builder().uri("/x").body(Body::empty()).unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}
// ── The dev-fallback warning path (MSL-24) ─────────────────────────────
//
// `warn_dev_fallback_once` fires through a `std::sync::Once` and is called from
// exactly one place: `signing_secret`'s `None` arm. It is the ONLY signal an
// operator gets that tokens are signed with a hard-coded constant, and nothing
// tested it -- a refactor dropping the call would leave every test green.
//
// The `Once` makes the warning itself unobservable from a test (it may already
// have fired in another case), so this pins what IS observable and load-bearing:
// the fallback VALUE and the two conditions around it.
#[test]
fn signing_secret_falls_back_only_when_no_secret_is_supplied() {
    // A supplied secret is used verbatim -- never the fallback.
    assert_eq!(signing_secret(Some("explicit-secret")), "explicit-secret");

    // A BLANK supplied secret is treated as absent by the `.filter(!is_empty)` arm,
    // so it must not become the signing key.
    assert_ne!(signing_secret(Some("")), "");

    // The fallback constant itself, reachable through the documented test seam.
    assert_eq!(
        DEV_FALLBACK_SECRET, "oz-pos-dev-secret-change-in-production",
        "API-1: the fallback constant is named in the warning, so its value is a contract"
    );
    let via_seam = signing_secret_for_tests();
    assert!(
        via_seam == DEV_FALLBACK_SECRET || std::env::var(OZ_API_SECRET_ENV).is_ok(),
        "with no argument and no env secret, the dev fallback must be used; got {via_seam:?}"
    );
}

// ── C14: the token expiry is clamped on BOTH mint paths ──────────────
//
// The IPC door (`kasirmu-local-api::mint_token`) clamps to `1..=MAX_TOKEN_HOURS`.
// The HTTP door called `create_token_full` directly and passed the caller's
// `expiry_hours` straight through, so the same value was bounded on one path
// and unbounded on the other -- `scripts/release/generate-local-api-key.bat` mints a
// ten-year token through it.

/// Hours between `iat` and `exp` on a minted token.
///
/// The decode is deliberately unverified: this asserts what was MINTED, not
/// whether validation happens to pass, and every input here is ours.
fn exp_hours_from_now(token: &str) -> i64 {
    let claims = jsonwebtoken::dangerous::insecure_decode_claims::<ApiTokenClaims>(token)
        .expect("the minted token must decode");
    let iat = claims.iat as i64;
    let exp = claims.exp as i64;
    (exp - iat) / 3600
}

#[test]
fn an_out_of_range_expiry_is_clamped_not_honoured() {
    // 10 years -- what generate-local-api-key.bat asks for.
    let resp = create_token_full("script", Some(87_600), None, None, None, None).unwrap();
    let hours = exp_hours_from_now(&resp.token);
    assert!(
        hours <= MAX_TOKEN_HOURS,
        "C14: a 10-year expiry must be clamped to {MAX_TOKEN_HOURS}h, got {hours}h"
    );
    assert_eq!(
        hours, MAX_TOKEN_HOURS,
        "the clamp must land exactly on the max"
    );
}

#[test]
fn a_negative_expiry_is_not_raised_here_so_expired_tokens_stay_mintable() {
    // Deliberately the opposite of a clamp: this primitive is used to build an
    // already-expired token (`expired_token_is_rejected` relies on it), so a
    // floor here would break a legitimate caller. The floor belongs on the
    // operator-facing IPC door, which already applies it.
    //
    // Asserting the pass-through is what stops a future "hardening" pass from
    // clamping the floor in and silently breaking that test's premise.
    let resp = create_token_full("script", Some(-1), None, None, None, None).unwrap();
    assert!(
        exp_hours_from_now(&resp.token) < 0,
        "a negative expiry must pass through so an expired token can be minted"
    );
}

#[test]
fn an_in_range_expiry_is_left_alone() {
    // The clamp must not distort legitimate values. 24 h is the WEB ceiling as
    // of M3, so it is in range; the year-long value this list used to carry is
    // now out of range and is covered by the cap tests below.
    for requested in [1_i64, 12, MAX_WEB_TOKEN_HOURS] {
        let resp = create_token_full("script", Some(requested), None, None, None, None).unwrap();
        assert_eq!(
            exp_hours_from_now(&resp.token),
            requested,
            "an in-range expiry must pass through unchanged"
        );
    }
}

/// Hand-sign a token spanning `hours`, for the lifetimes the mint funnel will
/// no longer produce (a year) and for pinning the exact ceiling edges.
fn hand_encoded(secret: &str, hours: i64, terminal_id: Option<&str>) -> String {
    let now = chrono::Utc::now().timestamp();
    let claims = ApiTokenClaims {
        sub: "hand-encoded".into(),
        jti: uuid::Uuid::now_v7().to_string(),
        iat: now as usize,
        exp: (now + hours * 3600) as usize,
        tenant_id: None,
        terminal_id: terminal_id.map(str::to_owned),
        permissions: None,
    };
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token")
}

/// M3: a credential minted under the OLD one-year ceiling is refused at its
/// next request, not accepted until it expires.
#[tokio::test]
async fn a_token_minted_past_the_web_ceiling_is_rejected_at_validation() {
    let secret = "overlong-web-ceiling-secret-01";
    let long = hand_encoded(secret, 8_760, None);
    let err = validate_token_with_secret(&long, Some(secret))
        .await
        .expect_err("a token minted to outlive its class ceiling must be refused");
    assert!(
        matches!(
            err.kind(),
            jsonwebtoken::errors::ErrorKind::ExpiredSignature
        ),
        "it must be classified as an expiry so clients take the documented re-mint path: {err}"
    );
    // The refusal is not cached: every replay is refused, not just the first.
    assert!(
        validate_token_with_secret(&long, Some(secret))
            .await
            .is_err(),
        "an over-long token must never enter the validation cache"
    );
}

/// The two classes have two ceilings, and the edges are exact.
#[tokio::test]
async fn the_lifetime_ceiling_depends_on_the_token_class() {
    let secret = "class-ceiling-secret-0002";
    // A web token gets a day; an hour more is already too long.
    assert!(
        validate_token_with_secret(
            &hand_encoded(secret, MAX_WEB_TOKEN_HOURS, None),
            Some(secret)
        )
        .await
        .is_ok()
    );
    assert!(
        validate_token_with_secret(
            &hand_encoded(secret, MAX_WEB_TOKEN_HOURS + 1, None),
            Some(secret)
        )
        .await
        .is_err()
    );
    // A device token gets the offline week; an hour more is not.
    assert!(
        validate_token_with_secret(
            &hand_encoded(secret, MAX_TERMINAL_TOKEN_HOURS, Some("till-1")),
            Some(secret)
        )
        .await
        .is_ok()
    );
    assert!(
        validate_token_with_secret(
            &hand_encoded(secret, MAX_TERMINAL_TOKEN_HOURS + 1, Some("till-1")),
            Some(secret)
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn a_token_expired_seconds_ago_gets_no_validation_leeway() {
    // jsonwebtoken's Validation::default() carries 60s of leeway: a token
    // 30s past exp validated on the crypto path even though the cache path
    // already refused it. Expiry is expiry -- no grace window.
    let secret = "zero-leeway-secret-0003";
    let now = chrono::Utc::now().timestamp();
    let claims = ApiTokenClaims {
        sub: "just-expired".into(),
        jti: uuid::Uuid::now_v7().to_string(),
        iat: (now - 3600) as usize,
        exp: (now - 30) as usize,
        tenant_id: None,
        terminal_id: None,
        permissions: None,
    };
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token");
    let err = validate_token_with_secret(&token, Some(secret))
        .await
        .expect_err("a token 30s past exp must be refused, not leewayed");
    assert!(
        matches!(
            err.kind(),
            jsonwebtoken::errors::ErrorKind::ExpiredSignature
        ),
        "got {err}"
    );
}

#[tokio::test]
async fn a_token_not_yet_valid_is_refused() {
    // validate_nbf defaults off, so a future nbf was ignored entirely.
    let secret = "nbf-secret-0004";
    let now = chrono::Utc::now().timestamp();
    let claims = serde_json::json!({
        "sub": "future-nbf",
        "jti": uuid::Uuid::now_v7().to_string(),
        "iat": now,
        "nbf": now + 3600,
        "exp": now + 7200,
    });
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token");
    assert!(
        validate_token_with_secret(&token, Some(secret))
            .await
            .is_err(),
        "a token whose nbf is an hour ahead must not validate now"
    );
}

/// A token whose `iat` is far in the future must not validate now:
/// jsonwebtoken never checks `iat`, so `iat = now + 10y, exp = iat + 24h`
/// satisfied the lifetime cap (exp - iat = 24h) while living a decade,
/// and its future `iat` also sat past every revocation cutoff, so
/// revoke-all could not kill it. A small skew tolerance remains for a
/// mint clock running slightly ahead of the validator.
#[tokio::test]
async fn a_token_issued_far_in_the_future_is_refused() {
    let secret = "future-iat-secret-0005";
    let now = chrono::Utc::now().timestamp();
    let claims = ApiTokenClaims {
        sub: "future-iat".into(),
        jti: uuid::Uuid::now_v7().to_string(),
        iat: (now + 10 * 365 * 24 * 3600) as usize,
        exp: (now + 10 * 365 * 24 * 3600 + 3600) as usize,
        tenant_id: None,
        terminal_id: None,
        permissions: None,
    };
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token");
    let err = validate_token_with_secret(&token, Some(secret))
        .await
        .expect_err("a token issued a decade from now must not validate today");
    assert!(
        matches!(
            err.kind(),
            jsonwebtoken::errors::ErrorKind::ImmatureSignature
        ),
        "future iat is the nbf twin (not yet valid), got {err}"
    );
    // A mint clock a few seconds ahead is skew, not a pre-minted
    // credential: still accepted.
    let skewed = ApiTokenClaims {
        iat: (now + 5) as usize,
        exp: (now + 3600) as usize,
        ..claims
    };
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &skewed,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
    )
    .expect("hand-encoding a test token");
    assert!(
        validate_token_with_secret(&token, Some(secret))
            .await
            .is_ok(),
        "a few seconds of mint-clock skew must not refuse a live token"
    );
}

#[test]
fn a_terminal_mint_is_clamped_to_the_device_ceiling() {
    let resp = create_token_full("till", Some(87_600), None, Some("till-1"), None, None).unwrap();
    assert_eq!(exp_hours_from_now(&resp.token), MAX_TERMINAL_TOKEN_HOURS);
}

#[test]
fn the_ceilings_are_the_documented_values() {
    assert_eq!(
        MAX_WEB_TOKEN_HOURS, 24,
        "a web session must die within a business day"
    );
    assert_eq!(
        MAX_TERMINAL_TOKEN_HOURS, 168,
        "a tablet must survive a week offline, and a leaked device token must die within one"
    );
    assert_eq!(
        MAX_TOKEN_HOURS, MAX_WEB_TOKEN_HOURS,
        "the C14 funnel name keeps meaning the web ceiling"
    );
}

#[test]
fn the_default_applies_when_no_expiry_is_given() {
    let resp = create_token_full("script", None, None, None, None, None).unwrap();
    assert_eq!(exp_hours_from_now(&resp.token), DEFAULT_EXPIRY_HOURS);
}

#[test]
fn both_mint_doors_clamp_to_the_same_bound() {
    // The C14 defect in one assertion: the same requested value must yield the
    // same expiry whichever door mints it. Before the fix the HTTP door had no
    // bound at all, so this failed by an order of magnitude.
    let via_http = create_token_full("script", Some(87_600), None, None, None, None).unwrap();
    let via_ipc = ipc_door_mint(Some(87_600));
    assert_eq!(
        exp_hours_from_now(&via_http.token),
        exp_hours_from_now(&via_ipc.token),
        "both mint doors must apply the same clamp"
    );
}

/// Reproduce the IPC door's clamp so the two bounds can be compared.
///
/// `kasirmu-api` cannot depend on `kasirmu-local-api` -- the dependency runs
/// the other way -- so the IPC bound is restated here as the contract value it
/// is. If the two ever diverge, this test fails rather than silently agreeing.
fn ipc_door_mint(requested: Option<i64>) -> TokenResponse {
    let clamped = requested
        .unwrap_or(DEFAULT_EXPIRY_HOURS)
        .clamp(1, MAX_TOKEN_HOURS);
    create_token_full("script", Some(clamped), None, None, None, None).unwrap()
}

#[tokio::test]
async fn jwt_cache_incremental_eviction_bounds_entries() {
    let secret = "test-incremental-eviction-secret";
    let now = chrono::Utc::now();
    let mut cache = JWT_CACHE.write().await;

    // Insert 1005 entries; capacity is 1000.
    for i in 0..1005 {
        let claims = ApiTokenClaims {
            sub: format!("user-{i}"),
            jti: uuid::Uuid::now_v7().to_string(),
            exp: (now.timestamp() + 3600) as usize,
            iat: now.timestamp() as usize,
            tenant_id: None,
            terminal_id: None,
            permissions: None,
        };
        cache.insert(
            secret,
            &format!("token-{i}"),
            claims,
            std::time::Instant::now(),
        );
    }

    // The oldest 5 tokens (0..5) should have been incrementally evicted from the front.
    for i in 0..5 {
        assert!(
            cache.get(secret, &format!("token-{i}")).is_none(),
            "token-{i} should have been incrementally evicted"
        );
    }
    // The newer tokens (e.g. 5..1005) remain.
    for i in 5..1005 {
        assert!(
            cache.get(secret, &format!("token-{i}")).is_some(),
            "token-{i} should remain cached"
        );
    }

    // Cleanup
    for i in 5..1005 {
        cache.remove(secret, &format!("token-{i}"));
    }
}

fn cache_claims(sub: &str) -> ApiTokenClaims {
    let now = chrono::Utc::now();
    ApiTokenClaims {
        sub: sub.into(),
        jti: uuid::Uuid::now_v7().to_string(),
        exp: (now.timestamp() + 3600) as usize,
        iat: now.timestamp() as usize,
        tenant_id: None,
        terminal_id: None,
        permissions: None,
    }
}

/// Expired entries leave the cache on the next insert (the TTL sweep
/// is incremental, front-of-queue), while fresh entries stay — a
/// stale validation result must not linger past the 60 s TTL just
/// because the cache never filled up.
#[test]
fn jwt_cache_evicts_expired_entries_on_insert() {
    let mut cache = SecretCache::default();
    let stale_at = std::time::Instant::now() - std::time::Duration::from_secs(61);
    cache.insert("stale-token", cache_claims("stale"), stale_at);
    cache.insert(
        "fresh-token",
        cache_claims("fresh"),
        std::time::Instant::now(),
    );

    // The insert above already swept: the stale entry sat at the front
    // past its TTL, so it is gone; the fresh one remains.
    assert!(
        cache.get("stale-token").is_none(),
        "an entry past the cache TTL must be evicted on the next insert"
    );
    assert!(cache.get("fresh-token").is_some());
}

/// A stale queue slot must not evict a refreshed entry. Slot and
/// entry timestamps diverge when a token is re-validated inside the
/// TTL (new entry, old slot still queued) and the slot later crosses
/// the TTL: the sweep compares timestamps precisely so the refreshed
/// entry survives its own stale slot. Seeded directly, as the
/// divergence otherwise needs a real 60 s wait to construct.
#[test]
fn jwt_cache_stale_queue_slot_does_not_evict_refreshed_entry() {
    let mut cache = SecretCache::default();
    let stale_at = std::time::Instant::now() - std::time::Duration::from_secs(61);
    cache.insert(
        "token",
        cache_claims("refreshed"),
        std::time::Instant::now(),
    );
    // Replace the fresh queue slot with the stale one a re-validation
    // inside the TTL would have left behind.
    cache.order.clear();
    cache.order.push_back((Arc::from("token"), stale_at));
    // This insert runs the sweep over the stale slot.
    cache.insert("other", cache_claims("other"), std::time::Instant::now());

    let entry = cache
        .get("token")
        .expect("refreshed entry must survive its stale queue slot");
    assert_eq!(entry.claims.sub, "refreshed");
}

/// The minted JWT is a bearer credential: Debug output (logs, panic
/// messages, error reports) must never carry it, while the
/// non-secret fields stay visible for diagnosis.
#[test]
fn token_response_debug_redacts_the_bearer_token() {
    let resp = TokenResponse {
        token: "header.payload.signature".into(),
        expires_at: "2026-12-28T00:00:00Z".into(),
        token_id: "tok-123".into(),
    };
    let debug = format!("{resp:?}");
    assert!(
        !debug.contains("header.payload.signature"),
        "Debug must not leak the bearer token: {debug}"
    );
    assert!(debug.contains("<redacted>"), "got: {debug}");
    assert!(debug.contains("tok-123"), "got: {debug}");
    assert!(debug.contains("2026-12-28T00:00:00Z"), "got: {debug}");
}

/// A present-but-invalid identity claim is not a scope: the mint doors
/// refuse blank/padded tenant and terminal ids, so a token carrying one
/// is a legacy (pre-guard) or stored-row credential. A blank tenant used
/// to pass the tenantless refusal (`is_none` only) and scope every such
/// token to one shared phantom tenant; a blank terminal claimed the
/// 7-day device ceiling while the terminal-revoke door refuses blank
/// ids, so it could never be terminal-revoked. Validation is the one
/// door every surface passes, so it refuses both -- classified
/// `InvalidToken`, not expiry: re-minting through a broken registration
/// would reproduce the claim, an operator must fix the identity.
#[tokio::test]
async fn a_token_with_an_invalid_identity_claim_is_refused_at_validation() {
    let secret = "invalid-identity-claim-secret-06";
    let now = chrono::Utc::now().timestamp();
    let encode = |tenant_id: Option<&str>, terminal_id: Option<&str>| {
        let claims = ApiTokenClaims {
            sub: "legacy-identity".into(),
            jti: uuid::Uuid::now_v7().to_string(),
            iat: now as usize,
            exp: (now + 3600) as usize,
            tenant_id: tenant_id.map(str::to_owned),
            terminal_id: terminal_id.map(str::to_owned),
            permissions: None,
        };
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
        )
        .expect("hand-encoding a test token")
    };
    for tenant in ["", "   ", " tenant-a", "tenant-a ", "tenant a"] {
        let err = validate_token_with_secret(&encode(Some(tenant), None), Some(secret))
            .await
            .expect_err("a blank/padded tenant claim must not validate");
        assert!(
            matches!(err.kind(), jsonwebtoken::errors::ErrorKind::InvalidToken),
            "tenant {tenant:?} must be an invalid token, got {err}"
        );
    }
    for terminal in ["", "   ", " till-1", "till-1 ", "till 1"] {
        let err =
            validate_token_with_secret(&encode(Some("tenant-a"), Some(terminal)), Some(secret))
                .await
                .expect_err("a blank/padded terminal claim must not validate");
        assert!(
            matches!(err.kind(), jsonwebtoken::errors::ErrorKind::InvalidToken),
            "terminal {terminal:?} must be an invalid token, got {err}"
        );
    }
    // The legitimate shapes keep validating: absent tenant (single-store
    // surfaces) and an ordinary tenant + terminal pair.
    assert!(
        validate_token_with_secret(&encode(None, None), Some(secret))
            .await
            .is_ok(),
        "an absent tenant claim stays the single-store shape"
    );
    assert!(
        validate_token_with_secret(&encode(Some("tenant-a"), Some("till-1")), Some(secret))
            .await
            .is_ok(),
        "an ordinary tenant + terminal pair must keep validating"
    );
}

/// The `jti` is the one handle individual revocation has, and the
/// revoke door trims its input and refuses blank or over-128 ids --
/// so a token whose `jti` is blank, padded, or over-long can never
/// be named on the denylist verbatim: it is individually
/// unrevocable, killable only by a global/terminal cutoff that also
/// ends every sibling credential. Mint always writes a UUID, so such
/// a claim is a legacy or foreign-minter credential; validation
/// refuses it like the blank tenant/terminal claims. The `sub` is
/// the actor the write audit and topology publish record: a blank
/// one attributes money writes to nobody (the local mint door
/// already defaults a blank label), so it is refused too -- while a
/// label with interior spaces stays a legitimate human label.
#[tokio::test]
async fn a_token_with_an_unrevocable_jti_or_blank_sub_is_refused_at_validation() {
    let secret = "unrevocable-jti-secret-0423";
    let now = chrono::Utc::now().timestamp();
    let encode = |sub: &str, jti: &str| {
        let claims = ApiTokenClaims {
            sub: sub.into(),
            jti: jti.into(),
            iat: now as usize,
            exp: (now + 3600) as usize,
            tenant_id: Some("tenant-a".into()),
            terminal_id: None,
            permissions: None,
        };
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).expect("encoding key"),
        )
        .expect("hand-encoding a test token")
    };
    let overlong = "x".repeat(129);
    for jti in ["", "   ", " tok-1", "tok-1 ", "tok 1", overlong.as_str()] {
        let err = validate_token_with_secret(&encode("kitchen-display", jti), Some(secret))
            .await
            .expect_err("an unrevocable jti must not validate");
        assert!(
            matches!(err.kind(), jsonwebtoken::errors::ErrorKind::InvalidToken),
            "jti {jti:?} must be an invalid token, got {err}"
        );
    }
    for sub in ["", "   "] {
        let err = validate_token_with_secret(
            &encode(sub, &uuid::Uuid::now_v7().to_string()),
            Some(secret),
        )
        .await
        .expect_err("a blank sub must not validate");
        assert!(
            matches!(err.kind(), jsonwebtoken::errors::ErrorKind::InvalidToken),
            "sub {sub:?} must be an invalid token, got {err}"
        );
    }
    // Legitimate shapes keep validating: a UUID jti, a 128-char jti
    // (the revoke door's own ceiling), and a human label with spaces.
    assert!(
        validate_token_with_secret(
            &encode("kitchen display 1", &uuid::Uuid::now_v7().to_string()),
            Some(secret)
        )
        .await
        .is_ok(),
        "a spaced human label with a UUID jti must keep validating"
    );
    assert!(
        validate_token_with_secret(&encode("till-1", &"x".repeat(128)), Some(secret))
            .await
            .is_ok(),
        "a 128-char jti is still nameable at the revoke door"
    );
}

/// The JWT door twin of the combined-door duplicate rule: two
/// `Authorization` headers refuse as `invalid_token` even when the
/// first (the one `headers.get` would read) is a valid token.
#[tokio::test]
async fn duplicate_authorization_headers_refuse_at_the_jwt_door() {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use tower::ServiceExt;

    let secret = "duplicate-auth-door-secret";
    async fn protected() -> &'static str {
        "ok"
    }
    let app =
        Router::new()
            .route("/x", get(protected))
            .layer(axum::middleware::from_fn_with_state(
                AuthState {
                    secret: std::sync::Arc::new(secret.to_string()),
                },
                auth_middleware_with_state,
            ));
    let good = create_token_full("ok", Some(1), None, None, None, Some(secret))
        .unwrap()
        .token;
    for (first, second) in [(good.as_str(), "garbage"), ("garbage", good.as_str())] {
        let req = Request::builder()
            .uri("/x")
            .header("authorization", format!("Bearer {first}"))
            .header("authorization", format!("Bearer {second}"))
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "duplicate Authorization must refuse at the JWT door"
        );
    }
}

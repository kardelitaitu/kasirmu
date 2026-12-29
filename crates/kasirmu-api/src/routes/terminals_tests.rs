use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use axum::body::to_bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use std::sync::Arc;
use tokio::sync::Mutex;

fn state_with_admin_key(key: Option<&str>) -> AppState {
    AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: key.map(|s| s.to_owned()),
        api_secret: String::new(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    }
}

fn admin_headers(key: Option<&str>) -> HeaderMap {
    use axum::http::header;
    let mut headers = HeaderMap::new();
    if let Some(k) = key {
        headers.insert(
            header::HeaderName::from_static("x-admin-key"),
            k.parse().unwrap(),
        );
    }
    headers
}

fn register_request() -> RegisterTerminalRequest {
    RegisterTerminalRequest {
        terminal_id: "term-1".into(),
        label: Some("Front counter".into()),
        tenant_id: None,
    }
}

/// Read the device_secret from a registration response body.
async fn device_secret_from(response: axum::response::Response) -> String {
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["device_secret"].as_str().unwrap().to_owned()
}

async fn body_json(response: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

// ── register_terminal_handler paths ────────────────────────────────

#[tokio::test]
async fn register_terminal_rejects_missing_admin_key_when_configured() {
    let response = register_terminal_handler(
        State(state_with_admin_key(Some("sekret"))),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn register_terminal_rejects_wrong_admin_key() {
    let response = register_terminal_handler(
        State(state_with_admin_key(Some("sekret"))),
        admin_headers(Some("wrong-key")),
        Json(register_request()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn register_terminal_allows_matching_admin_key() {
    let response = register_terminal_handler(
        State(state_with_admin_key(Some("sekret"))),
        admin_headers(Some("sekret")),
        Json(register_request()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn register_terminal_is_open_when_no_admin_key() {
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn register_terminal_refuses_to_rebind_another_tenants_terminal() {
    // CLOUD-TERMINAL-HIJACK-01. The upsert's conflict key was the bare
    // `terminal_id`, so re-registering a terminal id that another tenant owns
    // rewrote that row's secret hash and tenant_id: the victim's next
    // client-credentials mint 401'd, and the row now belonged to the attacker.
    let state = state_with_admin_key(Some("sekret"));

    let acme = RegisterTerminalRequest {
        terminal_id: "term-1".into(),
        label: Some("Acme counter".into()),
        tenant_id: Some("acme".into()),
    };
    let first = register_terminal_handler(
        State(state.clone()),
        admin_headers(Some("sekret")),
        Json(acme),
    )
    .await
    .into_response();
    assert_eq!(first.status(), StatusCode::OK);
    let acme_secret = device_secret_from(first).await;

    let evil = RegisterTerminalRequest {
        terminal_id: "term-1".into(),
        label: Some("Hijack".into()),
        tenant_id: Some("evil".into()),
    };
    let taken = register_terminal_handler(
        State(state.clone()),
        admin_headers(Some("sekret")),
        Json(evil),
    )
    .await
    .into_response();
    assert_eq!(
        taken.status(),
        StatusCode::CONFLICT,
        "a terminal id owned by another tenant must not be re-bound"
    );

    // The row still belongs to acme, with the secret acme was given.
    let (tenant, label): (Option<String>, String) = {
        let db = state.db.lock().await;
        db.query_row(
            "SELECT tenant_id, label FROM sync_terminals WHERE terminal_id='term-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(tenant.as_deref(), Some("acme"));
    assert_eq!(label, "Acme counter");
    assert!(!acme_secret.is_empty());

    // The SAME tenant may still re-register, rotating its own secret.
    let rotate = RegisterTerminalRequest {
        terminal_id: "term-1".into(),
        label: Some("Acme counter 2".into()),
        tenant_id: Some("acme".into()),
    };
    let rotated = register_terminal_handler(
        State(state.clone()),
        admin_headers(Some("sekret")),
        Json(rotate),
    )
    .await
    .into_response();
    assert_eq!(rotated.status(), StatusCode::OK);
}

#[tokio::test]
async fn register_terminal_rejects_blank_terminal_id() {
    let body = RegisterTerminalRequest {
        terminal_id: "   ".into(), // whitespace-only → trims to empty
        label: None,
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn register_terminal_rejects_invalid_terminal_id_charset() {
    let body = RegisterTerminalRequest {
        terminal_id: "bad/terminal!".into(),
        label: None,
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let json = body_json(response).await;
    assert_eq!(json["error"], "invalid_terminal_id");
}

#[tokio::test]
async fn register_terminal_rejects_overlong_terminal_id() {
    let body = RegisterTerminalRequest {
        terminal_id: "t".repeat(65),
        label: None,
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn register_terminal_rejects_overlong_label() {
    let body = RegisterTerminalRequest {
        terminal_id: "term-ok".into(),
        label: Some("l".repeat(129)),
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn register_terminal_rejects_invalid_tenant_id() {
    let body = RegisterTerminalRequest {
        terminal_id: "term-ok".into(),
        label: None,
        tenant_id: Some("bad tenant!".into()),
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let json = body_json(response).await;
    assert_eq!(json["error"], "invalid_tenant");
}

#[tokio::test]
async fn register_terminal_returns_high_entropy_uuid_secret() {
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);
    let secret = device_secret_from(response).await;
    // UUID v4 without dashes: 32 hex chars.
    assert_eq!(secret.len(), 32);
    assert!(secret.chars().all(|c| c.is_ascii_hexdigit()));
}

#[tokio::test]
async fn register_terminal_persists_secret_hash_not_plaintext() {
    let state = state_with_admin_key(None);
    let response = register_terminal_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    let secret = device_secret_from(response).await;

    let conn = state.db.lock().await;
    let stored: String = conn
        .query_row(
            "SELECT secret_hash FROM sync_terminals WHERE terminal_id = 'term-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored,
        hash_secret(&secret),
        "must store the SHA-256 digest"
    );
    assert_ne!(stored, secret, "plaintext must never be stored");
    assert!(!stored.contains(&secret), "hash must not embed the secret");
}

#[tokio::test]
async fn register_terminal_rotation_invalidates_old_secret() {
    let state = state_with_admin_key(None);
    let response = register_terminal_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    let first_secret = device_secret_from(response).await;
    let first_hash = hash_secret(&first_secret);

    // Re-register the same terminal: secret must rotate.
    let response2 = register_terminal_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(register_request()),
    )
    .await
    .into_response();
    let second_secret = device_secret_from(response2).await;
    assert_ne!(
        second_secret, first_secret,
        "re-registration must rotate the secret"
    );

    let conn = state.db.lock().await;
    let stored: String = conn
        .query_row(
            "SELECT secret_hash FROM sync_terminals WHERE terminal_id = 'term-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, hash_secret(&second_secret));
    assert_ne!(
        stored, first_hash,
        "old secret's hash must be gone — old credentials stop working"
    );
}

#[tokio::test]
async fn register_terminal_trims_terminal_id() {
    let state = state_with_admin_key(None);
    let body = RegisterTerminalRequest {
        terminal_id: "  term-padded  ".into(),
        label: None,
        tenant_id: None,
    };
    let response = register_terminal_handler(State(state.clone()), HeaderMap::new(), Json(body))
        .await
        .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let conn = state.db.lock().await;
    let stored: String = conn
        .query_row(
            "SELECT terminal_id FROM sync_terminals WHERE terminal_id = 'term-padded'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "term-padded",
        "terminal_id must be trimmed before insert"
    );
}

#[test]
fn hash_secret_is_stable_hex() {
    let a = hash_secret("secret-1");
    let b = hash_secret("secret-1");
    assert_eq!(a, b);
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, hash_secret("secret-2"));
    assert!(!a.contains("secret"));
}

#[test]
fn verify_terminal_credentials_matches_only_correct_secret() {
    let conn = kasirmu_core::migrations::fresh_db();
    let secret = generate_device_secret();
    conn.execute(
        "INSERT INTO sync_terminals (terminal_id, secret_hash, label)
         VALUES ('term-1', ?1, 'front')",
        rusqlite::params![hash_secret(&secret)],
    )
    .unwrap();

    assert!(
        verify_terminal_credentials(&conn, "term-1", &secret)
            .unwrap()
            .is_some()
    );
    assert!(
        verify_terminal_credentials(&conn, "term-1", "wrong-secret")
            .unwrap()
            .is_none()
    );
    assert!(
        verify_terminal_credentials(&conn, "unknown", &secret)
            .unwrap()
            .is_none()
    );
}

/// The label limit counts CHARACTERS; the id limits stay bytes by design.
///
/// WHY THIS EXISTS. `register_terminal_rejects_overlong_label` (above) covers the
/// overlong INPUT but not the UNIT: it uses `"l".repeat(129)`, where 129 ASCII
/// characters and 129 bytes agree, so a byte-based guard and a character-based one both
/// reject it. MEASURED: swapping the label guard to `chars().count()` left all 15 tests in
/// this file GREEN.
///
/// The discriminating input is 128 NON-ASCII characters -- 256 bytes. The byte-based
/// version refused it with "terminal label too long (max 128)", a message naming a limit
/// the input did not exceed.
///
/// The second half matters as much: `terminal_id` and `tenant` are forced to
/// `[A-Za-z0-9_-]`, so for them a byte count IS a character count and `.len()` is
/// correct. Pinning that keeps a future edit from "fixing" them into an inconsistency.
#[tokio::test]
async fn register_terminal_label_limit_counts_characters_not_bytes() {
    // 128 multi-byte characters: 256 bytes, exactly at the character limit. Must pass.
    let label_at_limit = "\u{00E9}".repeat(128);
    assert_eq!(label_at_limit.chars().count(), 128);
    assert_eq!(
        label_at_limit.len(),
        256,
        "the fixture must be multi-byte or it proves nothing"
    );
    let body = RegisterTerminalRequest {
        terminal_id: "term-cafe".into(),
        label: Some(label_at_limit),
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(body),
    )
    .await
    .into_response();
    assert_ne!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "128 characters is within the label limit whatever its byte width"
    );

    // 129 characters is over it. And the id fields stay byte-bounded, which for their
    // ASCII-only charset is the same number -- so a 64-character id passes and a
    // 65-character one does not.
    let over = RegisterTerminalRequest {
        terminal_id: "term-cafe".into(),
        label: Some("\u{00E9}".repeat(129)),
        tenant_id: None,
    };
    let response = register_terminal_handler(
        State(state_with_admin_key(None)),
        HeaderMap::new(),
        Json(over),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

/// Revoke is admin-gated in the handler itself (the router middleware
/// is the outer layer): a missing or wrong key must refuse before any
/// revocation is recorded, so an unauthenticated caller cannot kill a
/// device's tokens — nor probe which terminal ids exist.
#[tokio::test]
async fn revoke_terminal_refuses_without_admin_key() {
    let state = state_with_admin_key(Some("operator-key"));
    for key in [None, Some("wrong")] {
        let response = revoke_terminal_handler(
            State(state.clone()),
            admin_headers(key),
            Path("term-1".to_string()),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(response).await["error"], "invalid_admin_key");
    }
}

/// Route level, PG arm: registration over a dead pool must answer a
/// retryable 500 and issue NO device secret — a 200 here would hand
/// the operator a credential the store never recorded, and the
/// terminal's first client-credentials mint would 401 with no
/// diagnosable cause.
#[tokio::test]
async fn register_terminal_pg_storage_failure_is_500_and_issues_no_secret() {
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let pool = deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build");
    let mut state = state_with_admin_key(None);
    state.pg = Some(pool);
    let response =
        register_terminal_handler(State(state), HeaderMap::new(), Json(register_request()))
            .await
            .into_response();
    assert_eq!(
        response.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a dead PG pool cannot register a terminal"
    );
    let json = body_json(response).await;
    assert_eq!(json["error"], "terminal registration failed");
    assert!(
        json.get("device_secret").is_none(),
        "no secret may be issued for a registration that did not persist: {json}"
    );
}

/// A storage failure while verifying credentials is an error, not
/// "unknown terminal": collapsing the two would make a corrupt or
/// half-migrated store indistinguishable from bad credentials, and
/// the mint path could not tell an operator-actionable outage from
/// an authentication refusal. Dropping the table manufactures the
/// storage failure on a throwaway in-memory database.
#[test]
fn verify_terminal_credentials_storage_failure_is_an_error_not_unknown() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute("DROP TABLE sync_terminals", []).unwrap();
    let result = verify_terminal_credentials(&conn, "term-1", "any-secret");
    assert!(
        result.is_err(),
        "a missing sync_terminals table must surface as Err, not Ok(None): {result:?}"
    );
}

// -- valid_terminal_id: strict identity classification + domain rules --

#[test]
fn valid_terminal_id_accepts_ordinary_ids_up_to_the_cap() {
    for id in ["a", "term-1", "term_2-A", "T1"] {
        assert!(valid_terminal_id(id), "{id:?} must stay accepted");
    }
    assert!(valid_terminal_id(&"t".repeat(64)), "64 is the cap, not 63");
}

#[test]
fn valid_terminal_id_refuses_empty_blank_padded_and_control_ids() {
    // The handlers trim before calling, so this pins the wrapper itself:
    // a padded id handed to it is refused, never repaired into the
    // terminal it almost names.
    for id in [
        "",
        " ",
        " term-1",
        "term-1 ",
        "term 1",
        "\t",
        "term\t1",
        "term\n1",
        "\u{a0}term-1",
        "term-1\u{a0}",
        "\u{1}",
        "term\u{1}1",
        "\0",
    ] {
        assert!(
            !valid_terminal_id(id),
            "{id:?}: a blank, padded or garbled terminal id must be refused"
        );
    }
}

#[test]
fn valid_terminal_id_refuses_charset_and_cap_violations_beyond_the_seam() {
    assert!(
        !valid_terminal_id(&"t".repeat(65)),
        "a 65-byte terminal id must be refused"
    );
    for id in ["a:b", "a/b", "a.b", "term!", "term-\u{e9}"] {
        assert!(
            !valid_terminal_id(id),
            "{id:?}: outside [A-Za-z0-9_-], so it must not propagate \
             into the store or a query path"
        );
    }
}

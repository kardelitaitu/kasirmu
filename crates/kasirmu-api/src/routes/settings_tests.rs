use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use crate::router;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn state_with(admin_key: Option<&str>) -> AppState {
    AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: admin_key.map(|s| s.to_owned()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    }
}

async fn body_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse JSON body")
}

fn get_settings(tenant: Option<&str>, admin_key: Option<&str>) -> Request<Body> {
    let uri = match tenant {
        Some(t) => format!("/api/v1/settings?tenant={t}"),
        None => "/api/v1/settings".into(),
    };
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(key) = admin_key {
        builder = builder.header("X-Admin-Key", key);
    }
    builder.body(Body::empty()).unwrap()
}

fn put_settings(body: &str, admin_key: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("PUT")
        .uri("/api/v1/settings")
        .header("Content-Type", "application/json");
    if let Some(key) = admin_key {
        builder = builder.header("X-Admin-Key", key);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

fn smtp_json() -> String {
    r#"{"host":"smtp.example.com","port":587,"username":"u","password":"secret","from":"r@example.com","use_tls":true}"#.into()
}

fn schedule_json() -> String {
    r#"{"enabled":true,"cadence":"daily","report_types":["daily_revenue"],"recipients":["a@b.c"],"send_at_time":"08:00","timezone":"UTC","lookback_days":7}"#.into()
}

// ── Deserialization semantics ─────────────────────────────────

#[test]
fn field_null_semantics() {
    #[derive(Deserialize)]
    struct S {
        #[serde(default, deserialize_with = "deserialize_field")]
        a: Option<Field<String>>,
    }
    let s: S = serde_json::from_str(r#"{"a":null}"#).unwrap();
    assert!(
        matches!(s.a, Some(Field::Null)),
        "explicit null must be Some(Field::Null), got: {:?}",
        s.a
    );
    let s: S = serde_json::from_str(r#"{}"#).unwrap();
    assert!(s.a.is_none(), "missing field must deserialize as None");
    let s: S = serde_json::from_str(r#"{"a":"x"}"#).unwrap();
    assert!(matches!(s.a, Some(Field::Value(_))));
}

// ── Admin gating ──────────────────────────────────────────────

#[tokio::test]
async fn settings_require_admin_key_when_configured() {
    let app = router(state_with(Some("sekret")));
    let resp = app.clone().oneshot(get_settings(None, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let resp = app
        .clone()
        .oneshot(get_settings(None, Some("wrong")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let resp = app
        .oneshot(get_settings(None, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn put_settings_require_admin_key_too() {
    // GET was the only verb with a gating test; PUT writes a tenant's SMTP
    // password and report schedule, so an unauthenticated write has to be
    // refused with the same 401 - and must leave the store untouched.
    let app = router(state_with(Some("sekret")));
    let body = r#"{"store_name":"Hijacked"}"#;

    let resp = app.clone().oneshot(put_settings(body, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_admin_key");

    let resp = app
        .clone()
        .oneshot(put_settings(body, Some("wrong")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // The rejected writes changed nothing.
    let resp = app
        .oneshot(get_settings(None, Some("sekret")))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert!(
        json["store_name"].is_null(),
        "a 401 must not store anything"
    );
}

#[tokio::test]
async fn settings_open_in_dev_mode() {
    let app = router(state_with(None));
    let resp = app.oneshot(get_settings(None, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ── GET default state ─────────────────────────────────────────

#[tokio::test]
async fn get_settings_returns_empty_effective_view() {
    let app = router(state_with(None));
    let resp = app.oneshot(get_settings(None, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant"], "default");
    assert!(json["store_name"].is_null());
    assert!(json["smtp_config"].is_null());
    assert!(json["report_schedule"].is_null());
    assert!(json["last_report_sent_at"].is_null());
}

#[tokio::test]
async fn get_settings_invalid_tenant_returns_400() {
    let app = router(state_with(None));
    let resp = app
        .oneshot(get_settings(Some("bad%20tenant!"), None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_tenant");
}

// ── PUT round-trip + scoping ──────────────────────────────────

#[tokio::test]
async fn put_then_get_round_trips_typed_config() {
    let app = router(state_with(None));
    let body = format!(
        r#"{{"smtp_config":{},"report_schedule":{},"store_name":"Cloud Store"}}"#,
        smtp_json(),
        schedule_json()
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant"], "default");
    assert_eq!(json["store_name"], "Cloud Store");
    assert_eq!(json["smtp_config"]["host"], "smtp.example.com");
    assert_eq!(json["smtp_config"]["password"], "secret");
    assert_eq!(json["report_schedule"]["cadence"], "daily");

    let resp = app.oneshot(get_settings(None, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["store_name"], "Cloud Store");
    assert_eq!(json["smtp_config"]["host"], "smtp.example.com");
    // Password is decrypted on read, so the round-trip is lossless.
    assert_eq!(json["smtp_config"]["password"], "secret");
    assert_eq!(json["report_schedule"]["cadence"], "daily");
}

#[tokio::test]
async fn password_is_encrypted_at_rest() {
    // Call the handler directly so we can inspect the raw settings row.
    let state = state_with(None);
    let req = PutSettingsRequest {
        tenant: None,
        store_name: None,
        smtp_config: Some(Field::Value(serde_json::from_str(&smtp_json()).unwrap())),
        report_schedule: None,
    };
    let resp = put_settings_handler(State(state.clone()), HeaderMap::new(), Json(req))
        .await
        .into_response();
    assert_eq!(resp.status(), StatusCode::OK);

    let db = state.db.lock().await;
    let raw: String = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'smtp_config:default'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !raw.contains("secret"),
        "password must be encrypted at rest, got: {raw}"
    );
    let stored: SmtpConfig = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        kasirmu_core::crypto::decrypt_smtp_at_rest(stored.password.as_deref().unwrap()).unwrap(),
        "secret"
    );
}

#[tokio::test]
async fn scoped_keys_are_written_suffix_form() {
    let app = router(state_with(None));
    let body = r#"{"tenant":"tenant-b","store_name":"B Store"}"#;
    let resp = app.clone().oneshot(put_settings(body, None)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant"], "tenant-b");
    assert_eq!(json["store_name"], "B Store");

    // tenant-b's override must not leak into default's effective view.
    let resp = app
        .oneshot(get_settings(Some("default"), None))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert!(json["store_name"].is_null(), "scoped key must not leak");
}

#[tokio::test]
async fn scoped_key_falls_back_to_bare() {
    // The endpoint always writes scoped keys, so the bare-key fallback
    // matters for legacy deployments — seed a bare row directly (as
    // pre-endpoint provisioning would have) and read a tenant with no
    // scoped override.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('store.name', 'Legacy Store')",
        [],
    )
    .unwrap();
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        admin_key: None,
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    let app = router(state);

    let resp = app
        .oneshot(get_settings(Some("tenant-x"), None))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(
        json["store_name"], "Legacy Store",
        "missing scoped key must fall back to the bare key"
    );
}

#[tokio::test]
async fn null_deletes_scoped_override() {
    let app = router(state_with(None));
    let resp = app
        .clone()
        .oneshot(put_settings(
            r#"{"tenant":"tenant-b","store_name":"B Store"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // null → delete the scoped override; falls back to bare (absent).
    let resp = app
        .clone()
        .oneshot(put_settings(
            r#"{"tenant":"tenant-b","store_name":null}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["store_name"].is_null(),
        "deleted override must read null"
    );
}

// ── SMTP keep-on-blank merge (the third door) ─────────────────
//
// spec/paths.rs:294 promises "A field that is ABSENT is left untouched".
// That holds per TOP-LEVEL field and did NOT hold per SMTP SUB-field: the
// handler serialized the whole SmtpConfig and wrote it through
// Store::set_setting, and SmtpConfig has no serde defaults while
// `password` is an Option — so a PUT that supplied host/port/from/use_tls
// and omitted password validated clean and persisted password null,
// destroying the secret the live report loop reads back.

/// An SMTP blob carrying exactly the fields the caller supplied. `None`
/// means the key is ABSENT from the JSON, which is what a client that never
/// rendered the field posts — and `SmtpConfig` declares no serde defaults, so
/// absent and `null` both deserialize to `None` on the way in.
fn smtp_blob(host: &str, port: u16, username: Option<&str>, password: Option<&str>) -> String {
    let mut fields = vec![
        format!(r#""host":"{host}""#),
        format!(r#""port":{port}"#),
        r#""from":"r@example.com""#.to_string(),
        r#""use_tls":true"#.to_string(),
    ];
    if let Some(u) = username {
        fields.push(format!(r#""username":"{u}""#));
    }
    if let Some(p) = password {
        fields.push(format!(r#""password":"{p}""#));
    }
    format!("{{{}}}", fields.join(","))
}

async fn put_raw(state: &AppState, body: &str) -> axum::response::Response {
    let req: PutSettingsRequest = serde_json::from_str(body).expect("valid request JSON");
    put_settings_handler(State(state.clone()), HeaderMap::new(), Json(req))
        .await
        .into_response()
}

async fn raw_smtp_row(state: &AppState, key: &str) -> Option<String> {
    let db = state.db.lock().await;
    db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

fn decrypted_password(raw: &str) -> Option<String> {
    let stored: SmtpConfig = serde_json::from_str(raw).ok()?;
    stored
        .password
        .as_deref()
        .map(kasirmu_core::crypto::decrypt_smtp_at_rest)
        .and_then(Result::ok)
}

#[tokio::test]
async fn put_omitting_smtp_password_preserves_the_stored_secret() {
    let state = state_with(None);
    // Provision a relay WITH a secret.
    let body = format!(r#"{{"smtp_config":{}}}"#, smtp_json());
    let resp = put_raw(&state, &body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        decrypted_password(&raw_smtp_row(&state, "smtp_config:default").await.unwrap()),
        Some("secret".into()),
        "the first write must store the secret"
    );

    // Now move the relay, omitting the password entirely.
    let body = format!(
        r#"{{"smtp_config":{},"store_name":"Renamed"}}"#,
        smtp_blob("smtp2.example.com", 465, None, None)
    );
    let resp = put_raw(&state, &body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    // The fields that WERE supplied still update...
    assert_eq!(json["smtp_config"]["host"], "smtp2.example.com");
    assert_eq!(json["smtp_config"]["port"], 465);
    assert_eq!(json["store_name"], "Renamed");
    // ...and the absent sub-field survives, both in the response and in the row.
    assert_eq!(json["smtp_config"]["password"], "secret");
    let raw = raw_smtp_row(&state, "smtp_config:default").await.unwrap();
    assert_eq!(
        decrypted_password(&raw),
        Some("secret".into()),
        "an absent password must not blank the stored secret; row: {raw}"
    );
    assert!(
        !raw.contains("secret"),
        "the carried-over secret stays encrypted at rest, got: {raw}"
    );
}

#[tokio::test]
async fn put_supplying_smtp_password_still_overwrites_it() {
    // Control: a merge that never wrote would look exactly like a merge that
    // works. A genuinely supplied password must still replace the old one.
    let state = state_with(None);
    put_raw(&state, &format!(r#"{{"smtp_config":{}}}"#, smtp_json())).await;
    let rotated = smtp_blob("smtp.example.com", 587, Some("u"), Some("rotated"));
    let body = format!(r#"{{"smtp_config":{rotated}}}"#);
    let resp = put_raw(&state, &body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["password"], "rotated");
    let raw = raw_smtp_row(&state, "smtp_config:default").await.unwrap();
    assert_eq!(
        decrypted_password(&raw),
        Some("rotated".into()),
        "a supplied password must replace the stored one; row: {raw}"
    );
}

#[tokio::test]
async fn put_empty_smtp_password_clears_it() {
    // Keep-on-blank is not keep-forever: an explicit empty string is the
    // documented "clear it", distinct from an absent field.
    let state = state_with(None);
    put_raw(&state, &format!(r#"{{"smtp_config":{}}}"#, smtp_json())).await;
    let clearing = smtp_blob("smtp.example.com", 587, Some("u"), Some(""));
    let resp = put_raw(&state, &format!(r#"{{"smtp_config":{clearing}}}"#)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let raw = raw_smtp_row(&state, "smtp_config:default").await.unwrap();
    assert_eq!(
        decrypted_password(&raw),
        None,
        "an explicit empty password must clear the stored one; row: {raw}"
    );
}

#[tokio::test]
async fn put_omitting_smtp_username_preserves_the_stored_account_and_secret() {
    // The merge was password-only, and SmtpConfig has TWO optional fields.
    // A relay account is not a secret, but a password with no account
    // authenticates as nobody: the pair is one credential and the card can
    // read neither back, because the whole key is deny-listed.
    let state = state_with(None);
    let provision = format!(
        r#"{{"smtp_config":{}}}"#,
        smtp_blob(
            "smtp.example.com",
            587,
            Some("relay-account"),
            Some("secret")
        )
    );
    put_raw(&state, &provision).await;

    // Move the relay, omitting BOTH optional fields.
    let body = format!(
        r#"{{"smtp_config":{}}}"#,
        smtp_blob("smtp2.example.com", 465, None, None)
    );
    let resp = put_raw(&state, &body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    // The supplied fields still move — that is the control inside the fix.
    assert_eq!(json["smtp_config"]["host"], "smtp2.example.com");
    assert_eq!(json["smtp_config"]["port"], 465);
    assert_eq!(json["smtp_config"]["use_tls"].as_bool(), Some(true));
    // And both absent fields survive, in the response...
    assert_eq!(json["smtp_config"]["username"], "relay-account");
    assert_eq!(json["smtp_config"]["password"], "secret");
    // ...and in the row the sender reads.
    let raw = raw_smtp_row(&state, "smtp_config:default").await.unwrap();
    let stored: SmtpConfig = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        stored.username.as_deref(),
        Some("relay-account"),
        "an absent username must not blank the stored account; row: {raw}"
    );
    assert_eq!(
        decrypted_password(&raw),
        Some("secret".into()),
        "an absent password must not blank the stored secret; row: {raw}"
    );
}

#[tokio::test]
async fn put_supplying_smtp_username_still_overwrites_it() {
    // Control: a carry-over that never let a supplied value through would pass
    // the test above. A genuinely supplied account still replaces the old one.
    let state = state_with(None);
    let provision = format!(
        r#"{{"smtp_config":{}}}"#,
        smtp_blob("smtp.example.com", 587, Some("old-account"), Some("secret"))
    );
    put_raw(&state, &provision).await;
    let body = format!(
        r#"{{"smtp_config":{}}}"#,
        smtp_blob("smtp.example.com", 587, Some("new-account"), Some("secret"))
    );
    let resp = put_raw(&state, &body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["username"], "new-account");
    let raw = raw_smtp_row(&state, "smtp_config:default").await.unwrap();
    let stored: SmtpConfig = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        stored.username.as_deref(),
        Some("new-account"),
        "a supplied username must replace the stored one; row: {raw}"
    );
}

#[tokio::test]
async fn put_rejects_smtp_config_the_cloud_sender_cannot_send() {
    // The report loop refuses to send anything that fails SmtpConfig::validate
    // (apps/cloud-server/src/email.rs:50), so every shape below was already
    // unsendable the moment it was stored — the handler accepted it and left
    // the tenant with a config that fails at send time instead of a 400 at
    // the console.
    for (label, blob) in [
        (
            "smtp_host must not be empty",
            r#"{"host":"","port":587,"from":"r@example.com","use_tls":true}"#,
        ),
        (
            "smtp_port must be between 1 and 65535",
            r#"{"host":"smtp.example.com","port":0,"from":"r@example.com","use_tls":true}"#,
        ),
        (
            "smtp_from must not be empty",
            r#"{"host":"smtp.example.com","port":587,"from":"   ","use_tls":true}"#,
        ),
        (
            "smtp_from must be a valid email",
            r#"{"host":"smtp.example.com","port":587,"from":"not-an-email","use_tls":true}"#,
        ),
    ] {
        let state = state_with(None);
        let body = format!(r#"{{"smtp_config":{blob}}}"#);
        let resp = put_raw(&state, &body).await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "{label} must be rejected, not stored"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "invalid_smtp_config", "{label}");
        assert!(
            raw_smtp_row(&state, "smtp_config:default").await.is_none(),
            "{label} must write nothing at all"
        );
    }
}

// ── Validation ────────────────────────────────────────────────

#[tokio::test]
async fn put_rejects_malformed_smtp_config() {
    let app = router(state_with(None));
    let resp = app
        .oneshot(put_settings(r#"{"smtp_config":{"host":123}}"#, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_smtp_config");
}

#[tokio::test]
async fn put_rejects_malformed_schedule() {
    let app = router(state_with(None));
    let resp = app
        .oneshot(put_settings(r#"{"report_schedule":{"cadence":42}}"#, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_report_schedule");
}

#[tokio::test]
async fn put_rejects_empty_store_name() {
    let app = router(state_with(None));
    let resp = app
        .oneshot(put_settings(r#"{"store_name":"   "}"#, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_store_name");
}

#[tokio::test]
async fn put_rejects_invalid_tenant() {
    let app = router(state_with(None));
    let resp = app
        .oneshot(put_settings(
            r#"{"tenant":"bad tenant!","store_name":"X"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_tenant");
}

// ── Postgres integration ──────────────────────────────────────

/// Build a pool on a THROWAWAY database (full PG_INIT schema applied
/// there) via the pg suite's harness. `None` when no throwaway database
/// could be created; the caller names that stage, not a guessed cause.
///
/// This used to apply PG_INIT to the SHARED base DB. That fails whenever
/// another suite has left a drifted schema there — measured 2026-12-26:
/// platform-sync's BOOLEAN tax_rates fixture in the base DB made PG_INIT
/// die on `boolean = integer` at the partial-index DDL, so every settings
/// PG case either panicked as "unreachable" or silently passed. A fresh
/// database per test is the established idiom (pg_tests, cloud-server
/// materialize) and removes the shared-schema dependency entirely.
/// `prefix` must be unique per test: the harness sweeps stale databases
/// by prefix, so a shared prefix would let parallel cases drop each
/// other's database.
async fn test_pool(
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    crate::pg::tests::throwaway_test_pool(&url, prefix).await
}

/// PG round-trip: PUT writes `{base}:{tenant}` keys that the cloud
/// report loop's scoped reads resolve, per tenant, with the SMTP
/// password encrypted at rest.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_settings_provision_per_tenant() {
    let Some((pool, db_name, admin_pool)) = test_pool("oz_settings_tenant").await else {
        eprintln!("PG settings integration test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let ns = format!("pg-settings-test-{}", uuid::Uuid::now_v7());
    // Clean any leftovers from a crashed previous run (namespaced).
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(&format!(
                "DELETE FROM settings WHERE key LIKE 'smtp_config:%{ns}%'
                  OR key LIKE 'report_schedule:%{ns}%'
                  OR key LIKE 'store.name:%{ns}%'"
            ))
            .await
            .unwrap();
    }
    let query_pool = pool.clone();
    let state = AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: Some(pool),
        admin_key: Some("sekret".into()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    let app = router(state);
    let tenant_b = format!("{ns}-b");

    // Write tenant-b's SMTP + schedule via the admin endpoint.
    let body = format!(
        r#"{{"tenant":"{tenant_b}","store_name":"B Cloud Store","smtp_config":{},"report_schedule":{}}}"#,
        smtp_json(),
        schedule_json()
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "PUT must succeed on PG");
    let json = body_json(resp).await;
    assert_eq!(json["tenant"], tenant_b);
    assert_eq!(json["store_name"], "B Cloud Store");
    assert_eq!(json["smtp_config"]["host"], "smtp.example.com");
    assert_eq!(json["smtp_config"]["password"], "secret");

    // The scoped key is stored in suffix form and the password is
    // encrypted at rest.
    let client = query_pool.get().await.unwrap();
    let row = client
        .query_one(
            "SELECT value FROM settings WHERE key = $1",
            &[&format!("smtp_config:{tenant_b}")],
        )
        .await
        .expect("scoped smtp_config row must exist");
    let stored: String = row.get(0);
    assert!(
        !stored.contains("secret"),
        "password must be encrypted at rest, got: {stored}"
    );

    // default's view must not include tenant-b's override. The shared
    // dev DB may legitimately hold a bare `smtp_config` (provisioned for
    // `default`, e.g. by the cloud-server email-loop PG test running in
    // a parallel binary), so assert the actual isolation invariant —
    // tenant-b's values must never surface — rather than bare-key
    // absence (the fallback is supposed to read the bare key).
    let resp = app
        .clone()
        .oneshot(get_settings(Some("default"), Some("sekret")))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_ne!(
        json["store_name"], "B Cloud Store",
        "tenant-b's scoped config must not leak into default"
    );
    assert_ne!(
        json["smtp_config"]["host"], "smtp.example.com",
        "tenant-b's scoped config must not leak into default"
    );

    // And tenant-b reads its own effective config back.
    let resp = app
        .oneshot(get_settings(Some(&tenant_b), Some("sekret")))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["store_name"], "B Cloud Store");
    assert_eq!(json["smtp_config"]["host"], "smtp.example.com");
    drop(query_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Shape guard: the scoped key space vs the credential deny list ──────────
//
// This lane is NOT guarded by the credential refusal. `apply_ops_sqlite`
// writes through `Store::set_setting` into the unguarded `Settings::set`
// (`platform/core/src/settings/raw.rs:37`): it never asks
// `cleartext_credential_refusal` and never asks the ingest policy, so nothing
// on the write path consults the deny list. What keeps a credential out of it
// is the SHAPE of the key it can construct — three fixed Rust bases joined by
// a `:` to a tenant id that arrives from an HTTP request and is filtered by
// `validate::valid_tenant` to `[A-Za-z0-9_-]{1,64}`. And
// `crates/kasirmu-local-api/src/lib.rs:525-539` mounts this SAME router on loopback, so
// a renderer-adjacent surface is standing on that one regex. Widen the tenant
// charset, or give this route a fourth field with a fourth base, and the cases
// below are the thing that notices: a red test, not a third door that writes a
// credential row in cleartext and stays green. They are not duplicated by the
// deny-list tests elsewhere — that list is exact equality on a whole
// normalised key, so it can only ever catch a key this lane is able to SPELL.

use kasirmu_core::settings::keys::{
    SECRET_KEY_DENY_LIST, is_secret_setting_key, normalised_candidate,
};

/// The bases this route writes, named by the same constants the handlers use
/// so a rename moves the case instead of rotting it.
const SHAPE_BASES: &[&str] = &[
    STORE_NAME_SETTINGS_KEY,
    SMTP_CONFIG_SETTINGS_KEY,
    REPORT_SCHEDULE_SETTINGS_KEY,
];

/// Tenant ids that all pass `valid_tenant` — including the two deny-listed
/// spellings that the charset happens to admit as bare words, which is the
/// point: they are harmless ONLY because a base and a `:` always sit in front
/// of them.
const SHAPE_TENANTS: &[&str] = &[
    "default",
    "tenant-a",
    "tenant_b",
    "T1",
    "0",
    "smtp_config",
    "sync_api_key",
    "store",
    "name",
    "api_key",
    "tenant-with-a-long-but-still-legal-name-0123456789",
];

/// Sweep the whole key space this lane can build: base × legal tenant.
#[test]
fn scoped_setting_key_cannot_spell_a_deny_listed_credential() {
    let mut offenders: Vec<String> = Vec::new();
    let mut built = 0usize;
    for tenant in SHAPE_TENANTS {
        // A tenant carrying the namespace separator is no longer a tenant: it
        // is half a credential key. Name the member it spells, using the ONE
        // fold in the tree, before anything else — this is the construction the
        // charset is there to make unbuildable.
        if tenant.contains('.') {
            let spelled = if is_secret_setting_key(tenant) {
                format!(" and IS the deny-listed key {tenant}")
            } else {
                String::default()
            };
            offenders.push(format!(
                "fixture {tenant:?} carries the `.` namespace separator{spelled}"
            ));
        }
        if !valid_tenant(tenant) {
            offenders.push(format!(
                "fixture {tenant:?} is refused by valid_tenant, so it is not a key this lane can build"
            ));
        }
        for base in SHAPE_BASES {
            let key = scoped_key(base, tenant);
            built += 1;
            if SECRET_KEY_DENY_LIST.contains(&key.as_str()) {
                offenders.push(format!("{base} + {tenant:?} -> {key} (exact member)"));
            }
            // Folded equality, through keys::normalised_candidate — the same
            // fold is_secret_setting_key applies, reused rather than rewritten.
            let folded = normalised_candidate(&key);
            if SECRET_KEY_DENY_LIST.contains(&folded.as_str()) {
                offenders.push(format!("{base} + {tenant:?} -> {key} folds to {folded}"));
            }
            if is_secret_setting_key(&key) != SECRET_KEY_DENY_LIST.contains(&folded.as_str()) {
                offenders.push(format!("{key}: the shared predicate and the list disagree"));
            }
        }
    }
    assert_eq!(built, SHAPE_BASES.len() * SHAPE_TENANTS.len());
    assert!(
        offenders.is_empty(),
        "the settings route builds keys from a fixed base plus an HTTP tenant segment; these constructions reach the credential deny list: {offenders:?}"
    );
}

/// Every deny-listed credential except a named few is out of the tenant
/// namespace ONLY because the charset rejects `.`.
#[test]
fn tenant_charset_is_what_keeps_dot_namespaced_credentials_unreachable() {
    for member in SECRET_KEY_DENY_LIST {
        if member.contains('.') {
            assert!(
                !valid_tenant(member),
                "{member}: deny-listed credentials are dot-namespaced, and a dot in the tenant namespace is exactly the character that would let an HTTP path segment complete a credential key — this member would become writable through the settings route"
            );
        }
    }
    let mut reachable: Vec<&str> = SECRET_KEY_DENY_LIST
        .iter()
        .copied()
        .filter(|m| valid_tenant(m))
        .collect();
    reachable.sort_unstable();
    assert_eq!(
        reachable,
        vec!["smtp_config", "sync_api_key", "sync_terminal_secret"],
        "the charset admits these deny-listed spellings as a bare tenant segment; the route is safe only because it always joins a base in front of them, so a fourth field that ever writes a tenant UNSCOPED turns one of these into a cleartext credential row. Widen [A-Za-z0-9_-] and this list grows toward the whole deny list"
    );
}

/// The rest of the shape, refused: empty (the bare-key fallback), over the
/// length cap, and anything carrying a separator or a control byte.
#[test]
fn tenant_validator_refuses_empty_overlong_separator_and_control_tenants() {
    for tenant in ["", " ", "\t", "\n", "\u{a0}"] {
        assert!(
            !valid_tenant(tenant),
            "{tenant:?}: an empty or whitespace-only tenant must not resolve to the BARE key — scoped_key_falls_back_to_bare shows readers already treat bare as this tenant's config"
        );
    }
    assert!(valid_tenant(&"t".repeat(64)), "64 is the cap, not 63");
    assert!(
        !valid_tenant(&"t".repeat(65)),
        "a 65-char tenant must be refused; the cap is what bounds the key space the sweep above can enumerate"
    );
    for tenant in [
        "a:b",
        "smtp_config:sync_api_key",
        "a/b",
        "a\\b",
        "a?b",
        "a#b",
        "a%b",
        "a:b@c",
        "a..b",
        "a;b",
        "\0",
        "\u{1}",
    ] {
        assert!(
            !valid_tenant(tenant),
            "{tenant:?}: a separator, control byte or scope colon in a tenant lets the segment carry its own key structure"
        );
    }
}

/// The positive control, so a validator that refused everything could not
/// pass this file: one ordinary tenant is accepted and its keys are ordinary.
#[test]
fn an_ordinary_tenant_is_accepted_and_its_scoped_keys_are_not_refused() {
    let tenant = "tenant-a";
    assert!(valid_tenant(tenant), "the happy path must stay open");
    assert_eq!(
        scoped_key(SMTP_CONFIG_SETTINGS_KEY, tenant),
        "smtp_config:tenant-a",
        "the scope separator is `:` — if it ever becomes `.`, the dotted-tenant assertions above stop describing the only defence this lane has"
    );
    for base in SHAPE_BASES {
        let key = scoped_key(base, tenant);
        assert!(
            !is_secret_setting_key(&key),
            "{key}: an ordinary tenant must be able to save its settings at all"
        );
    }
}
// ── O-M27: the three settings writes are ONE unit ───────────────────

/// A failure on the SECOND write must leave the FIRST unwritten.
///
/// # The defect this pins
///
/// `write_settings` used to hand `apply_ops_sqlite` a plain `&Connection`, and
/// each op committed on its own. So a save touching store name + SMTP + report
/// schedule could fail on SMTP and leave the store name APPLIED — a partial save
/// reported as a failed one. An earlier attempt produced a run that answered
/// **HTTP 200 with all three keys written** after a write that was supposed to
/// fail.
///
/// # How the failure is induced (and why it is real)
///
/// A trigger on `settings` that raises for one specific key. That is a genuine
/// database-level failure of the second op, not a contrived argument the store
/// would have accepted anyway — the earlier attempt's failure to induce one is
/// exactly why its test proved nothing.
///
/// Both directions are asserted: the first key keeps its PREVIOUS value
/// afterwards (the rollback), and a clean save writes all three (so the rollback
/// is not being achieved by writing nothing at all).
#[tokio::test]
async fn a_failing_second_op_rolls_back_the_first() {
    let state = state_with(Some("sekret"));
    let tenant = "default";

    // Write one key first, so the rollback has a known previous value to keep.
    {
        let db = state.db.lock().await;
        let tx = db.unchecked_transaction().unwrap();
        apply_ops_sqlite(
            &tx,
            tenant,
            Op::Write("New Store Name".into()),
            Op::Leave,
            Op::Leave,
        )
        .unwrap();
        tx.commit().unwrap();
    }

    // Make the SECOND op fail. The trigger fires only for the SMTP key, so the
    // store-name write in the same call genuinely succeeds first and must then
    // be rolled back.
    {
        let db = state.db.lock().await;
        let trigger = format!(
            "CREATE TRIGGER o_m27_reject_smtp BEFORE INSERT ON settings \
             WHEN NEW.key = '{}:{}' \
             BEGIN SELECT RAISE(ABORT, 'O-M27 induced failure'); END;",
            SMTP_CONFIG_SETTINGS_KEY, tenant
        );
        db.execute_batch(&trigger).unwrap();
    }

    let result = write_settings(
        &state,
        tenant,
        Op::Write("Half-Written Name".into()),
        Op::Write("{\"host\":\"smtp.example.com\"}".into()),
        Op::Leave,
    )
    .await;

    assert!(
        result.is_err(),
        "the SMTP write must be reported as a failed save, got {result:?}"
    );

    // FALSIFICATION CHECK, permanent: the same three ops applied inside a
    // transaction that is DROPPED without commit must also leave the previous
    // value — this is the mechanism the assertion below depends on, asserted
    // directly so a regression in rusqlite's drop-rollback cannot silently
    // weaken the test above.
    {
        let db = state.db.lock().await;
        let tx = db.unchecked_transaction().unwrap();
        let _ = apply_ops_sqlite(
            &tx,
            tenant,
            Op::Write("Rolled Back Name".into()),
            Op::Leave,
            Op::Leave,
        );
        drop(tx); // skipcq: RS-E1011 -- no commit: rusqlite rolls back
        let store = Store::new(&db);
        let name = store
            .get_setting(&scoped_key(STORE_NAME_SETTINGS_KEY, tenant))
            .unwrap();
        assert_eq!(
            name.as_deref(),
            Some("New Store Name"),
            "a transaction dropped without commit must roll its writes back"
        );
    }

    {
        let db = state.db.lock().await;
        let store = Store::new(&db);
        let name = store
            .get_setting(&scoped_key(STORE_NAME_SETTINGS_KEY, tenant))
            .unwrap();
        assert_eq!(
            name.as_deref(),
            Some("New Store Name"),
            "the failed save must leave the PREVIOUS value untouched, not the new \
             one — without the transaction this reads the half-written name"
        );
    }
}

/// And the happy path still writes all three (the rollback above is not
/// achieved by writing nothing).
#[tokio::test]
async fn a_saving_call_writes_all_three_keys() {
    let state = state_with(Some("sekret"));
    let tenant = "default";

    write_settings(
        &state,
        tenant,
        Op::Write("Store A".into()),
        Op::Write("{\"host\":\"smtp.example.com\"}".into()),
        Op::Write("{\"enabled\":true}".into()),
    )
    .await
    .expect("a save with no induced failure must succeed");

    let db = state.db.lock().await;
    let store = Store::new(&db);
    for base in [
        STORE_NAME_SETTINGS_KEY,
        SMTP_CONFIG_SETTINGS_KEY,
        REPORT_SCHEDULE_SETTINGS_KEY,
    ] {
        let value = store.get_setting(&scoped_key(base, tenant)).unwrap();
        assert!(
            value.is_some(),
            "{base}: a successful save must write every op"
        );
    }
}

// ── O-M27: the Postgres half is the same ONE unit ──────────────────────────
//
// The SQLite pins above were the whole of O-M27's landed proof, and the
// ledger entry for it read "both halves". The Postgres arm went unproven:
// `apply_ops_pg` awaited three `apply_op_pg` calls, each taking its OWN pooled
// client, so each op auto-committed alone. A failure on the second op left
// the first permanently written behind a 500 — and this arm is the one every
// cloud deployment serves (`state.pg` is always set there), so the SQLite
// proof covered the branch nobody runs in production.
//
// The pair below mirrors the SQLite pair exactly: one pin induces a genuine
// database-level failure of the second op, the other proves a clean save
// still writes all three (so the rollback is not achieved by writing nothing).

/// Read one raw `settings` value from Postgres by exact key.
async fn pg_raw(pool: &deadpool_postgres::Pool, key: &str) -> Option<String> {
    let client = pool.get().await.expect("pooled client");
    let row = client
        .query_opt("SELECT value FROM settings WHERE key = $1", &[&key])
        .await
        .expect("read settings row");
    row.map(|r| r.get(0))
}

/// The Postgres twin of `a_failing_second_op_rolls_back_the_first`.
///
/// A `BEFORE INSERT` trigger that raises for exactly the SMTP scoped key is a
/// genuine database-level failure of the second op — the same inducement
/// trick the SQLite pin uses, because a contrived Rust argument proved nothing
/// there either.
///
/// Namespaced with a fresh UUID so a parallel binary cannot collide on the
/// function/trigger names, and dropped on BOTH sides of the body so a run that
/// is killed mid-test leaves nothing behind for the next one.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_a_failing_second_op_rolls_back_the_first() {
    let Some((pool, db_name, admin_pool)) = test_pool("oz_settings_o27_fail").await else {
        eprintln!(
            "skipping pg_a_failing_second_op_rolls_back_the_first: throwaway_test_pool \
             returned None (set OZ_TEST_PG_URL, or start one on localhost:15432 and use pg-tests)"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let ns = uuid::Uuid::now_v7().simple().to_string();
    let tenant = format!("pg-o27-{ns}");
    let store_key = scoped_key(STORE_NAME_SETTINGS_KEY, &tenant);
    let smtp_key = scoped_key(SMTP_CONFIG_SETTINGS_KEY, &tenant);
    let schedule_key = scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &tenant);

    // Clean the namespace and drop any leftover induced-failure objects from an
    // earlier interrupted run, so neither side can see stale state.
    let setup = pool.get().await.expect("pooled client");
    setup
        .batch_execute(&format!(
            "DELETE FROM settings WHERE key IN ('{store_key}', '{smtp_key}', \
             '{schedule_key}') OR key LIKE 'pg-o27-%'"
        ))
        .await
        .ok();
    setup
        .batch_execute(&format!(
            "DROP TRIGGER IF EXISTS o27_reject_smtp_{ns} ON settings;
             DROP FUNCTION IF EXISTS o27_reject_smtp_{ns}();"
        ))
        .await
        .expect("drop leftover trigger objects");
    drop(setup); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Seed the first op with a known previous value, so the rollback has
    // something to restore and "it never wrote" is distinguishable from
    // "it wrote and was undone".
    let state = AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: Some(pool.clone()),
        admin_key: Some("sekret".into()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    {
        let clean = pool.get().await.expect("pooled client");
        clean
            .execute(
                "INSERT INTO settings (key, value) VALUES ($1, $2)
                 ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
                &[&store_key, &"Seeded Name".to_string()],
            )
            .await
            .expect("seed the store-name row");
    }

    // Induce the failure of the SECOND op.
    {
        let setup = pool.get().await.expect("pooled client");
        setup
            .batch_execute(&format!(
                "CREATE OR REPLACE FUNCTION o27_reject_smtp_{ns}()
                   RETURNS trigger AS $$
                 BEGIN
                   IF NEW.key = '{smtp_key}' THEN
                     RAISE EXCEPTION 'O-M27 PG induced failure';
                   END IF;
                   RETURN NEW;
                 END;
                 $$ LANGUAGE plpgsql;
                 CREATE TRIGGER o27_reject_smtp_{ns}
                   BEFORE INSERT ON settings
                   FOR EACH ROW EXECUTE FUNCTION o27_reject_smtp_{ns}();"
            ))
            .await
            .expect("install the induced-failure trigger");
    }

    let result = write_settings(
        &state,
        &tenant,
        Op::Write("Half-Written Name".into()),
        Op::Write("{\"host\":\"smtp.example.com\"}".into()),
        Op::Leave,
    )
    .await;

    assert!(
        result.is_err(),
        "the SMTP write must be reported as a failed save, got {result:?}"
    );
    assert!(
        result.unwrap_err().contains("DB error"),
        "the failure must surface as a DB error, not be swallowed"
    );

    // THE ASSERTION. Unrepaired, op 1 auto-committed its own client here, so
    // this row EXISTS afterwards and the merchant keeps a store name they were
    // told did not save.
    assert_eq!(
        pg_raw(&pool, &store_key).await.as_deref(),
        Some("Seeded Name"),
        "O-M27 (Postgres): a failed save must leave the first op at its previous \
         value, not half-applied — the row read back {store_key}"
    );

    // FALSIFICATION CHECK, permanent: the same three ops inside a transaction
    // that is DROPPED without commit must also leave the previous value. This
    // asserts the mechanism the assertion above depends on, so a regression in
    // tokio-postgres' drop-rollback cannot silently weaken the test.
    {
        let mut client = pool.get().await.expect("pooled client");
        let tx = client.transaction().await.expect("tx");
        let _ = apply_ops_pg(
            &tx,
            &tenant,
            Op::Write("Rolled Back Name".into()),
            Op::Leave,
            Op::Leave,
        )
        .await;
        drop(tx); // skipcq: RS-E1011 -- no commit: Postgres rolls back
    }
    assert_eq!(
        pg_raw(&pool, &store_key).await.as_deref(),
        Some("Seeded Name"),
        "dropping a Postgres transaction must roll back — the mechanism the \
         assertion above relies on"
    );

    // Tear the induced failure back out, and confirm the namespace is clean of
    // the half-written value too.
    let teardown = pool.get().await.expect("pooled client");
    teardown
        .batch_execute(&format!(
            "DROP TRIGGER IF EXISTS o27_reject_smtp_{ns} ON settings;
             DROP FUNCTION IF EXISTS o27_reject_smtp_{ns}();
             DELETE FROM settings WHERE key IN ('{store_key}', '{smtp_key}', \
             '{schedule_key}') OR key LIKE 'pg-o27-%';"
        ))
        .await
        .ok();
    assert_eq!(
        pg_raw(&pool, &store_key).await,
        None,
        "the namespace must be clean after teardown"
    );
    assert_eq!(
        pg_raw(&pool, &smtp_key).await,
        None,
        "{smtp_key} must not exist"
    );
    assert_eq!(
        pg_raw(&pool, &schedule_key).await,
        None,
        "{schedule_key} must not exist"
    );
    drop(teardown); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The Postgres twin of `a_saving_call_writes_all_three_keys`: a clean save
/// writes all three keys, so the rollback above is not being achieved by
/// writing nothing at all.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_a_saving_call_writes_all_three_keys() {
    let Some((pool, db_name, admin_pool)) = test_pool("oz_settings_o27_save").await else {
        eprintln!(
            "skipping pg_a_saving_call_writes_all_three_keys: throwaway_test_pool \
             returned None (set OZ_TEST_PG_URL, or start one on localhost:15432 and use pg-tests)"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let ns = uuid::Uuid::now_v7().simple().to_string();
    let tenant = format!("pg-o27-{ns}");

    let state = AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: Some(pool.clone()),
        admin_key: Some("sekret".into()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };

    write_settings(
        &state,
        &tenant,
        Op::Write("Store A".into()),
        Op::Write("{\"host\":\"smtp.example.com\"}".into()),
        Op::Write("{\"enabled\":true}".into()),
    )
    .await
    .expect("a save with no induced failure must succeed");

    for base in [
        STORE_NAME_SETTINGS_KEY,
        SMTP_CONFIG_SETTINGS_KEY,
        REPORT_SCHEDULE_SETTINGS_KEY,
    ] {
        assert!(
            pg_raw(&pool, &scoped_key(base, &tenant)).await.is_some(),
            "{base}: a successful save must write every op on Postgres too"
        );
    }

    let cleanup = pool.get().await.expect("pooled client");
    cleanup
        .batch_execute("DELETE FROM settings WHERE key LIKE 'pg-o27-%'")
        .await
        .ok();
    drop(cleanup); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── O-M27: ONE statement resolves all four values, precedence intact ────────
//
// The read used to call `get_setting_scoped_pg` per base, and that helper does
// two queries — scoped, then bare — so four values cost up to eight round
// trips. The batch form fetches the eight candidate keys in one statement and
// resolves scoped-over-bare in memory. The precedence rule is the part that
// must survive the rewrite, and its subtlest case is pinned below: a scoped row
// that EXISTS but holds the EMPTY string wins, and does NOT fall through to the
// bare row. An in-memory `.filter(|v| !v.is_empty())` — the obvious way to
// write the fold — would silently resurrect the bare value for a tenant that
// deliberately blanked its override.

/// The four bases the read resolves, in the order the helper returns them —
/// named through the same constants, so a rename moves these cases with it.
const PRECEDENCE_BASES: [&str; 4] = [
    STORE_NAME_SETTINGS_KEY,
    SMTP_CONFIG_SETTINGS_KEY,
    REPORT_SCHEDULE_SETTINGS_KEY,
    LAST_SENT_KEY,
];

/// A tenant id no other case in this file uses, so a leftover row can never
/// decide one of these outcomes.
const PRECEDENCE_TENANT: &str = "om27-precedence";

/// Seed one `settings` row directly, as pre-endpoint provisioning would.
async fn seed_raw_setting(state: &AppState, key: &str, value: &str) {
    let db = state.db.lock().await;
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
        rusqlite::params![key, value],
    )
    .unwrap();
}

/// The candidate key list is exactly four scoped plus four bare, with no
/// duplicates — the shape the single statement binds.
#[test]
fn candidate_keys_are_four_scoped_and_four_bare() {
    let keys = read_settings_candidate_keys(PRECEDENCE_TENANT);
    assert_eq!(
        keys.len(),
        8,
        "the read binds four scoped plus four bare keys: {keys:?}"
    );
    let unique: std::collections::HashSet<&String> = keys.iter().collect();
    assert_eq!(
        unique.len(),
        keys.len(),
        "a duplicate key would make the batched result depend on row order: {keys:?}"
    );
    for base in PRECEDENCE_BASES {
        assert!(
            keys.contains(&scoped_key(base, PRECEDENCE_TENANT)),
            "{base}: the scoped key must be among the candidates"
        );
        assert!(
            keys.contains(&base.to_string()),
            "{base}: the bare fallback key must be among the candidates"
        );
    }
}

/// Case 1 — scoped only: the scoped row is returned.
#[tokio::test]
async fn precedence_scoped_only_returns_the_scoped_value() {
    let state = state_with(None);
    seed_raw_setting(
        &state,
        &scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
        "Scoped Store",
    )
    .await;

    let view = read_settings(&state, PRECEDENCE_TENANT)
        .await
        .expect("read must succeed");
    assert_eq!(
        view.store_name.as_deref(),
        Some("Scoped Store"),
        "a scoped row with no bare row must be the effective value"
    );
    assert!(
        view.smtp_config.is_none() && view.report_schedule.is_none(),
        "the other bases were never seeded and must stay unset"
    );
    assert!(
        view.last_report_sent_at.is_none(),
        "the last-sent basis must stay unset"
    );
}

/// Case 2 — bare only: the scoped key is absent, so the bare row is used.
#[tokio::test]
async fn precedence_bare_only_falls_back_to_the_bare_value() {
    let state = state_with(None);
    seed_raw_setting(&state, STORE_NAME_SETTINGS_KEY, "Bare Store").await;

    let view = read_settings(&state, PRECEDENCE_TENANT)
        .await
        .expect("read must succeed");
    assert_eq!(
        view.store_name.as_deref(),
        Some("Bare Store"),
        "a tenant with no scoped override must read the bare row"
    );
}

/// Case 3 — both present: the scoped row wins, the bare row is ignored.
#[tokio::test]
async fn precedence_both_present_returns_the_scoped_value() {
    let state = state_with(None);
    seed_raw_setting(
        &state,
        &scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
        "Scoped Store",
    )
    .await;
    seed_raw_setting(&state, STORE_NAME_SETTINGS_KEY, "Bare Store").await;

    let view = read_settings(&state, PRECEDENCE_TENANT)
        .await
        .expect("read must succeed");
    assert_eq!(
        view.store_name.as_deref(),
        Some("Scoped Store"),
        "when both rows exist the scoped override wins — the bare value drifting \
         underneath it must not be able to change what the operator sees"
    );
}

/// Case 4 — scoped present but EMPTY: the empty string is the value.
///
/// This is the case an in-memory fold gets wrong. Presence, not truthiness,
/// decides: `Some("")` must come back, NOT the bare row's value.
#[tokio::test]
async fn precedence_scoped_present_but_empty_does_not_fall_through() {
    let state = state_with(None);
    seed_raw_setting(
        &state,
        &scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
        "",
    )
    .await;
    seed_raw_setting(&state, STORE_NAME_SETTINGS_KEY, "Bare Store").await;

    let view = read_settings(&state, PRECEDENCE_TENANT)
        .await
        .expect("read must succeed");
    assert_eq!(
        view.store_name.as_deref(),
        Some(""),
        "an EMPTY scoped row still EXISTS and wins; falling through to the bare \
         row would resurrect a value the tenant deliberately blanked, got {:?}",
        view.store_name
    );
    assert_ne!(
        view.store_name.as_deref(),
        Some("Bare Store"),
        "the bare row must not surface behind an existing empty scoped row"
    );
}

/// The same outcomes through the public GET, i.e. the `SettingsView` the
/// operator actually receives is unchanged by the batch rewrite: field names,
/// presence and JSON types all still hold.
#[tokio::test]
async fn get_settings_reports_the_batched_precedence_per_case() {
    for (label, scoped, bare, expected) in [
        ("scoped only", Some("Scoped"), None::<&str>, Some("Scoped")),
        ("bare only", None, Some("Bare"), Some("Bare")),
        ("both present", Some("Scoped"), Some("Bare"), Some("Scoped")),
        // The whole point of the fourth case: "" is an answer, not an absence.
        ("scoped empty", Some(""), Some("Bare"), Some("")),
        ("neither", None, None, None),
    ] {
        let state = state_with(None);
        if let Some(v) = scoped {
            seed_raw_setting(
                &state,
                &scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
                v,
            )
            .await;
        }
        if let Some(v) = bare {
            seed_raw_setting(&state, STORE_NAME_SETTINGS_KEY, v).await;
        }

        let resp = router(state)
            .oneshot(get_settings(Some(PRECEDENCE_TENANT), None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}");
        let json = body_json(resp).await;
        assert_eq!(json["tenant"], PRECEDENCE_TENANT, "{label}");
        assert_eq!(
            json["store_name"],
            match expected {
                Some(v) => serde_json::Value::String(v.into()),
                None => serde_json::Value::Null,
            },
            "{label}: the GET response must report the same effective value the \
             per-key read did"
        );
        // The response shape is untouched by the rewrite.
        for field in [
            "store_name",
            "smtp_config",
            "report_schedule",
            "last_report_sent_at",
        ] {
            assert!(
                json.get(field).is_some(),
                "{label}: SettingsView must still carry {field}"
            );
        }
        assert!(
            json["smtp_config"].is_null() && json["report_schedule"].is_null(),
            "{label}: bases that were never seeded stay null"
        );
    }
}

/// An empty settings table resolves to four `None`s — the batched statement
/// returns no rows at all, and the fold must not invent any.
#[tokio::test]
async fn batched_read_of_an_empty_settings_table_is_all_none() {
    let state = state_with(None);
    let view = read_settings(&state, PRECEDENCE_TENANT)
        .await
        .expect("an empty table is not an error");
    assert!(view.store_name.is_none());
    assert!(view.smtp_config.is_none());
    assert!(view.report_schedule.is_none());
    assert!(view.last_report_sent_at.is_none());
    assert_eq!(view.tenant, PRECEDENCE_TENANT);
}

/// The SQLite fetch binds its own candidate keys and nothing else: a row that
/// is not among them must not be able to influence the outcome. This is what
/// makes the single statement equivalent to the per-key reads it replaced.
#[tokio::test]
async fn batched_sqlite_fetch_reads_only_the_candidate_keys() {
    let state = state_with(None);
    let keys = read_settings_candidate_keys(PRECEDENCE_TENANT);
    seed_raw_setting(&state, "unrelated.key", "nope").await;
    seed_raw_setting(
        &state,
        &scoped_key(STORE_NAME_SETTINGS_KEY, "another-tenant"),
        "Other",
    )
    .await;

    let rows = {
        let db = state.db.lock().await;
        get_settings_batch_sqlite(&db, &keys).expect("batch read must succeed")
    };
    assert!(
        rows.is_empty(),
        "no candidate key has a row, so the batch must return nothing: {:?}",
        rows.keys().collect::<Vec<_>>()
    );
}

/// All four bases resolve independently in one pass — the batch is not
/// accidentally collapsing them into one lookup.
#[tokio::test]
async fn batched_read_resolves_each_base_independently() {
    let state = state_with(None);
    // base 1: scoped only; base 2: bare only; base 3: scoped empty; base 4: none.
    seed_raw_setting(
        &state,
        &scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
        "Scoped Store",
    )
    .await;
    let bare_smtp = r#"{"host":"bare.example"}"#;
    seed_raw_setting(&state, SMTP_CONFIG_SETTINGS_KEY, bare_smtp).await;
    seed_raw_setting(
        &state,
        &scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, PRECEDENCE_TENANT),
        "",
    )
    .await;
    seed_raw_setting(&state, REPORT_SCHEDULE_SETTINGS_KEY, r#"{"enabled":true}"#).await;

    let keys = read_settings_candidate_keys(PRECEDENCE_TENANT);
    let (store_name, smtp_raw, schedule_raw, last_sent) = {
        let db = state.db.lock().await;
        let rows = get_settings_batch_sqlite(&db, &keys).unwrap();
        drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        resolve_settings_from_map(&rows, PRECEDENCE_TENANT)
    };

    assert_eq!(store_name.as_deref(), Some("Scoped Store"));
    assert_eq!(smtp_raw.as_deref(), Some(bare_smtp));
    assert_eq!(
        schedule_raw.as_deref(),
        Some(""),
        "an empty scoped row wins over a live bare row, per base"
    );
    assert!(
        last_sent.is_none(),
        "a base with no rows at all resolves to None"
    );
}

/// The batched map is a `HashMap`, which has no order — resolution must never
/// depend on which row came back first. Both insertion orders are asserted.
#[test]
fn resolution_is_independent_of_row_order() {
    for scoped_inserted_first in [true, false] {
        let mut rows = std::collections::HashMap::new();
        let mut put = |key: String, value: &str| {
            rows.insert(key, value.to_string());
        };
        if scoped_inserted_first {
            put(
                scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
                "Scoped",
            );
            put(STORE_NAME_SETTINGS_KEY.to_string(), "Bare");
        } else {
            put(STORE_NAME_SETTINGS_KEY.to_string(), "Bare");
            put(
                scoped_key(STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT),
                "Scoped",
            );
        }
        assert_eq!(
            resolve_scoped_from_map(&rows, STORE_NAME_SETTINGS_KEY, PRECEDENCE_TENANT).as_deref(),
            Some("Scoped"),
            "scoped wins regardless of fetch order (scoped inserted first:              {scoped_inserted_first})"
        );
    }
}

// ── Failure arms: storage gone, malformed rows ─────────────────

/// The settings table is gone (broken migration, wrong database):
/// reads and writes are 500s naming the failed phase — never a 200
/// empty view that would tell the admin the tenant has no config, and
/// never a 400 blaming the request.
#[tokio::test]
async fn settings_db_failure_is_500_with_phase_named() {
    let state = state_with(Some("sekret"));
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let app = router(state);

    let resp = app
        .clone()
        .oneshot(get_settings(Some("tenant-a"), Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "settings_read_failed");

    let resp = app
        .clone()
        .oneshot(put_settings(
            r#"{"tenant":"tenant-a","store_name":"Store"}"#,
            Some("sekret"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "settings_write_failed");

    // The SMTP lane reads the stored blob first (keep-on-blank merge);
    // that read failing is also a write-phase 500, before any write.
    let body = format!(r#"{{"tenant":"tenant-a","smtp_config":{}}}"#, smtp_json());
    let resp = app
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "settings_write_failed");
}

/// Malformed stored rows degrade per-field to null: a corrupt
/// smtp_config or report_schedule must not fail the whole read or hide
/// the fields that did parse (the report loop tolerates per-tenant
/// parse failures the same way).
#[tokio::test]
async fn malformed_stored_rows_degrade_to_null_per_field() {
    let state = state_with(Some("sekret"));
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "INSERT INTO settings (key, value) VALUES
                ('store.name:tenant-a', 'Good Store'),
                ('smtp_config:tenant-a', 'not json at all'),
                ('report_schedule:tenant-a', '{\"enabled\":\"yes\"}'),
                ('report_last_sent_at:tenant-a', '2026-01-01T08:00:00Z')",
        )
        .unwrap();
    }
    let resp = router(state)
        .oneshot(get_settings(Some("tenant-a"), Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["store_name"], "Good Store");
    assert!(
        json["smtp_config"].is_null(),
        "malformed smtp -> null: {json}"
    );
    assert!(
        json["report_schedule"].is_null(),
        "malformed schedule -> null: {json}"
    );
}

/// A stored SMTP password that is well-formed ciphertext shape but
/// fails authentication (tampered / wrong key) must fail closed to a
/// null config — never echo the ciphertext as if it were the secret.
#[tokio::test]
async fn tampered_smtp_ciphertext_fails_closed_to_null() {
    let state = state_with(Some("sekret"));
    // Provision a real config first so the stored password is genuine
    // at-rest ciphertext, then flip characters in it.
    let app = router(state.clone());
    let body = format!(r#"{{"tenant":"tenant-a","smtp_config":{}}}"#, smtp_json());
    let resp = app
        .clone()
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    {
        let db = state.db.lock().await;
        let raw: String = db
            .query_row(
                "SELECT value FROM settings WHERE key = 'smtp_config:tenant-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let pwd = value["password"].as_str().unwrap().to_owned();
        assert_ne!(pwd, "secret", "stored password must be ciphertext");
        let mut chars: Vec<char> = pwd.chars().collect();
        // Flip a character well inside the payload, keeping the shape.
        let mid = chars.len() / 2;
        chars[mid] = if chars[mid] == 'A' { 'B' } else { 'A' };
        value["password"] = serde_json::Value::String(chars.into_iter().collect());
        db.execute(
            "UPDATE settings SET value = ?1 WHERE key = 'smtp_config:tenant-a'",
            rusqlite::params![value.to_string()],
        )
        .unwrap();
    }
    let resp = app
        .oneshot(get_settings(Some("tenant-a"), Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(
        json["smtp_config"].is_null(),
        "tampered ciphertext must not surface: {json}"
    );
}

// ── Null-delete per field + wrong-type refusal ───────────────────────

/// Explicit `null` deletes the scoped override for EVERY field, not just
/// the store name: a nulled smtp_config/report_schedule falls back to the
/// bare row again, which is the documented way to un-provision a tenant
/// without touching the deployment-wide config.
#[tokio::test]
async fn null_deletes_scoped_smtp_and_schedule_overrides() {
    let state = state_with(None);
    seed_raw_setting(&state, SMTP_CONFIG_SETTINGS_KEY, &smtp_json()).await;
    let app = router(state);

    let body = format!(
        r#"{{"tenant":"tenant-b","smtp_config":{},"report_schedule":{}}}"#,
        smtp_blob(
            "scoped.example.com",
            465,
            Some("scoped-user"),
            Some("scoped-secret")
        ),
        schedule_json()
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["host"], "scoped.example.com");
    assert_eq!(json["report_schedule"]["cadence"], "daily");

    let resp = app
        .clone()
        .oneshot(put_settings(
            r#"{"tenant":"tenant-b","smtp_config":null,"report_schedule":null}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(
        json["smtp_config"]["host"], "smtp.example.com",
        "deleting the scoped smtp override must fall back to the bare row"
    );
    assert!(
        json["report_schedule"].is_null(),
        "deleting the scoped schedule with no bare row must read null"
    );

    // The bare row itself is untouched by a tenant's null-delete.
    let resp = app.oneshot(get_settings(None, None)).await.unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["host"], "smtp.example.com");
}

/// A field carrying the wrong JSON type is a refusal, not a silent
/// leave-untouched: `deserialize_field` must surface the type error so the
/// extractor rejects the request and nothing is stored.
#[tokio::test]
async fn put_with_wrong_typed_store_name_is_refused_and_stores_nothing() {
    // Directly at the deserializer seam first: the error must name the
    // mismatch rather than collapsing into absent/null semantics.
    let err = match serde_json::from_str::<PutSettingsRequest>(r#"{"store_name":123}"#) {
        Ok(_) => panic!("a numeric store_name must not deserialize"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("invalid type"),
        "error must name the type mismatch, got: {err}"
    );

    let app = router(state_with(None));
    let resp = app
        .clone()
        .oneshot(put_settings(r#"{"store_name":123}"#, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let resp = app.oneshot(get_settings(None, None)).await.unwrap();
    let json = body_json(resp).await;
    assert!(
        json["store_name"].is_null(),
        "a refused PUT must store nothing"
    );
}

/// Defence in depth, handler level: the router's admin middleware
/// answers 401 before these handlers run (covered above through
/// `router(...)`), so the in-handler check is only reachable when a
/// mount wires the handlers without that middleware. Pin it directly:
/// a mount that forgets the middleware must still refuse, and the
/// refused PUT must store nothing.
#[tokio::test]
async fn settings_handlers_refuse_without_admin_key_even_unmounted() {
    let state = state_with(Some("sekret"));

    let resp = get_settings_handler(
        State(state.clone()),
        HeaderMap::new(),
        Query(GetSettingsParams { tenant: None }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_admin_key");

    let mut wrong = HeaderMap::new();
    wrong.insert("x-admin-key", "wrong".parse().unwrap());
    let resp = put_settings_handler(
        State(state.clone()),
        wrong,
        Json(PutSettingsRequest {
            tenant: None,
            store_name: Some(Field::Value("Hijacked".into())),
            smtp_config: None,
            report_schedule: None,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_admin_key");

    // The refused write stored nothing: an authorised read is empty.
    let mut ok = HeaderMap::new();
    ok.insert("x-admin-key", "sekret".parse().unwrap());
    let resp =
        get_settings_handler(State(state), ok, Query(GetSettingsParams { tenant: None })).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(body_json(resp).await["store_name"].is_null());
}

// ── Corrupt-typed row: read failure, and PUT re-read failure ─────────

/// A settings row whose value is stored as a BLOB (a writer outside this
/// lane, a restored backup with the wrong affinity) cannot be read back
/// as text. That is a storage failure, not "tenant has no config": GET
/// answers 500 `settings_read_failed`, and a PUT whose own write succeeds
/// still answers 500 naming the READ phase when its re-read trips over
/// the corrupt row — while the written store name really is in the table,
/// so the 500 must not be read as "nothing saved".
#[tokio::test]
async fn blob_typed_settings_row_fails_read_and_put_reread_with_phase_named() {
    let state = state_with(Some("sekret"));
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params!["smtp_config:tenant-a", vec![0xff_u8, 0xfe, 0x00]],
        )
        .unwrap();
        let stored_type: String = db
            .query_row(
                "SELECT typeof(value) FROM settings WHERE key = 'smtp_config:tenant-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored_type, "blob", "fixture must really store a BLOB");
    }
    let app = router(state.clone());

    let resp = app
        .clone()
        .oneshot(get_settings(Some("tenant-a"), Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "settings_read_failed");

    // The store-name write itself is fine; only the re-read fails.
    let resp = app
        .oneshot(put_settings(
            r#"{"tenant":"tenant-a","store_name":"Written Anyway"}"#,
            Some("sekret"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        body_json(resp).await["error"],
        "settings_read_failed",
        "a successful write followed by a failed re-read must name the read phase"
    );
    let db = state.db.lock().await;
    let stored: String = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name:tenant-a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "Written Anyway",
        "the write landed; the 500 is about the re-read, not the save"
    );
}

// ── Postgres lifecycle: keep-on-blank merge + null-delete ─────────────

/// The PG twin of the SQLite keep-on-blank and null-delete pins, through
/// the real handlers: a second PUT that omits the SMTP username/password
/// must merge against the tenant's SCOPED row on Postgres (the arm
/// `stored_smtp_raw` takes when `state.pg` is set), preserving the pair
/// while the supplied host moves; then an explicit null for every field
/// deletes the scoped rows, so the effective view is empty again (the
/// throwaway database holds no bare rows to fall back to).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_settings_keep_on_blank_merge_and_null_delete_lifecycle() {
    let Some((pool, db_name, admin_pool)) = test_pool("oz_settings_lifecycle").await else {
        eprintln!(
            "skipping pg_settings_keep_on_blank_merge_and_null_delete_lifecycle: \
             throwaway_test_pool returned None"
        );
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let ns = uuid::Uuid::now_v7().simple().to_string();
    let tenant = format!("pg-life-{ns}");
    let query_pool = pool.clone();
    let state = AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: Some(pool),
        admin_key: Some("sekret".into()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    let app = router(state);

    // Provision all three fields for the tenant.
    let body = format!(
        r#"{{"tenant":"{tenant}","store_name":"Life Store","smtp_config":{},"report_schedule":{}}}"#,
        smtp_json(),
        schedule_json()
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "provisioning PUT on PG");
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["password"], "secret");

    // Move the relay, omitting username AND password: the scoped row's
    // credential pair must survive on the PG merge arm too.
    let body = format!(
        r#"{{"tenant":"{tenant}","smtp_config":{}}}"#,
        smtp_blob("smtp2.example.com", 465, None, None)
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "keep-on-blank PUT on PG");
    let json = body_json(resp).await;
    assert_eq!(json["smtp_config"]["host"], "smtp2.example.com");
    assert_eq!(
        json["smtp_config"]["username"], "u",
        "absent username must keep the scoped row's account on PG"
    );
    assert_eq!(
        json["smtp_config"]["password"], "secret",
        "absent password must keep the scoped row's secret on PG"
    );
    assert_eq!(
        json["store_name"], "Life Store",
        "fields absent from the second PUT stay untouched"
    );
    assert_eq!(json["report_schedule"]["cadence"], "daily");
    let raw = pg_raw(&query_pool, &scoped_key(SMTP_CONFIG_SETTINGS_KEY, &tenant))
        .await
        .expect("scoped smtp row must exist after the merge");
    assert!(
        !raw.contains("secret"),
        "the carried-over secret stays encrypted at rest on PG, got: {raw}"
    );

    // Explicit null for every field deletes the scoped overrides.
    let body = format!(
        r#"{{"tenant":"{tenant}","store_name":null,"smtp_config":null,"report_schedule":null}}"#
    );
    let resp = app
        .clone()
        .oneshot(put_settings(&body, Some("sekret")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "null-delete PUT on PG");
    let json = body_json(resp).await;
    assert!(
        json["store_name"].is_null(),
        "store override deleted: {json}"
    );
    assert!(
        json["smtp_config"].is_null(),
        "smtp override deleted: {json}"
    );
    assert!(
        json["report_schedule"].is_null(),
        "schedule override deleted: {json}"
    );
    for base in [
        STORE_NAME_SETTINGS_KEY,
        SMTP_CONFIG_SETTINGS_KEY,
        REPORT_SCHEDULE_SETTINGS_KEY,
    ] {
        assert_eq!(
            pg_raw(&query_pool, &scoped_key(base, &tenant)).await,
            None,
            "{base}: null must DELETE the scoped row on PG, not blank it"
        );
    }

    drop(app); // skipcq: RS-E1011 -- release the pool before dropping the database
    drop(query_pool); // skipcq: RS-E1011 -- release the pool before dropping the database
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

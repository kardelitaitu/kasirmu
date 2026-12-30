use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use axum::body::to_bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use std::sync::Arc;
use tokio::sync::Mutex;

fn state() -> AppState {
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&db);
    AppState {
        db: Arc::new(Mutex::new(db)),
        pg: None,
        admin_key: None,
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    }
}

fn claims(tenant_id: Option<&str>) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: "test-token".into(),
        jti: "jti-1".into(),
        exp: 9999999999,
        iat: 1000000000,
        tenant_id: tenant_id.map(|s| s.to_owned()),
        terminal_id: None,
        permissions: None,
    }
}

fn body() -> CreateTaxRateRequest {
    CreateTaxRateRequest {
        name: "VAT 10%".into(),
        rate_bps: 1000,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: None,
    }
}

// ── store_error_response mapping ───────────────────────────────

#[test]
fn store_error_response_maps_validation_to_400() {
    let resp = store_error_response(CoreError::Validation {
        message: "bad input".into(),
        field: "name",
    })
    .into_response();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn store_error_response_maps_conflict_to_409() {
    let resp = store_error_response(CoreError::Conflict {
        entity: "tax_rate",
        field: "name",
    })
    .into_response();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[test]
fn store_error_response_maps_not_found_to_404() {
    let resp = store_error_response(CoreError::NotFound {
        entity: "tax_rate",
        id: "x".into(),
    })
    .into_response();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn store_error_response_maps_unknown_to_500() {
    let resp = store_error_response(CoreError::Internal("boom".into())).into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

// ── create_tax_rate handler ────────────────────────────────────

#[tokio::test]
async fn create_tax_rate_returns_201_with_default_tenant() {
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);

    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["name"], "VAT 10%");
    assert_eq!(json["rate_bps"], 1000);
    assert!(json["is_default"].as_bool().unwrap());
}

#[tokio::test]
async fn create_tax_rate_stamps_tenant_from_claims() {
    let app_state = state();
    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(Some("tenant-42"))),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);

    let db = app_state.db.lock().await;
    let tenant: String = db
        .query_row(
            "SELECT tenant_id FROM tax_rates WHERE name = 'VAT 10%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tenant, "tenant-42",
        "tenant_id must be stamped from JWT claims"
    );
}

/// The `tenant_id` stamp is not decoration: the branch snapshot filter is
/// `WHERE tenant_id = ?`, so a rate whose stamp never landed is invisible to
/// every till while the operator's 201 says it was saved. Both stamps used to be
/// `warn!`-and-carry-on, on a row the store had already autocommitted — so the
/// failure left an unscoped row AND reported success, and a retry would author a
/// duplicate (a POST is deliberately additive here).
///
/// The test makes the stamp impossible and asserts both halves: the request must
/// fail, and the row must be gone. Failing without a transaction would satisfy
/// only the first — the insert is still committed — which is why the fix wraps
/// the whole write, not just the stamp.
#[tokio::test]
async fn create_tax_rate_fails_when_the_tenant_stamp_fails_and_leaves_no_row() {
    let app_state = state();
    {
        let db = app_state.db.lock().await;
        // The INSERT must succeed; the stamp must not.
        db.execute_batch(
            "CREATE TRIGGER refuse_tenant_stamp BEFORE UPDATE ON tax_rates
             BEGIN SELECT RAISE(ABORT, 'stamp refused'); END;",
        )
        .unwrap();
    }

    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(Some("tenant-42"))),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a rate the snapshot cannot scope must not be reported as created"
    );

    let db = app_state.db.lock().await;
    let rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE name = 'VAT 10%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        rows, 0,
        "the failed write must roll back — leaving the row behind turns the retry \
         into a second rate with the same name"
    );
}

#[tokio::test]
async fn create_tax_rate_returns_400_on_validation_error() {
    let bad = CreateTaxRateRequest {
        name: "".into(), // empty name → store validation error
        rate_bps: 1000,
        is_default: false,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: None,
    };
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(bad),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

/// TAX-RATE-CEILING: the endpoint refuses a rate core would refuse, on the
/// arm this suite can exercise.
///
/// The ceiling itself is pinned in `pg::tax_rates::tests` against the
/// Postgres validator (the arm that used to accept any non-negative rate).
/// This test pins the OTHER arm of the same endpoint, so a future change
/// cannot make the two disagree again in either direction: the SQLite arm
/// delegates to core `Store::create_tax_rate_scoped`, whose bound is
/// `MAX_TAX_RATE_BPS`.
#[tokio::test]
async fn create_tax_rate_refuses_a_rate_above_the_device_ceiling() {
    let mut over = body();
    over.rate_bps = kasirmu_core::db::tax::MAX_TAX_RATE_BPS + 1;
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(over),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "a rate the device layer refuses must not be creatable through the hub"
    );
}

/// The update door shares the same bound as the create door.
/// The update arm has the same post-commit stamp as the create arm, and the same
/// lie when it fails: `update_tax_rate_scoped` commits its own transaction, then
/// the hub-authored `rounding_mode` is written with `warn!`-and-carry-on, and the
/// route answers 200 either way. The operator sets a mode, the hub says OK, and
/// the branch keeps rounding by its own preference.
///
/// The trigger is `BEFORE UPDATE OF rounding_mode` on purpose: a plain
/// `BEFORE UPDATE ON tax_rates` would also catch the store's own UPDATE and
/// prove nothing about the stamp. The assertions are the rollback, not just the
/// status — a 500 that left the rename behind would be a different bug.
#[tokio::test]
async fn update_tax_rate_fails_when_the_mode_stamp_fails_and_reverts_the_row() {
    let app_state = state();
    let created = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let id = json["id"].as_str().expect("created id").to_owned();

    {
        let db = app_state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER refuse_mode_stamp BEFORE UPDATE OF rounding_mode ON tax_rates
             BEGIN SELECT RAISE(ABORT, 'mode refused'); END;",
        )
        .unwrap();
    }

    let update = UpdateTaxRateRequest {
        name: "VAT 12%".into(),
        rate_bps: 1200,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: Some("truncate".into()),
    };
    let response = update_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        axum::extract::Path(id.clone()),
        Json(update),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a mode that did not land must not be reported as saved"
    );

    let db = app_state.db.lock().await;
    let (name, mode): (String, String) = db
        .query_row(
            "SELECT name, coalesce(rounding_mode, '') FROM tax_rates WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        name, "VAT 10%",
        "the failed stamp must roll the rename back, not report 500 over a committed edit"
    );
    assert_eq!(mode, "", "the row must keep the mode it had");
}

#[tokio::test]
async fn update_tax_rate_refuses_a_rate_above_the_device_ceiling() {
    let app_state = state();
    let created = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let id = json["id"].as_str().expect("created id").to_owned();

    let update = UpdateTaxRateRequest {
        name: "VAT 10%".into(),
        rate_bps: kasirmu_core::db::tax::MAX_TAX_RATE_BPS + 1,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: None,
    };
    let response = update_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        axum::extract::Path(id),
        Json(update),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let db = app_state.db.lock().await;
    let rate: i64 = db
        .query_row(
            "SELECT rate_bps FROM tax_rates WHERE name = 'VAT 10%' AND is_active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rate, 1000, "the refused update left the row untouched");
}
#[tokio::test]
async fn create_tax_rate_allows_duplicate_name() {
    // The store has NO uniqueness constraint on tax_rates.name (verified:
    // no UNIQUE index and no CoreError::Conflict in the tax store), so a
    // duplicate-name create is legal and must return 201. This pins the
    // current contract — if name uniqueness is added later, this test
    // will fail and force the handler's 409 path to be exercised.
    let app_state = state();
    {
        let db = app_state.db.lock().await;
        let store = Store::new(&db);
        store
            .create_tax_rate("VAT 10%", 1000, false, false)
            .unwrap();
    }
    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "duplicate tax-rate names are currently legal (no unique constraint)"
    );
}

// ── CreateTaxRateRequest deserialization ────────────────────

#[test]
fn create_tax_rate_request_minimal() {
    let json = r#"{"name":"VAT 10%","rate_bps":1000,"is_default":true,"is_inclusive":false}"#;
    let req: CreateTaxRateRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.name, "VAT 10%");
    assert_eq!(req.rate_bps, 1000);
    assert!(req.is_default);
    assert!(!req.is_inclusive);
}

#[test]
fn create_tax_rate_request_inclusive() {
    let json = r#"{"name":"GST 5%","rate_bps":500,"is_default":false,"is_inclusive":true}"#;
    let req: CreateTaxRateRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.name, "GST 5%");
    assert_eq!(req.rate_bps, 500);
    assert!(!req.is_default);
    assert!(req.is_inclusive);
}

// ── scoped-authoring boundary (D8: the hub is the authoring door) ──

#[tokio::test]
async fn create_tax_rate_accepts_scope_and_window_fields() {
    let mut scoped = body();
    scoped.location_id = Some("default".into());
    scoped.effective_from = Some("2026-10-01".into());
    scoped.effective_to = Some("2027-10-01".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(scoped),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn create_tax_rate_refuses_both_scope_arms_with_400() {
    let mut ambiguous = body();
    ambiguous.legal_entity_id = Some("whatever".into());
    ambiguous.location_id = Some("default".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(ambiguous),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_tax_rate_refuses_empty_period_with_400() {
    // effective_to == effective_from covers no day at all (exclusive end),
    // which core's writers refuse and the hub boundary must refuse too.
    let mut empty = body();
    empty.location_id = Some("default".into());
    empty.effective_from = Some("2026-10-01".into());
    empty.effective_to = Some("2026-10-01".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(empty),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_tax_rate_refuses_malformed_window_date_with_400() {
    let mut malformed = body();
    malformed.effective_from = Some("01-10-2026".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(malformed),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_tax_rate_refuses_unknown_location_scope_with_400() {
    // The target row does not exist in the hub's shared database — the
    // boundary check (not the FK) must produce the typed 400.
    let mut unknown = body();
    unknown.location_id = Some("no-such-location".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(unknown),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

// ── E1-9: rounding_mode on the authoring door ───────────────────
//
// The hub carries the statutory rounding mode (D8 hub-only authoring):
// accept the three CHECK values, refuse anything else with a clean 400,
// and read the stored value back through the SQLite arm mirror stamp.

#[tokio::test]
async fn create_tax_rate_accepts_half_up_and_stores_it() {
    let app_state = state();
    let mut req = body();
    req.rounding_mode = Some("half_up".into());
    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(req),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);

    let db = app_state.db.lock().await;
    let mode: String = db
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE name = 'VAT 10%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "half_up", "hub-authored mode must be stored as TEXT");
}

#[tokio::test]
async fn create_tax_rate_accepts_truncate_and_stores_it() {
    let app_state = state();
    let mut req = body();
    req.rounding_mode = Some("truncate".into());
    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(req),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);

    let db = app_state.db.lock().await;
    let mode: String = db
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE name = 'VAT 10%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "truncate");
}

#[tokio::test]
async fn create_tax_rate_omitted_mode_stays_store_preference() {
    // Omitted / '' = store preference: the column keeps its '' default and
    // the mirror stamp never fires.
    let app_state = state();
    let response = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::CREATED);

    let db = app_state.db.lock().await;
    let mode: String = db
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE name = 'VAT 10%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "");
}

#[tokio::test]
async fn create_tax_rate_refuses_unknown_mode_with_400() {
    // 'bankers' is not one of the three CHECK values — a hub-authored mode
    // the branch CHECK would refuse must die at the boundary, clean 400.
    let mut bad = body();
    bad.rounding_mode = Some("bankers".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(bad),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_tax_rate_refuses_wrong_case_mode_with_400() {
    // Exactly 'half_up' — the CHECK is byte-exact, so 'HALF_UP' is a
    // second spelling the boundary must refuse, not normalize.
    let mut bad = body();
    bad.rounding_mode = Some("HALF_UP".into());
    let response = create_tax_rate(
        State(state()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(bad),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn update_tax_rate_carries_rounding_mode() {
    let app_state = state();
    let created = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let id = json["id"].as_str().expect("created id").to_owned();

    let update = UpdateTaxRateRequest {
        name: "VAT 10%".into(),
        rate_bps: 1100,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: Some("truncate".into()),
    };
    let response = update_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        axum::extract::Path(id),
        Json(update),
    )
    .await
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    let db = app_state.db.lock().await;
    let (mode, rate_bps): (String, i64) = db
        .query_row(
            "SELECT rounding_mode, rate_bps FROM tax_rates WHERE name = 'VAT 10%' AND is_active = 1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(mode, "truncate");
    assert_eq!(rate_bps, 1100, "update rewrote the row in place");
}
/// MSL-30: a DB failure in the scope probe must not be reported as a
/// tenant-mismatch validation error.
///
/// `check_scope_target_sqlite` read the owner with `.unwrap_or(None)`, which
/// maps EVERY `rusqlite::Error` to `None` -- so a broken query failed the
/// tenant comparison and the caller got
/// "legal_entity_id '...' does not reference an existing legal_entities of this
/// tenant". A wrong diagnosis that also hides the fault. The Postgres twin
/// (`pg::scope_target_exists`) propagates with `.map_err(PgError::Db)?`.
#[tokio::test]
async fn a_db_failure_in_the_scope_probe_is_not_reported_as_a_tenant_mismatch() {
    let state = state();
    {
        let db = state.db.lock().await;
        // The scope id EXISTS for this tenant...
        db.execute(
            "INSERT INTO legal_entities (id, tenant_id, name) VALUES ('le-1', 'default', 'Entity One')",
            [],
        )
        .unwrap();
        // ...but the probe's own READ will fail.
        db.execute_batch("ALTER TABLE legal_entities RENAME TO legal_entities_hidden;")
            .unwrap();
    }

    let mut req = body();
    req.legal_entity_id = Some("le-1".into());
    let resp = create_tax_rate(
        State(state),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(req),
    )
    .await
    .into_response();

    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).to_string();

    assert!(
        !text.contains("does not reference an existing"),
        "a DB failure must not be reported as a scope/tenant validation error; got {status} {text}"
    );
}
/// MSL-31: the update path's tenant-ownership probe has the same shape MSL-30
/// fixed on the create path.
///
/// `update_tax_rate` reads the row's `tenant_id` to prove the rate belongs to the
/// caller's tenant before core's tenant-blind update runs. It used
/// `.unwrap_or(None)`, so a `rusqlite::Error` became `None`, failed the comparison,
/// and was answered with `NotFound { entity: "tax_rate" }` -- "no such rate" while
/// the rate exists and the database is the thing failing.
#[tokio::test]
async fn a_db_failure_in_the_update_owner_probe_is_not_reported_as_not_found() {
    let app_state = state();
    let created = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let id = json["id"].as_str().expect("created id").to_owned();

    // Force the ownership probe's own READ to fail, while the row stays present.
    {
        let db = app_state.db.lock().await;
        db.execute_batch("ALTER TABLE tax_rates RENAME TO tax_rates_hidden;")
            .unwrap();
    }

    let update = UpdateTaxRateRequest {
        name: "Renamed".into(),
        rate_bps: 1200,
        is_default: true,
        is_inclusive: false,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: None,
    };
    let response = update_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(None)),
        axum::extract::Path(id),
        Json(update),
    )
    .await
    .into_response();

    assert_ne!(
        response.status(),
        StatusCode::NOT_FOUND,
        "a DB failure must not be answered as NotFound -- the rate exists"
    );
}

/// A broken tax_rates table is a 500 on create and update. The update
/// half is the MSL-31 arm: the ownership query failing must not be
/// rendered as "no such rate" (404) when the database is the thing
/// that is broken.
#[tokio::test]
async fn tax_db_failure_is_500_not_404() {
    let app_state = state();
    {
        let db = app_state.db.lock().await;
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TABLE tax_rates")
            .unwrap();
    }

    let resp = create_tax_rate(
        State(app_state.clone()),
        HeaderMap::new(),
        Extension(claims(Some("tenant-a"))),
        Json(body()),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = update_tax_rate(
        State(app_state),
        HeaderMap::new(),
        Extension(claims(Some("tenant-a"))),
        Path("rate-1".to_string()),
        Json(UpdateTaxRateRequest {
            name: "VAT 11%".into(),
            rate_bps: 1100,
            is_default: true,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
            rounding_mode: None,
        }),
    )
    .await
    .into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

/// A real SQLite UNIQUE failure, captured from an actual duplicate
/// insert so the message shape is the engine's, not a hand-written
/// approximation that could drift from it.
fn sqlite_unique_error(table: &str) -> CoreError {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE {table} (tenant_id TEXT, tier TEXT, UNIQUE(tenant_id, tier));
         INSERT INTO {table} VALUES ('t1', 'standard');"
    ))
    .unwrap();
    let err = conn
        .execute(
            &format!("INSERT INTO {table} VALUES ('t1', 'standard')"),
            [],
        )
        .unwrap_err();
    CoreError::Db(err)
}

/// The per-tier default clash is a concurrent-author race, not a
/// server fault: it must surface as a retryable 409 with a readable
/// message, never a 500.
#[tokio::test]
async fn default_tax_rate_clash_maps_to_retryable_409() {
    let resp = store_error_response(sqlite_unique_error("tax_rates")).into_response();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        json["error"],
        "this tier already has a default tax rate; retry, or set the \
         default on the rate you mean to keep"
    );
}

/// Only the tax_rates tenant-keyed unique index means "default
/// clash". A unique failure anywhere else is not that race and must
/// stay a 500 — mapping it to 409 would tell the operator to retry
/// an operation that can never succeed.
#[test]
fn other_unique_failures_are_not_default_clashes() {
    assert!(default_conflict_response(&sqlite_unique_error("products")).is_none());
    let resp = store_error_response(sqlite_unique_error("products")).into_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

//! SALES-TENANT-01's route pins: every one of the three HTTP doors in
//! `routes/sales.rs` must take its tenant from the TOKEN, never from a
//! hardcoded literal, on BOTH backend branches.
//!
//! The exposure this file detects had two arms. The WRITE arm was
//! `routes/sales.rs:create_sale`: it resolved the tenant claim, spent it on the
//! idempotency slot at `:348`, and then reached the ledger with the dropped
//! value — `store.create_sale(&sale)`, a door that wrote `'default'` into the
//! row and into EVERY `sale_lines` row, because `insert_sale_with_lines` bound
//! the literal at position 17 and `insert_sale_line` never named the column at
//! all. The READ arm was `:236`, `:396` and `:437` — `get_sale`, `get_sale` by
//! id and `update_sale_status` resolved the store BEFORE any tenant scoping and
//! then read and wrote by primary key alone, so a caller holding ANY tenant's
//! token could read and transition ANY tenant's sale. Both arms shared one
//! shape: the POSTGRES twin of each rarely had the right shape already (every
//! `crate::pg::*` call on this surface passes `tenant_id`); only the sqlite arm
//! — the arm `AppState::test` selects, and the arm `apps/cloud-server/src/main.rs:337`
//! SELECTS for a cloud server running on the SQLite backend — dropped it.
//!
//! WHICH CONFIG THIS IS, AND WHICH IT IS NOT. This file is the "can tenant B
//! reach tenant A's `sale_id` via HTTP" pins; the shoes for "the idempotency
//! slot is scoped too" already existed in `sales_idempotency_tests.rs:242` and
//! passed BEFORE the fix — sale ids are globally unique, so a tenant-free read
//! resolves a known id to its own row, and that test cannot see a missing
//! predicate on a row the caller does not own. The two files are complements:
//! that one proves the claim scopes the SLOT, this one proves it scopes the
//! LEDGER and both reads. The Postgres arm is asserted with a claim of zero
//! density, NOT by running a database; its pins are above in core and
//! `pg/*`, and the config that serves it was never affected.
//!
//! None of the four reaches for `sale.tenant_id` on the response: `Sale` carries
//! no tenant field (it is an import/export document shared with the CLI), so the
//! column is proven through the cross-tenant refusal and through a direct SQL
//! read, not through a field the schema does not model.
use crate::auth;
use crate::{AppState, router};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const TENANT_A: &str = "org-a";
const TENANT_B: &str = "org-b";

fn token(tenant: Option<&str>) -> String {
    auth::create_token("terminal-1", Some(1), tenant, None)
        .expect("token mint")
        .token
}

struct Ctx {
    app: axum::Router,
    db: Arc<tokio::sync::Mutex<rusqlite::Connection>>,
}

fn ctx() -> Ctx {
    // Loopback surface (the `AppState::test` default): legacy
    // tokens may write here, and a tenant claim, when present, is
    // still the tenant authority these pins exercise.
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    let db = state.db.clone();
    Ctx {
        app: router(state),
        db,
    }
}

fn cloud_ctx() -> Ctx {
    // The multi-tenant (cloud) surface: no single-tenant marker,
    // so a tenantless token must refuse rather than default.
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.surface = crate::mount::MountSurface::Cloud;
    let db = state.db.clone();
    Ctx {
        app: router(state),
        db,
    }
}

fn basket(sku: &str, units: i64) -> Value {
    serde_json::json!({
        "lines": [{
            "sku": sku,
            "qty": 1,
            "unit_price": { "minor_units": units, "currency": "USD" }
        }]
    })
}

fn post(
    tenant: Option<&str>,
    key: Option<&str>,
    body: &Value,
    method: &str,
    uri: &str,
) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = tenant {
        b = b.header("authorization", format!("Bearer {}", token(Some(t))));
    }
    if let Some(k) = key {
        b = b.header("idempotency-key", k);
    }
    b.body(Body::from(serde_json::to_vec(body).unwrap()))
        .unwrap()
}

async fn sale(
    app: &axum::Router,
    tenant: &str,
    key: &str,
    sku: &str,
    minor: i64,
) -> (StatusCode, String) {
    let res = app
        .clone()
        .oneshot(post(
            Some(tenant),
            Some(key),
            &basket(sku, minor),
            "POST",
            "/api/v1/sales",
        ))
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let id = json["id"].as_str().unwrap_or_default().to_string();
    (status, id)
}

/// A token minted with NO `tenant_id` claim, hitting a tenant-scoped read on a
/// surface that never declared itself single-tenant.
///
/// CLOUD-TENANT-MISSING-BECOMES-DEFAULT-01. Every reader in this crate did
/// `claims.tenant_id.as_deref().unwrap_or("default")`, so an unscoped token read and
/// wrote the literal `default` tenant's data — ABSENT scope became GRANTED scope,
/// and `routes/terminals.rs` lets anyone register `"default"` as an ordinary tenant
/// id. The embedded (local) surface is exempt ON PURPOSE: it declares itself with
/// `SingleTenantSurface`, so absent really does mean "the one store".
#[tokio::test]
async fn a_tenantless_token_is_refused_by_the_cloud_surface() {
    let ctx = cloud_ctx();
    let req = Request::builder()
        .uri("/api/v1/products")
        .header("authorization", format!("Bearer {}", token(None)))
        .body(Body::empty())
        .unwrap();
    let res = ctx.app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "an unscoped token must not be promoted to the `default` tenant"
    );
    let body: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes())
        .unwrap_or(Value::Null);
    assert_eq!(body["error"], "tenant_claim_required");
}

#[tokio::test]
async fn a_scoped_token_still_reads_on_the_cloud_surface() {
    let ctx = cloud_ctx();
    let req = Request::builder()
        .uri("/api/v1/products")
        .header("authorization", format!("Bearer {}", token(Some(TENANT_A))))
        .body(Body::empty())
        .unwrap();
    let res = ctx.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_tenantless_token_still_reads_on_a_single_tenant_surface() {
    // The embedded surface marks every request with `SingleTenantSurface` (the same
    // layering `kasirmu-local-api` installs), and there absent means the one store.
    use crate::routes::tokens::SingleTenantSurface;
    use axum::middleware;
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    let app = router(state).layer(middleware::from_fn(
        |mut req: Request<Body>, next: middleware::Next| async move {
            req.extensions_mut().insert(SingleTenantSurface);
            next.run(req).await
        },
    ));
    let req = Request::builder()
        .uri("/api/v1/products")
        .header("authorization", format!("Bearer {}", token(None)))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "the embedded surface keeps working with its long-standing tenantless token"
    );
}

async fn get_sale(app: &axum::Router, tenant: &str, id: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(post(
            Some(tenant),
            None,
            &Value::Null,
            "GET",
            &format!("/api/v1/sales/{id}"),
        ))
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn transition(app: &axum::Router, tenant: &str, id: &str, status: &str) -> StatusCode {
    let res = app
        .clone()
        .oneshot(post(
            Some(tenant),
            None,
            &serde_json::json!({ "status": status }),
            "PATCH",
            &format!("/api/v1/sales/{id}/status"),
        ))
        .await
        .unwrap();
    res.status()
}

/// The WRITE arm, proven at the endpoint rather than by a field: after A books a
/// sale, `sales.tenant_id` on that row IS A's — not the `'default'` the old
/// code bound, and not the row of some other tenant that happens to share the
/// store.
#[tokio::test]
async fn a_sale_booked_by_a_scoped_token_is_stored_under_that_tenant() {
    let ctx = ctx();
    let (status, id) = sale(&ctx.app, TENANT_A, "write-1", "COFFEE", 350).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_ne!(id, "");

    let db = ctx.db.lock().await;
    let header: String = db
        .query_row("SELECT tenant_id FROM sales WHERE id = ?1", [&id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        header, TENANT_A,
        "the header carried the token's tenant, not a hardcoded one"
    );
    let wrong_lines: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = ?1 AND tenant_id <> ?2",
            [&id, TENANT_A],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        wrong_lines, 0,
        "every line row carried the same tenant as its header"
    );
}

/// The READ arm at its smallest: B holds a valid token for its OWN tenant and
/// asks for A's `sale_id`. The answer is `null`, the same answer an unknown id
/// gets, because a lease B does not hold is indistinguishable from a row that is
/// not there. A, holding the lease, gets the sale back.
#[tokio::test]
async fn a_sale_booked_by_one_tenant_is_not_readable_by_another() {
    let ctx = ctx();
    let (status, id) = sale(&ctx.app, TENANT_A, "read-1", "COFFEE", 350).await;
    assert_eq!(status, StatusCode::CREATED);

    let (a_status, a_body) = get_sale(&ctx.app, TENANT_A, &id).await;
    assert_eq!(a_status, StatusCode::OK);
    assert_eq!(a_body["status"], "pending", "A reads its own sale");

    let (b_status, b_body) = get_sale(&ctx.app, TENANT_B, &id).await;
    assert_eq!(
        b_status,
        StatusCode::OK,
        "the door answers, it does 404 a refusal"
    );
    assert_eq!(
        b_body,
        Value::Null,
        "B must not read a sale it does not hold the tenant for"
    );
}

/// The WRITE arm's other half. A tenant-free `PATCH` could flip ANY tenant's
/// row to any status, including the terminal ones; scoping it means a foreign
/// lease gets the same answer as a missing row, while the holder gets its
/// transition and the row keeps the version the CAS bumped.
#[tokio::test]
async fn a_sale_booked_by_one_tenant_cannot_be_transitioned_by_another() {
    let ctx = ctx();
    let (status, id) = sale(&ctx.app, TENANT_A, "trans-1", "COFFEE", 350).await;
    assert_eq!(status, StatusCode::CREATED);

    let refused = transition(&ctx.app, TENANT_B, &id, "active").await;
    assert_ne!(
        refused,
        StatusCode::OK,
        "B must not be able to act on A's sale"
    );

    let ok = transition(&ctx.app, TENANT_A, &id, "active").await;
    assert_eq!(ok, StatusCode::OK, "A acts on its own sale");

    let (a_status, a_body) = get_sale(&ctx.app, TENANT_A, &id).await;
    assert_eq!(a_status, StatusCode::OK);
    assert_eq!(
        a_body["status"], "active",
        "the row holds the transition, and only the holder's"
    );

    let again = transition(&ctx.app, TENANT_B, &id, "active").await;
    assert_ne!(
        again,
        StatusCode::OK,
        "and still cannot, after A acted on it"
    );
}

/// The cloud door infers the sale currency from the FIRST line and relies on the
/// cart to refuse a mixed basket. Nothing pinned that at the HTTP surface, so a
/// future "infer once, trust the rest" edit could book a sale whose lines are in
/// different currencies — the line totals would then be added as if they shared
/// one unit. Refusal is `400 VALIDATION`, and no sale id is returned.
#[tokio::test]
async fn a_mixed_currency_basket_is_refused_at_the_cloud_door() {
    let app_ctx = ctx();
    let body = serde_json::json!({
        "lines": [
            { "sku": "SKU-USD", "qty": 1, "unit_price": { "minor_units": 100, "currency": "USD" } },
            { "sku": "SKU-IDR", "qty": 1, "unit_price": { "minor_units": 200, "currency": "IDR" } }
        ]
    });

    let res = app_ctx
        .app
        .clone()
        .oneshot(post(
            Some("tenant-a"),
            Some("mixed-currency-key"),
            &body,
            "POST",
            "/api/v1/sales",
        ))
        .await
        .unwrap();
    // 422, not 400: the cart reports `CurrencyMismatch`, and this surface maps
    // that variant to UNPROCESSABLE_ENTITY (the 400 arm is `Validation`).
    assert_eq!(
        res.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "a mixed-currency basket must be refused, not booked"
    );
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert!(
        json.get("id").is_none(),
        "a refused sale must not return an id: got {json:?}"
    );
    // The refusal must be the CURRENCY rule, not a later product lookup: a
    // same-currency basket with the same unknown SKUs is refused 404/422 for a
    // different reason, so naming the unit is what makes this leg specific.
    let text = serde_json::to_string(&json)
        .unwrap_or_default()
        .to_lowercase();
    assert!(
        text.contains("currency"),
        "the refusal must name the currency mismatch: got {json:?}"
    );
}

/// F08 (round 109): a non-positive qty is REFUSED at the door. Before this
/// guard the value reached `CartLine::new`, whose `assert!(qty > 0)` panicked
/// INSIDE the handler -- measured, qty 0 panicked at the same assertion, now at foundation/src/cart.rs:115,
/// so a caller holding any valid token could turn one integer into a dropped
/// connection and a server-side panic. Refusal is the same 422 the empty-basket
/// and mixed-currency arms answer, and it must NOT create a sale.
#[tokio::test]
async fn a_non_positive_line_quantity_is_refused_at_the_cloud_door() {
    let ctx = ctx();
    for qty in [0_i64, -3] {
        let body = serde_json::json!({
            "lines": [ { "sku": "SKU-1", "qty": qty, "unit_price": { "minor_units": 100, "currency": "USD" } } ]
        });
        let res = ctx
            .app
            .clone()
            .oneshot(post(
                Some("org-a"),
                Some("qty-key"),
                &body,
                "POST",
                "/api/v1/sales",
            ))
            .await
            .expect("the door must ANSWER a non-positive qty, not drop the connection");
        assert_eq!(
            res.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "qty {qty} must be refused with 422"
        );
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let text = serde_json::to_string(&json).unwrap_or_default();
        assert!(
            text.contains("quantity must be positive"),
            "the refusal must name the rule, got {json:?}"
        );
        assert!(
            json.get("id").is_none(),
            "a refused sale must not return an id: got {json:?}"
        );
    }
}

/// F09 (round 110): the neighbour of the qty door — a NEGATIVE unit price is
/// refused with a named rule, not stored. Measured before this pin: the store's
/// negative-value rejection answers 400 "sale line total must be non-negative,
/// got -100". The foundation cart now refuses a negative line price at
/// construction, so the door answers 422 — the same validation vocabulary as
/// the empty-lines, qty, and blank-SKU arms — and must keep answering a
/// validation error (not 500 and not a created sale).
#[tokio::test]
async fn a_negative_unit_price_is_refused_at_the_cloud_door() {
    let ctx = ctx();
    let body = serde_json::json!({
        "lines": [ { "sku": "SKU-1", "qty": 1, "unit_price": { "minor_units": -100, "currency": "USD" } } ]
    });
    let res = ctx
        .app
        .clone()
        .oneshot(post(
            Some("org-a"),
            Some("neg-price-key"),
            &body,
            "POST",
            "/api/v1/sales",
        ))
        .await
        .expect("the door must answer a negative price, not drop the connection");
    assert_eq!(
        res.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "a negative unit price must be a 422 validation error"
    );
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("must be non-negative"),
        "the refusal must name the rule, got {text}"
    );
}

// ── Postgres arm of the same doors ───────────────────────────────────
//
// The pins above run the SQLite branch (`AppState::test` selects it).
// The Postgres branch is the cloud deployment's branch, and until now
// its success/replay/tenant arms were only asserted by reading the
// dispatch: a tenant dropped or swapped in the `state.pg` arm would
// have shipped green. These run the real doors against a throwaway
// database, mirroring the SQLite pins one-for-one.

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn pg_ctx(
    prefix: &str,
) -> Option<(
    axum::Router,
    deadpool_postgres::Pool,
    String,
    deadpool_postgres::Pool,
)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let pool = crate::pg::tests::throwaway_test_pool(&url, prefix).await;
    if pool.is_none() {
        eprintln!("PG sales-route test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    let (pool, db_name, admin_pool) = pool?;
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.pg = Some(pool.clone());
    Some((router(state), pool, db_name, admin_pool))
}

/// The PG write/read/transition doors scope to the token tenant, and
/// the idempotency slot replays only inside its own tenant: B reusing
/// A's key books B's own sale (never A's receipt), B cannot read or
/// transition A's sale, and A's replay returns the original id.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sale_doors_scope_to_the_token_tenant() {
    let Some((app, pool, db_name, admin_pool)) = pg_ctx("oz_pgsales_route").await else {
        return;
    };

    let (status, a_id) = sale(&app, TENANT_A, "pg-key-1", "COFFEE", 350).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(!a_id.is_empty());

    // Replay inside the owning tenant: 200, the original sale, no twin.
    let (replay_status, replay_id) = sale(&app, TENANT_A, "pg-key-1", "COFFEE", 350).await;
    assert_eq!(replay_status, StatusCode::OK, "a replay is not a create");
    assert_eq!(replay_id, a_id, "the replay returns the original sale");

    // The same key under another tenant is a different slot: B books
    // its own sale and never sees A's receipt.
    let (b_status, b_id) = sale(&app, TENANT_B, "pg-key-1", "COFFEE", 350).await;
    assert_eq!(b_status, StatusCode::CREATED);
    assert_ne!(b_id, a_id, "B's key must not resolve to A's sale");

    // Stored tenant is the token's, on the header row itself.
    {
        let client = pool.get().await.expect("client");
        let row = client
            .query_one("SELECT tenant_id FROM sales WHERE id = $1", &[&a_id])
            .await
            .expect("sale row");
        assert_eq!(row.get::<_, String>(0), TENANT_A);
        let count: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM sales WHERE tenant_id = $1",
                &[&TENANT_A],
            )
            .await
            .expect("count")
            .get(0);
        assert_eq!(count, 1, "the replay wrote no second sale for A");
    }

    let (a_status, a_body) = get_sale(&app, TENANT_A, &a_id).await;
    assert_eq!(a_status, StatusCode::OK);
    assert_eq!(a_body["id"], a_id, "A reads its own sale on the PG arm");

    let (b_read_status, b_body) = get_sale(&app, TENANT_B, &a_id).await;
    assert_eq!(b_read_status, StatusCode::OK);
    assert_eq!(
        b_body,
        Value::Null,
        "B must not read A's sale on the PG arm"
    );

    let refused = transition(&app, TENANT_B, &a_id, "active").await;
    assert_ne!(
        refused,
        StatusCode::OK,
        "B must not transition A's sale on the PG arm"
    );

    let ok = transition(&app, TENANT_A, &a_id, "active").await;
    assert_eq!(ok, StatusCode::OK, "A transitions its own sale");
    let (_, after) = get_sale(&app, TENANT_A, &a_id).await;
    assert_eq!(after["status"], "active");

    drop(app);
    drop(pool);
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// PG refusal arms at the door: an unguarded create still books (and
/// books again — no key, no replay), a transition the state machine
/// forbids is a 422 naming the rule, and an unknown id transitions to
/// the same 404 a foreign tenant gets.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sale_door_refusals_and_unguarded_create() {
    let Some((app, pool, db_name, admin_pool)) = pg_ctx("oz_pgsales_refuse").await else {
        return;
    };

    // Unguarded (no Idempotency-Key): each submit is its own sale.
    let mut ids = Vec::new();
    for _ in 0..2 {
        let res = app
            .clone()
            .oneshot(post(
                Some(TENANT_A),
                None,
                &basket("TEA", 200),
                "POST",
                "/api/v1/sales",
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        ids.push(json["id"].as_str().unwrap_or_default().to_string());
    }
    assert!(!ids[0].is_empty() && !ids[1].is_empty());
    assert_ne!(ids[0], ids[1], "no key means no replay suppression");

    // pending -> completed skips active: the DAG refuses, as 422.
    let skipped = transition(&app, TENANT_A, &ids[0], "completed").await;
    assert_eq!(
        skipped,
        StatusCode::UNPROCESSABLE_ENTITY,
        "pending cannot jump straight to completed"
    );
    let (_, body) = get_sale(&app, TENANT_A, &ids[0]).await;
    assert_eq!(
        body["status"], "pending",
        "a refused transition writes nothing"
    );

    // Unknown id: 404, indistinguishable from a foreign tenant's sale.
    let unknown = transition(&app, TENANT_A, "no-such-sale", "active").await;
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    let (get_status, get_body) = get_sale(&app, TENANT_A, "no-such-sale").await;
    assert_eq!(get_status, StatusCode::OK);
    assert_eq!(get_body, Value::Null);

    drop(app);
    drop(pool);
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

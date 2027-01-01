use super::*;
use axum::http::StatusCode;

// ── store_error_response ────────────────────────────────────

#[test]
fn validation_error_returns_400() {
    let err = CoreError::Validation {
        field: "sku",
        message: "must not be empty".into(),
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn conflict_error_returns_409() {
    let err = CoreError::Conflict {
        entity: "product",
        field: "sku",
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[test]
fn not_found_error_returns_404() {
    let err = CoreError::NotFound {
        entity: "product",
        id: "NOPE-001".into(),
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn internal_error_returns_500() {
    let err = CoreError::Internal("serialization failed".into());
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn db_error_returns_500_via_catchall() {
    let err = CoreError::Db(rusqlite::Error::InvalidParameterName("x".into()));
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn money_overflow_error_returns_500_via_catchall() {
    let err = CoreError::MoneyOverflow {
        left: 1_000_000,
        right: 500_000,
        currency: "USD".into(),
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

// -- CreateProductRequest deserialization --------------------

#[test]
fn create_product_request_minimal_fields() {
    let json = r#"{"sku":"SKU-1","name":"Widget","price":{"minor_units":199,"currency":"USD"}}"#;
    let req: CreateProductRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.sku, "SKU-1");
    assert_eq!(req.name, "Widget");
    assert_eq!(req.price.minor_units, 199);
    assert_eq!(req.price.currency, "USD".parse().unwrap());
    assert!(req.category_id.is_none());
    assert!(req.barcode.is_none());
    assert!(req.initial_stock.is_none());
}

#[test]
fn create_product_request_all_fields() {
    let json = r#"{"sku":"SKU-2","name":"Gadget","price":{"minor_units":499,"currency":"IDR"},"category_id":"cat-1","barcode":"5901234123457","initial_stock":10}"#;
    let req: CreateProductRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.sku, "SKU-2");
    assert_eq!(req.name, "Gadget");
    assert_eq!(req.price.minor_units, 499);
    assert_eq!(req.price.currency, "IDR".parse().unwrap());
    assert_eq!(req.category_id, Some("cat-1".into()));
    assert_eq!(req.barcode, Some("5901234123457".into()));
    assert_eq!(req.initial_stock, Some(10));
}

// -- O-H12: the response states its own bound -------------------------------

/// has_more and next_after must be in the JSON ALWAYS - including the
/// complete case - because a client cannot tell a bounded page from the whole
/// catalogue otherwise, and that ambiguity was the data bug the bound risked.
#[test]
fn list_products_response_always_states_whether_more_follow() {
    let complete = ListProductsResponse {
        products: Vec::new(),
        missing_hashes: Vec::new(),
        has_more: false,
        next_after: None,
    };
    let json = serde_json::to_value(&complete).expect("serialises");
    assert_eq!(
        json.get("has_more"),
        Some(&serde_json::json!(false)),
        "has_more must be present and false, not omitted: {json}"
    );
    assert!(
        json.get("next_after").is_some(),
        "next_after must be present (null on the last page): {json}"
    );
    assert!(
        json.get("missing_hashes").is_none(),
        "missing_hashes stays advisory and may be omitted: {json}"
    );

    let more = ListProductsResponse {
        products: Vec::new(),
        missing_hashes: Vec::new(),
        has_more: true,
        next_after: Some("SKU-100".into()),
    };
    let json = serde_json::to_value(&more).expect("serialises");
    assert_eq!(json["has_more"], serde_json::json!(true));
    assert_eq!(json["next_after"], serde_json::json!("SKU-100"));
}

/// The query parameters are optional and defaulted - an omitted query string
/// must still parse, or every existing client would start getting a 400.
#[test]
fn list_products_query_defaults_when_absent() {
    let q: ListProductsQuery =
        serde_json::from_value(serde_json::json!({})).expect("empty query parses");
    let qp: ListProductsQuery =
        serde_json::from_value(serde_json::json!({"limit": 5, "after": "SKU-9"}))
            .expect("populated query parses");
    assert_eq!(qp.limit, Some(5));
    assert_eq!(qp.after.as_deref(), Some("SKU-9"));
    assert!(q.limit.is_none(), "no limit -> the server default applies");
    assert!(q.after.is_none(), "no cursor -> the first page");
}

// ── PatchStockRequest deserialization ───────────────────────

#[test]
fn patch_stock_request_positive_delta() {
    let json = r#"{"delta":25}"#;
    let req: PatchStockRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.delta, 25);
}

#[test]
fn patch_stock_request_negative_delta() {
    let json = r#"{"delta":-10}"#;
    let req: PatchStockRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.delta, -10);
}

// ── PatchStockResponse serialization ────────────────────────

#[test]
fn patch_stock_response_serialization() {
    let resp = PatchStockResponse {
        sku: "DRINK-001".into(),
        previous_qty: 50,
        new_qty: 40,
    };
    let json = serde_json::to_string(&resp).unwrap();
    assert!(json.contains("\"sku\":\"DRINK-001\""));
    assert!(json.contains("\"previous_qty\":50"));
    assert!(json.contains("\"new_qty\":40"));
}

// ── MSL-39: the product gate reads the ledger, not the device clock ──

/// This router runs on the merchant's device (`kasirmu-local-api` mounts the
/// same `router_with_openapi` over the local SQLite DB) and carries no
/// `validate_clock_rollback` anywhere, so the wall clock here is the
/// merchant's to roll back. The product-creation gate must therefore resolve
/// the tier from the database's monotonic ledger time, exactly as the bridge
/// gates do.
///
/// The handler builds its tier with the same two calls this test drives
/// (`TenantSubscription::load` + `effective_tier_for_connection`), so pinning
/// the divergence here keeps the gate honest without a router harness.
#[test]
fn the_product_gate_resolves_the_tier_from_the_ledger() {
    use kasirmu_core::SubscriptionTier;
    use kasirmu_core::subscription::TenantSubscription;

    let conn = kasirmu_core::migrations::fresh_db();
    let ledger_now = chrono::Utc::now();
    let expiry = ledger_now - chrono::Duration::days(20);
    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at) VALUES (?1, ?2, ?3, ?4, 99, 99, '[]', 'BOOTSTRAP_FREE', '{}', '', '')",
        rusqlite::params!["t-ledger", "premium", "active", expiry.to_rfc3339()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES ('s1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![ledger_now.to_rfc3339()],
    )
    .unwrap();

    let sub = TenantSubscription::load(&conn, "t-ledger")
        .unwrap()
        .unwrap();
    assert!(
        sub.verify_signature().is_ok(),
        "the seeded sentinel verifies"
    );

    // Aligned clocks: inside Premium's grace, so the paid cap stands.
    assert_eq!(
        sub.effective_tier_for_connection(&conn),
        SubscriptionTier::Premium,
        "inside the grace window the paid tier stands"
    );

    // Roll the ledger past the grace window while the device clock stays put.
    let rolled = ledger_now + chrono::Duration::days(40);
    conn.execute(
        "UPDATE sales SET created_at = ?1, updated_at = ?1 WHERE id = 's1'",
        rusqlite::params![rolled.to_rfc3339()],
    )
    .unwrap();

    assert_eq!(
        sub.effective_tier_for_connection(&conn),
        SubscriptionTier::Free,
        "past grace the gate must fail closed to Free"
    );
    assert_eq!(
        sub.effective_tier(),
        SubscriptionTier::Premium,
        "the wall-clock reader still grants Premium — the divergence this gate must not use"
    );
}

/// A broken products table is a 500 — never an empty catalogue, a
/// null product, or a stock answer invented from nothing.
#[tokio::test]
async fn product_db_failure_is_500_not_empty() {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    {
        let db = state.db.lock().await;
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TABLE products")
            .unwrap();
    }
    let claims = || {
        Extension(ApiTokenClaims {
            sub: "test".into(),
            jti: "jti-1".into(),
            exp: 9_999_999_999,
            iat: 1_000_000_000,
            tenant_id: Some("tenant-a".into()),
            terminal_id: None,
            permissions: None,
        })
    };

    let resp = list_products(
        State(state.clone()),
        claims(),
        Query(ListProductsQuery::default()),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = get_product(State(state.clone()), claims(), Path("SKU-1".to_string())).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = patch_stock(
        State(state),
        HeaderMap::new(),
        claims(),
        Path("SKU-1".to_string()),
        Json(PatchStockRequest { delta: 1 }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

/// The store trims the SKU it stores, so the tenant stamp must address
/// the trimmed SKU: stamping `WHERE sku = <raw body sku>` matched zero
/// rows for a padded create, silently leaving the product in the
/// default tenant where snapshot scoping cannot see it.
#[tokio::test]
async fn create_product_padded_sku_still_stamps_the_tenant() {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    let claims = Extension(ApiTokenClaims {
        sub: "test".into(),
        jti: "jti-1".into(),
        exp: 9_999_999_999,
        iat: 1_000_000_000,
        tenant_id: Some("tenant-a".into()),
        terminal_id: None,
        permissions: None,
    });
    let resp = create_product(
        State(state.clone()),
        HeaderMap::new(),
        claims,
        Json(CreateProductRequest {
            sku: " PAD-1 ".into(),
            name: "Padded".into(),
            price: kasirmu_core::Money {
                minor_units: 100,
                currency: "USD".parse().unwrap(),
            },
            category_id: None,
            barcode: None,
            initial_stock: None,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let db = state.db.lock().await;
    let (sku, tenant): (String, String) = db
        .query_row("SELECT sku, tenant_id FROM products", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(sku, "PAD-1", "the stored SKU is the trimmed spelling");
    assert_eq!(tenant, "tenant-a", "the stamp landed on the stored row");
}

/// Multi-location refusal parity: a draw beyond the canonical default
/// location's row (but within the cross-location total) is refused by
/// the canonical writer as `InsufficientStockAtLocation`. That is a
/// client-correctable oversell — the same 422 the PG arm answers via
/// `PgError::Validation` — never a 500. Emptying the default row
/// exactly still succeeds and leaves the branch stock untouched.
#[tokio::test]
async fn patch_stock_beyond_default_location_is_422_not_500() {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    {
        let db = state.db.lock().await;
        let store = Store::new(&db);
        let product = store
            .create_product(
                "ML-1",
                "Multi",
                kasirmu_core::Money {
                    minor_units: 100,
                    currency: "USD".parse().unwrap(),
                },
                None,
                None,
                5,
                None,
            )
            .expect("create with 5 at the default location");
        db.execute(
            "INSERT INTO inventory_locations (id, name) VALUES ('loc-b', 'Branch')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) \
             VALUES (?1, 'loc-b', 45, '')",
            rusqlite::params![product.id],
        )
        .unwrap();
        db.execute(
            "UPDATE inventory SET qty = 50 WHERE product_id = ?1",
            rusqlite::params![product.id],
        )
        .unwrap();
    }
    let claims = || {
        Extension(ApiTokenClaims {
            sub: "test".into(),
            jti: "jti-1".into(),
            exp: 9_999_999_999,
            iat: 1_000_000_000,
            tenant_id: Some("tenant-a".into()),
            terminal_id: None,
            permissions: None,
        })
    };
    // Total is 50, but the default row holds only 5: -7 must refuse 422.
    let resp = patch_stock(
        State(state.clone()),
        HeaderMap::new(),
        claims(),
        Path("ML-1".to_string()),
        Json(PatchStockRequest { delta: -7 }),
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "oversell at the default location is a refusal, not a server fault"
    );
    // Exactly the default row: succeeds, branch stock remains.
    let resp = patch_stock(
        State(state.clone()),
        HeaderMap::new(),
        claims(),
        Path("ML-1".to_string()),
        Json(PatchStockRequest { delta: -5 }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let db = state.db.lock().await;
    let total: i64 = db
        .query_row("SELECT COALESCE(SUM(qty), 0) FROM stock_summary", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(total, 45, "only the default row was drawn");
}

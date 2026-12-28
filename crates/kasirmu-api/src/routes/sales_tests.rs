use super::*;
use axum::http::StatusCode;

// ── store_error_response ────────────────────────────────────

#[test]
fn validation_error_returns_400() {
    let err = CoreError::Validation {
        field: "lines",
        message: "must have at least one line".into(),
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn not_found_error_returns_404() {
    let err = CoreError::NotFound {
        entity: "sale",
        id: "nope-123".into(),
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn internal_error_returns_500_via_catchall() {
    let err = CoreError::Internal("db connection lost".into());
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn conflict_error_returns_500_via_catchall() {
    // sales.rs store_error_response has no explicit Conflict arm,
    // so it falls through to the catch-all → 500.
    let err = CoreError::Conflict {
        entity: "sale",
        field: "id",
    };
    let resp = store_error_response(err);
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

// ── CreateSaleRequest / CreateSaleLine deserialization ──────

#[test]
fn create_sale_request_single_line() {
    let json =
        r#"{"lines":[{"sku":"SKU-1","qty":2,"unit_price":{"minor_units":350,"currency":"USD"}}]}"#;
    let req: CreateSaleRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.lines.len(), 1);
    assert_eq!(req.lines[0].sku, "SKU-1");
    assert_eq!(req.lines[0].qty, 2);
    assert_eq!(req.lines[0].unit_price.minor_units, 350);
    assert_eq!(req.lines[0].unit_price.currency, "USD".parse().unwrap());
}

#[test]
fn create_sale_request_multi_line() {
    let json = r#"{"lines":[
        {"sku":"A","qty":2,"unit_price":{"minor_units":100,"currency":"USD"}},
        {"sku":"B","qty":1,"unit_price":{"minor_units":200,"currency":"USD"}}
    ]}"#;
    let req: CreateSaleRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.lines.len(), 2);
    assert_eq!(req.lines[0].sku, "A");
    assert_eq!(req.lines[0].qty, 2);
    assert_eq!(req.lines[1].sku, "B");
    assert_eq!(req.lines[1].qty, 1);
    assert_eq!(req.lines[1].unit_price.minor_units, 200);
}

#[test]
fn create_sale_request_empty_lines_deserializes() {
    let json = r#"{"lines":[]}"#;
    let req: CreateSaleRequest = serde_json::from_str(json).unwrap();
    assert!(req.lines.is_empty());
}

// ── UpdateSaleStatusRequest deserialization ─────────────────

#[test]
fn update_sale_status_request_active() {
    let json = r#"{"status":"active"}"#;
    let req: UpdateSaleStatusRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.status, SaleStatus::Active);
}

#[test]
fn update_sale_status_request_completed() {
    let json = r#"{"status":"completed"}"#;
    let req: UpdateSaleStatusRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.status, SaleStatus::Completed);
}

#[test]
fn update_sale_status_request_voided() {
    let json = r#"{"status":"voided"}"#;
    let req: UpdateSaleStatusRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.status, SaleStatus::Voided);
}

#[test]
fn update_sale_status_request_pending() {
    let json = r#"{"status":"pending"}"#;
    let req: UpdateSaleStatusRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.status, SaleStatus::Pending);
}

// ── SaleStatusResponse serialization ────────────────────────

#[test]
fn sale_status_response_serialization() {
    let resp = SaleStatusResponse {
        id: "sale-1".into(),
        status: SaleStatus::Active,
        updated_at: "2025-01-15T10:30:00Z".into(),
    };
    let json = serde_json::to_string(&resp).unwrap();
    assert!(json.contains("\"id\":\"sale-1\""));
    assert!(json.contains("\"status\":\"active\""));
    assert!(json.contains("\"updated_at\":\"2025-01-15T10:30:00Z\""));
}

/// A broken sales table is a 500 on create, read and status — never
/// a 201 for an unbooked sale, a null read, or a transition that did
/// not happen.
#[tokio::test]
async fn sale_db_failure_is_500_not_null() {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    {
        let db = state.db.lock().await;
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TABLE sales")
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

    let resp = create_sale(
        State(state.clone()),
        claims(),
        HeaderMap::new(),
        Json(CreateSaleRequest {
            lines: vec![CreateSaleLine {
                sku: "SKU-1".into(),
                qty: 1,
                unit_price: Money {
                    minor_units: 100,
                    currency: "USD".parse().unwrap(),
                },
            }],
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = get_sale(State(state.clone()), claims(), Path("sale-1".to_string())).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = update_sale_status(
        State(state),
        claims(),
        Path("sale-1".to_string()),
        Json(UpdateSaleStatusRequest {
            status: SaleStatus::Active,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

/// A blank line SKU must be a 422, never a panic: `Sku::new` asserts
/// non-empty after trimming, so one untrusted blank string used to
/// drop the connection inside the handler (the qty<=0 class beside
/// it). Every line is judged, and no sale is booked.
#[tokio::test]
async fn create_sale_blank_line_sku_is_422_not_a_panic() {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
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
    let line = |sku: &str| CreateSaleLine {
        sku: sku.into(),
        qty: 1,
        unit_price: Money {
            minor_units: 100,
            currency: "USD".parse().unwrap(),
        },
    };
    for lines in [
        vec![line("")],
        vec![line("   ")],
        vec![line("\t\n")],
        vec![line("SKU-1"), line(" ")],
    ] {
        let resp = create_sale(
            State(state.clone()),
            claims(),
            HeaderMap::new(),
            Json(CreateSaleRequest { lines }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    let db = state.db.lock().await;
    let sales: i64 = db
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sales, 0, "a refused blank-SKU sale books nothing");
}

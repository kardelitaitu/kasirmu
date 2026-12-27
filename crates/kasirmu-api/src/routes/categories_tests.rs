use super::*;
use axum::http::StatusCode;

// ── store_error_response ────────────────────────────────────

/// categories.rs mirrors the granular CoreError→status mapping used by the
/// sibling handlers (products.rs, sales.rs, users.rs): validation → 400,
/// conflict → 409, not-found → 404, everything else → 500.
#[test]
fn store_error_response_maps_validation_to_400() {
    let resp = store_error_response(CoreError::Validation {
        field: "name",
        message: "required".into(),
    });
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn store_error_response_maps_conflict_to_409() {
    let resp = store_error_response(CoreError::Conflict {
        entity: "category",
        field: "name",
    });
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[test]
fn store_error_response_maps_not_found_to_404() {
    let resp = store_error_response(CoreError::NotFound {
        entity: "category",
        id: "nope".into(),
    });
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn store_error_response_maps_unknown_to_500() {
    for err in [
        CoreError::Internal("db fail".into()),
        CoreError::Db(rusqlite::Error::InvalidParameterName("x".into())),
        CoreError::MoneyOverflow {
            left: 1,
            right: 1,
            currency: "USD".into(),
        },
        CoreError::CurrencyMismatch("USD".into(), "EUR".into()),
    ] {
        assert_eq!(
            store_error_response(err).status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "unmapped CoreError variants should still return 500"
        );
    }
}

/// Route level: with PG configured but unreachable, the handler must
/// answer a retryable 500 — never 200 with an empty list, which the
/// POS would render as a shop with no categories.
#[tokio::test]
async fn list_categories_route_pg_storage_failure_is_500_not_empty() {
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let pool = deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build");
    let mut state = crate::AppState::test(kasirmu_core::migrations::fresh_db());
    state.pg = Some(pool);
    let resp = list_categories(State(state)).await;
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a dead PG pool is not an empty category catalogue"
    );
}

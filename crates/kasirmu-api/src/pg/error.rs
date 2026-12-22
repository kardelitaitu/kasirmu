//! The Postgres REST data layer's error type.
//!
//! Every `pg` function returns this, and the route handlers match on it to
//! choose an HTTP status (`Conflict` → 409, `NotFound` → 404, `Validation` →
//! 400, `Db` → 500). It is module-wide rather than a settings concept, which
//! is why it lives here rather than inside any one domain submodule:
//! [`super::helpers`] and all five domain modules name it.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};

/// Error from the Postgres REST data layer, mapped to HTTP statuses the same
/// way the SQLite `Store` errors were.
#[derive(Debug)]
pub enum PgError {
    /// Unique-constraint violation → 409.
    Conflict,
    /// Missing row → 404.
    NotFound,
    /// Input validation failed → 400.
    Validation(String),
    /// Backend / connection failure → 500.
    Db(String),
}

impl std::fmt::Display for PgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PgError::Conflict => write!(f, "resource already exists"),
            PgError::NotFound => write!(f, "not found"),
            PgError::Validation(m) => write!(f, "{m}"),
            PgError::Db(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PgError {}

/// Render a backend error with the parts of it that identify the failure.
///
/// `tokio_postgres::Error`'s `Display` is the literal string `db error` for
/// every server-side refusal — the same text for a missing table, a permission
/// denial and a constraint violation. That is how a red RLS test read
/// `Db("db error")` while the server was saying `permission denied for table
/// product_recipes` (round 70). The rich form lives on `as_db_error()`, so this
/// folds the SQLSTATE, message, detail and constraint into one line.
///
/// The result never reaches an HTTP client: [`PgError::Db`] is rendered as a
/// fixed `internal error` body, and this string goes only to `tracing::error!`.
pub fn db_detail(error: &(dyn std::error::Error + 'static)) -> String {
    let Some(pg) = error.downcast_ref::<tokio_postgres::Error>() else {
        return error.to_string();
    };
    let Some(db) = pg.as_db_error() else {
        return error.to_string();
    };
    let mut rendered = format!("{} {:?}: {}", db.code().code(), db.severity(), db.message());
    if let Some(detail) = db.detail() {
        rendered.push_str("; detail: ");
        rendered.push_str(detail);
    }
    if let Some(constraint) = db.constraint() {
        rendered.push_str("; constraint: ");
        rendered.push_str(constraint);
    }
    rendered
}

impl PgError {
    /// Convert into an axum [`Response`] with the matching status code.
    pub fn into_response(self) -> Response {
        match self {
            PgError::Conflict => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "resource already exists"})),
            )
                .into_response(),
            PgError::NotFound => (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "not found"})),
            )
                .into_response(),
            PgError::Validation(message) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": message})),
            )
                .into_response(),
            PgError::Db(e) => {
                tracing::error!("postgres REST data layer error: {e}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error": "internal error"})),
                )
                    .into_response()
            }
        }
    }
}

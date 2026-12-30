/*
findings: 0 unsafe blocks. 2 production panic-on-invariant calls in tokens.rs — both "HMAC accepts any key length" with fixed-size key input (documented-invariant, same pattern as kasirmu-crypto). Doc-comment example in lib.rs also uses a panic-on-invariant call in a //! block (not production code). Security headers, CORS fail-closed, production-secret validation (API-1). Clean server scaffold.
next: none | perf: N/A
*/

//! kasir.mu OpenAPI REST server.
//!
//! Starts an axum HTTP server on `OZ_API_PORT` (default 3099) with JWT
//! authentication on protected routes. The server runs alongside the
//! Tauri front-end so third-party scripts, kitchen displays, and
//! inventory scanners can query the POS data.
//!
//! # Quick start
//! ```no_run
//! # use kasirmu_api::serve;
//! // In apps/desktop-tauri/src/main.rs or a background task:
//! let rt = tokio::runtime::Runtime::new().unwrap();
//! rt.block_on(serve()).expect("API server failed to start");
//! ```
//!
//! Then generate a token:
//!
//! ```bash
//! curl -X POST http://localhost:3099/api/v1/tokens \
//!   -H "Content-Type: application/json" \
//!   -d '{"label": "my-script"}'
//! ```
//!
//! Use the token on protected routes:
//!
//! ```bash
//! curl http://localhost:3099/api/v1/products \
//!   -H "Authorization: Bearer <token>"
//! ```

// The shared OpenAPI document (`spec.rs`) is one deeply-nested `json!`
// literal — same requirement as `apps/cloud-server` (main.rs).
#![deny(unsafe_code)]
#![recursion_limit = "512"]
// `rustdoc::private_intra_doc_links` is allowed crate-wide here, and ONLY
// that lint. Several public items in this crate document their behaviour by
// naming the private helper that enforces it — which is more useful to a
// reader than a prose restatement, and is the reason rustdoc has a lint for
// it rather than an error. `rustdoc::broken_intra_doc_links` is deliberately
// NOT allowed, so a link to an item that does not exist still fails the
// build. Precedent: `kasirmu-crypto/src/lib.rs`, `platform/core/src/lib.rs`.
#![allow(rustdoc::private_intra_doc_links)]

/// JWT auth middleware and token generation.
pub mod api_audit;
pub mod api_key_auth;
pub mod auth;
/// Network-door limits (body/timeout/concurrency/header/connection
/// ceilings, admin-before-body gate) shared by every mount.
pub mod door;
/// Per-peer LAN rate limiting (ADR-88 D6): pre-auth and
/// auth-failure token buckets keyed on the socket peer.
pub mod lan_rate_limit;
/// Per-request LAN tier gate (ADR-88 D10): paid read, Pro+ write.
pub mod lan_tier;
/// Mount surface declaration (ADR-88 D4).
pub mod mount;
/// Postgres data layer for the REST handlers (Phase 1.2).
pub mod pg;
/// Read-tier presets, READ_KEY_MAP, and read-gate middleware (0047 F2–F3).
pub mod read_tiers;
/// Server-side token revocation (M3): the record, the store it lives in, and
/// the check the bearer-token step makes on every authenticated request.
pub mod revocation;
/// Axum route handlers (health, tokens, products, categories, sales).
pub mod routes;
/// Shared OpenAPI 3.1 document (`x-oz-scope`-tagged) served by the cloud
/// server and the desktop local API.
pub mod spec;

use std::sync::Arc;

use axum::{
    Json, Router,
    http::HeaderValue,
    middleware,
    routing::{get, patch, post, put},
};
use rusqlite::Connection;
use tokio::sync::Mutex;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_PRODUCTION_ENV: &str = "OZ_PRODUCTION";
const OZ_IMAGE_DIR_ENV: &str = "OZ_IMAGE_DIR";
const OZ_CORS_ORIGINS_ENV: &str = "OZ_CORS_ORIGINS";
const OZ_DB_PATH_ENV: &str = "OZ_DB_PATH";
const OZ_ADMIN_KEY_ENV: &str = "OZ_ADMIN_KEY";
const OZ_API_SECRET_ENV: &str = "OZ_API_SECRET";
const OZ_API_PORT_ENV: &str = "OZ_API_PORT";
const OZ_API_BIND_ENV: &str = "OZ_API_BIND";

/// Shared application state passed to all axum handlers.
///
/// Wraps the SQLite connection in `Arc<Mutex<>>` so axum can cheaply
/// clone it for the [`State`](axum::extract::State) extractor while
/// ensuring only one handler writes to the database at a time.
#[derive(Clone)]
pub struct AppState {
    /// Shared SQLite connection (mutex-guarded for axum handler safety).
    pub db: Arc<Mutex<Connection>>,

    /// Optional Postgres pool (Phase 1.2). When set, backend-aware REST
    /// handlers read/write Postgres; when `None` (dev, tests, SQLite branch)
    /// they keep using the SQLite connection. Only the cloud server sets it.
    pub pg: Option<deadpool_postgres::Pool>,

    /// Admin key that gates `POST /api/v1/tokens` (ADR sync-auth-hardening
    /// P2). `None` = dev mode, the token endpoint stays open.
    pub admin_key: Option<String>,

    /// JWT signing secret for token generation.
    /// Falls back to a dev default when empty.
    pub api_secret: String,

    /// Whether `POST /api/v1/tokens` accepts the terminal
    /// client-credentials path (`client_id` + `client_secret` against
    /// `sync_terminals`). Cloud: true. The desktop local API sets it
    /// false — device credentials are provisioned for the cloud fleet,
    /// and a secret that ever lands in the served DB (restore, scripted
    /// registration) must not silently become a local-API credential
    /// the operator never minted (review MED-5).
    pub allow_terminal_credentials: bool,

    /// Which surface this mount serves (ADR-88 D4): the embedder
    /// declares it once, here, and every mount-dependent behaviour
    /// — tenancy, credential set, legacy write rights,
    /// `SCOPE_LOCAL` registration, admin-router presence — matches
    /// on it exhaustively. Replaces the `multi_tenant` boolean,
    /// whose conflated meanings had no honest value for LAN.
    pub surface: mount::MountSurface,

    /// Database path (default: `kasir.db`).
    pub db_path: String,

    /// HTTP listen port (default: `3099`).
    pub port: u16,

    /// CORS allowlist (origins that may call this API). An empty list
    /// denies every cross-origin request (fail closed); `"*"` allows any
    /// origin (explicit dev opt-in). Defaults to the documented allowlist
    /// in `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md` §11; overridable via `OZ_CORS_ORIGINS`.
    pub cors_origins: Vec<String>,

    /// Directory where content-addressed product images are stored
    /// (spec 0046b §3.4). Resolved from `OZ_IMAGE_DIR` (default
    /// `/data/images` in prod, `./data/images` in dev). Created on startup.
    pub image_dir: std::path::PathBuf,
}

/// Whether an `OZ_PRODUCTION` value means production.
///
/// ONE parser for every consumer. The three call sites used to carry
/// their own literal sets and they disagreed: the boot secret gate and
/// the image-dir default accepted `TRUE`/`ON` but not `yes`, while the
/// HSTS header accepted `yes` but not `TRUE`/`ON` — so
/// `OZ_PRODUCTION=yes` served HSTS over a dev-secret fallback, and
/// `OZ_PRODUCTION=TRUE` demanded production secrets but sent no HSTS.
/// The accepted set is the union, case-insensitively: widening only ever
/// fails closed (more secret demands, more HSTS, the production image
/// volume), never open.
pub fn is_production_value(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

/// Whether this process runs in production (`OZ_PRODUCTION`).
fn production_from_env() -> bool {
    is_production_value(std::env::var(OZ_PRODUCTION_ENV).ok().as_deref())
}

/// Resolve the image storage directory from an `OZ_IMAGE_DIR` value.
///
/// An explicit non-blank value wins verbatim; otherwise production gets
/// `/data/images` (the Northflank persistent volume mount) and dev gets
/// `./data/images`. Pure so the resolution is testable without mutating
/// process env (which races parallel tests).
pub fn resolve_image_dir(env: Option<String>, production: bool) -> std::path::PathBuf {
    match env {
        Some(v) if !v.trim().is_empty() => std::path::PathBuf::from(v),
        _ if production => std::path::PathBuf::from("/data/images"),
        _ => std::path::PathBuf::from("./data/images"),
    }
}

/// Resolve the image storage directory from `OZ_IMAGE_DIR` /
/// `OZ_PRODUCTION` (see [`resolve_image_dir`]).
pub fn image_dir_from_env() -> std::path::PathBuf {
    resolve_image_dir(std::env::var(OZ_IMAGE_DIR_ENV).ok(), production_from_env())
}

/// Default CORS allowlist — the documented origins in
/// `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md`
/// §11: the website (global + Indonesia), the website dev server, and the
/// Tauri POS app. The Tauri webview origin differs per platform: `tauri://`
/// on macOS/Linux, `http://tauri.localhost` on Windows (WebView2) — both are
/// listed so the unified cloud server's `/api/health` answers the activation
/// screen's direct webview fetch on every OS.
pub const DEFAULT_CORS_ORIGINS: [&str; 4] = [
    "https://kasir.mu",
    "http://localhost:4321",
    "tauri://localhost",
    "http://tauri.localhost",
];

/// Parse `OZ_CORS_ORIGINS` (comma-separated) into an origin list.
///
/// - unset / absent → the documented [`DEFAULT_CORS_ORIGINS`] allowlist
/// - `"*"` → allow-all (explicit opt-in for local dev with arbitrary ports)
/// - blank → empty list (deny every cross-origin request — fail closed)
/// - otherwise → trimmed, de-duplicated non-empty entries
pub fn parse_cors_origins(env: Option<String>) -> Vec<String> {
    let mut origins: Vec<String> = match env {
        Some(v) if v.trim() == "*" => vec!["*".to_string()],
        Some(v) => v
            .split(',')
            .map(|o| o.trim().to_string())
            .filter(|o| !o.is_empty())
            .collect(),
        None => DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
    };
    // Full dedup preserving first-seen order — `Vec::dedup` only
    // collapses ADJACENT runs, so "a,b,a" used to keep both `a`s
    // despite the doc promising a de-duplicated list.
    let mut seen = std::collections::HashSet::new();
    origins.retain(|o| seen.insert(o.clone()));
    origins
}

/// Build the CORS layer from an origin allowlist.
///
/// `"*"` → any origin (explicit dev opt-in); otherwise only listed origins
/// are echoed back; an empty list denies every cross-origin request.
pub fn build_cors(origins: &[String]) -> CorsLayer {
    let cors = CorsLayer::new().allow_methods(Any).allow_headers(Any);
    if origins.iter().any(|o| o == "*") {
        return cors.allow_origin(Any);
    }
    let values: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|o| o.parse::<HeaderValue>().ok())
        .collect();
    cors.allow_origin(AllowOrigin::list(values))
}

/// Resolve the CORS origins from `OZ_CORS_ORIGINS` (see [`parse_cors_origins`]).
/// Convenience for `serve()` and the cloud server's router.
pub fn cors_origins_from_env() -> Vec<String> {
    parse_cors_origins(std::env::var(OZ_CORS_ORIGINS_ENV).ok())
}

/// The `Strict-Transport-Security` value — only in production (browsers
/// ignore HSTS over plain HTTP, but keeping it out of dev avoids surprises
/// with local HTTP servers). Pure so tests need no env mutation.
pub fn security_header_value(production: bool) -> Option<&'static str> {
    production.then_some("max-age=31536000")
}

/// Security headers applied to every response
/// (`docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md` §11):
/// `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`,
/// `Content-Security-Policy: default-src 'self'`, and — when
/// `OZ_PRODUCTION=1` — `Strict-Transport-Security: max-age=31536000`.
pub async fn security_headers_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut response = next.run(request).await;
    insert_security_headers(response.headers_mut(), production_from_env());
    response
}

/// Insert the security headers into a response header map. Split from
/// [`security_headers_middleware`] so the production arm (HSTS) is
/// testable without mutating process env, which races parallel tests.
fn insert_security_headers(headers: &mut axum::http::HeaderMap, production: bool) {
    headers.insert(
        "X-Content-Type-Options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
    headers.insert(
        "Content-Security-Policy",
        HeaderValue::from_static("default-src 'self'"),
    );
    if let Some(v) = security_header_value(production) {
        headers.insert("Strict-Transport-Security", HeaderValue::from_static(v));
    }
}

impl AppState {
    /// Create an AppState suitable for tests with an in-memory database.
    /// Uses sensible defaults for all non-db fields.
    #[cfg(test)]
    pub fn test(conn: rusqlite::Connection) -> Self {
        Self {
            db: Arc::new(Mutex::new(conn)),
            pg: None,
            admin_key: None,
            api_secret: String::default(),
            allow_terminal_credentials: true,
            // Loopback-equivalent fixture: legacy tokens keep full write,
            // matching the local API mount the existing tests exercise.
            surface: mount::MountSurface::Loopback,
            db_path: ":memory:".into(),
            port: 3099,
            cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
            image_dir: std::path::PathBuf::from("./data/images"),
        }
    }
}

/// Build the API router with all routes and middleware.
///
/// Public routes (no auth):
/// - `GET /api/v1/health`
///
/// Token management (gated by `OZ_ADMIN_KEY` when configured — ADR
/// sync-auth-hardening P2; open in dev mode):
/// - `POST /api/v1/tokens`
///
/// Revocation (M3, same admin-key gate):
/// - `POST /api/v1/tokens/revoke` — deny one token id
/// - `POST /api/v1/tokens/revoke-all` — revoke every token minted so far
/// - `POST /api/v1/terminals/{terminal_id}/revoke` — revoke one device
///
/// Protected routes (JWT required):
/// - `GET /api/v1/products`
/// - `GET /api/v1/products/:sku`
/// - `GET /api/v1/categories`
/// - `POST /api/v1/memos/sync` / `GET /api/v1/memos/active`
pub fn router(state: AppState) -> Router {
    router_with_openapi(state, None, None)
}

/// Optional mount configuration for [`router_with_options`]: the
/// pre-built OpenAPI document, the write-audit sink, and named API
/// key auth (ADR-87 D4). `api_keys: None` is a JWT-only mount —
/// cloud and standalone — where `kasir_` bearers refuse as
/// `invalid_token`; the desktop local API passes a verifier bound
/// to the store it serves.
#[derive(Default)]
pub struct RouterOptions {
    /// Pre-built OpenAPI document served at `GET /api/openapi.json`.
    pub openapi_json: Option<serde_json::Value>,
    /// Write-audit sink (desktop local API; see [`api_audit`]).
    pub audit: Option<std::sync::Arc<dyn api_audit::AuditSink>>,
    /// Named API key auth for this mount, when it accepts keys.
    pub api_keys: Option<api_key_auth::ApiKeyAuth>,
    /// Host allowlist for this mount (ADR-88 D5). `None` keeps the
    /// embedder's own guard (loopback, cloud); on the LAN surface
    /// `None` means an EMPTY allowlist — every Host refused —
    /// because a network mount must never guess which names it
    /// answers to. The LAN embedder passes
    /// [`mount::lan_host_allowlist`].
    pub host_allowlist: Option<Vec<String>>,
    /// LAN tier provider (ADR-88 D10), consulted per request on
    /// the LAN surface. `None` on LAN fails closed (every request
    /// refuses `lan_tier_required`); ignored on other surfaces.
    pub lan_tier: Option<std::sync::Arc<dyn lan_tier::LanTierProvider>>,
    /// Shared LAN rate limiter (ADR-88 D6). The LAN embedder
    /// passes its own so its lifecycle can flush aggregated
    /// auth-failure summaries on a timer (D7) instead of waiting
    /// for the next request; `None` builds a private limiter.
    pub lan_rate_limiter: Option<std::sync::Arc<lan_rate_limit::LanRateLimiter>>,
}

/// [`router`] with an optional pre-built OpenAPI document served
/// publicly at `GET /api/openapi.json`, and an optional write-audit
/// sink (desktop local API; see [`api_audit`]).
///
/// The document is a value (not a builder closure) because the desktop
/// local API computes it once at bind time — it needs the actual bound
/// port for `servers[0].url`. Registering it here rather than at the
/// call site keeps the route INSIDE the CORS / security-headers / trace
/// layer scope that wraps every other route (review MED-4: a route
/// appended to the returned `Router<()>` escapes all three).
pub fn router_with_openapi(
    state: AppState,
    openapi_json: Option<serde_json::Value>,
    audit: Option<std::sync::Arc<dyn api_audit::AuditSink>>,
) -> Router {
    router_with_options(
        state,
        RouterOptions {
            openapi_json,
            audit,
            api_keys: None,
            host_allowlist: None,
            lan_tier: None,
            lan_rate_limiter: None,
        },
    )
}

/// [`router_with_openapi`] with the full [`RouterOptions`], including
/// named API key auth (ADR-87 D4, sub-slice 4B). The protected
/// surface's auth layer is the combined door
/// ([`api_key_auth::combined_auth_middleware`]): `kasir_` bearers go
/// to the mount's key verifier, everything else delegates to the JWT
/// middleware unchanged.
pub fn router_with_options(state: AppState, options: RouterOptions) -> Router {
    let RouterOptions {
        openapi_json,
        audit,
        api_keys,
        host_allowlist,
        lan_tier,
        lan_rate_limiter,
    } = options;
    let cors = build_cors(&state.cors_origins);
    let surface = state.surface;
    // Slim middleware state: one Arc clone per protected request instead
    // of a full AppState clone (the original moves into `.with_state`
    // at the end).
    let auth_state = auth::AuthState {
        secret: Arc::new(state.api_secret.clone()),
    };
    // M3: tell the revocation module WHERE this mount persists its record, so a
    // revoke through this process lands once and the very next authenticated
    // request in this process already sees it (no snapshot TTL wait).
    revocation::install_backend(&state.api_secret, revocation::state_backend(&state));
    let (public, lan_openapi) = public_router(surface, openapi_json);
    let admin = admin_router(surface, state.admin_key.clone());
    let protected = protected_routes(surface, lan_openapi);
    let protected = protected_layers(
        protected,
        surface,
        lan_tier,
        audit,
        auth_state,
        api_keys,
        lan_rate_limiter,
    );
    finish_app(
        public,
        admin,
        protected,
        surface,
        host_allowlist,
        state,
        cors,
    )
}

fn public_router(
    surface: mount::MountSurface,
    openapi_json: Option<serde_json::Value>,
) -> (Router<AppState>, Option<serde_json::Value>) {
    // Truly public: health, and the mint (which authenticates from its
    // body — admin key OR terminal client-credentials — so it cannot be
    // gated before extraction; the cloud mount rate-limits it per IP).
    // On LAN neither exists (ADR-88 D5): no public health route, no
    // mint surface, and the spec moves behind key auth below.
    let public = if surface.registers_public_surface() {
        Router::new()
            .route("/api/v1/health", get(routes::health::health))
            .route("/api/v1/tokens", post(routes::tokens::create_token_handler))
    } else {
        Router::new()
    };
    // The OpenAPI document is public only where the public surface
    // exists; on LAN it is registered on the protected surface
    // (key-gated, ADR-88 D5) further down.
    let (public, lan_openapi) = match (surface.registers_public_surface(), openapi_json) {
        (true, Some(spec)) => (
            public.route(
                "/api/openapi.json",
                get(move || {
                    let spec = spec.clone();
                    async move { Json(spec) }
                }),
            ),
            None,
        ),
        (false, spec) => (public, spec),
        (true, None) => (public, None),
    };
    (public, lan_openapi)
}

fn admin_router(surface: mount::MountSurface, admin_key: Option<String>) -> Router<AppState> {
    // Admin-only routes sit behind the admin middleware so the credential
    // is checked BEFORE any body extractor runs. The handlers keep their
    // own check as defence in depth; before this split that in-handler
    // check was the only one, and axum extracted (buffered + parsed) the
    // JSON body of an unauthenticated request first.
    // Admin sub-router: absent by construction on LAN (ADR-88 D5),
    // so the admin-key dev-open trap is unreachable there.
    if surface.registers_admin_router() {
        Router::new()
            .route(
                "/api/v1/terminals",
                post(routes::terminals::register_terminal_handler),
            )
            .route(
                "/api/v1/terminals/{terminal_id}/revoke",
                post(routes::terminals::revoke_terminal_handler),
            )
            .route(
                "/api/v1/tokens/revoke",
                post(routes::tokens::revoke_token_handler),
            )
            .route(
                "/api/v1/tokens/revoke-all",
                post(routes::tokens::revoke_all_tokens_handler),
            )
            .route(
                "/api/v1/tenants/{tenant_id}/plan",
                put(routes::plans::set_tenant_plan_handler),
            )
            .route(
                "/api/v1/settings",
                get(routes::settings::get_settings_handler)
                    .put(routes::settings::put_settings_handler),
            )
            .layer(middleware::from_fn_with_state(
                (surface, admin_key),
                door::require_admin_middleware,
            ))
    } else {
        Router::new()
    }
}

fn protected_routes(
    surface: mount::MountSurface,
    lan_openapi: Option<serde_json::Value>,
) -> Router<AppState> {
    let protected = Router::new()
        .route(
            "/api/v1/products",
            get(routes::products::list_products).post(routes::products::create_product),
        )
        .route("/api/v1/products/{sku}", get(routes::products::get_product))
        .route(
            "/api/v1/products/{sku}/stock",
            patch(routes::products::patch_stock),
        )
        .route(
            "/api/v1/categories",
            get(routes::categories::list_categories),
        )
        .route(
            "/api/v1/tax-rates",
            post(routes::tax_rates::create_tax_rate),
        )
        .route(
            "/api/v1/exchange-rates",
            get(routes::exchange_rates::list_rates).post(routes::exchange_rates::create_rate),
        )
        .route(
            "/api/v1/exchange-rates/latest",
            get(routes::exchange_rates::list_latest_rates),
        )
        .route(
            "/api/v1/exchange-rates/latest/{from}/{to}",
            get(routes::exchange_rates::latest_rate),
        )
        .route(
            "/api/v1/exchange-rates/{id}",
            axum::routing::delete(routes::exchange_rates::delete_rate),
        )
        .route(
            "/api/v1/tenants/me/plan",
            get(routes::plans::get_my_plan_handler),
        )
        .route("/api/v1/users", post(routes::users::create_user))
        .route(
            "/api/v1/memos/sync",
            post(routes::memos::sync_memos_handler),
        )
        .route(
            "/api/v1/memos/active",
            get(routes::memos::list_active_memos_handler),
        )
        .route(
            "/api/v1/memos/{memo_id}/ack",
            post(routes::memos::ack_memo_handler),
        )
        .route(
            "/api/v1/sales",
            get(routes::sales::list_sales).post(routes::sales::create_sale),
        )
        .route("/api/v1/refunds", get(routes::refunds::list_refunds))
        .route(
            "/api/v1/inventory/stock",
            get(routes::inventory::stock_snapshot),
        )
        .route("/api/v1/sales/{id}", get(routes::sales::get_sale))
        .route(
            "/api/v1/sales/{id}/status",
            patch(routes::sales::update_sale_status),
        )
        .route(
            "/api/v1/images",
            put(routes::images::put_image).post(routes::images::put_image_batch),
        )
        // ADR-87 D8 alias: the desktop image-push client posts batches
        // to `images:batch`; same handler, same classification.
        .route(
            "/api/v1/images:batch",
            post(routes::images::put_image_batch),
        )
        .route("/api/v1/images:pack", get(routes::images::get_image_pack))
        .route(
            "/api/v1/images:missing",
            get(routes::images::get_image_missing),
        )
        .route("/api/v1/images/{hash16}", get(routes::images::get_image))
        .route(
            "/api/v1/topology/plan",
            post(routes::topology::topology_plan_handler),
        )
        .route(
            "/api/v1/topology/publish",
            post(routes::topology::topology_publish_handler),
        )
        .route(
            "/api/v1/topology/revisions/pull",
            get(routes::topology::topology_pull_handler),
        );
    add_local_and_lan_routes(protected, surface, lan_openapi)
}

fn add_local_and_lan_routes(
    protected: Router<AppState>,
    surface: mount::MountSurface,
    lan_openapi: Option<serde_json::Value>,
) -> Router<AppState> {
    // SCOPE_LOCAL (ADR-87 D3): local-only operations register ONLY
    // on a single-tenant surface (loopback and LAN, ADR-88 D4).
    // The discriminator is the mount's own declaration, read once
    // here at router construction — `surface` is set by the
    // embedder and no request input (header, claim, extension)
    // can reach this branch, so a cloud request cannot spoof its
    // way onto the route: on the cloud surface the route does not
    // exist and answers 404 like any unknown path. The daily
    // summary needs this because its report queries carry no
    // tenant predicate (see routes::reports).
    let protected = if surface.registers_scope_local() {
        protected.route("/api/v1/reports/daily", get(routes::reports::daily_summary))
    } else {
        protected
    };
    // LAN spec, key-gated (ADR-88 D5): the route inventory is
    // reconnaissance material on a network surface, so the
    // document sits on the protected surface where the keys-only
    // auth door and the scope gate (unmapped GET: any valid key)
    // decide. Absent entirely when the embedder supplied none.
    match lan_openapi {
        Some(spec) => protected.route(
            "/api/openapi.json",
            get(move || {
                let spec = spec.clone();
                async move { Json(spec) }
            }),
        ),
        None => protected,
    }
}

fn protected_layers(
    protected: Router<AppState>,
    surface: mount::MountSurface,
    lan_tier: Option<std::sync::Arc<dyn lan_tier::LanTierProvider>>,
    audit: Option<std::sync::Arc<dyn api_audit::AuditSink>>,
    auth_state: auth::AuthState,
    api_keys: Option<api_key_auth::ApiKeyAuth>,
    lan_rate_limiter: Option<std::sync::Arc<lan_rate_limit::LanRateLimiter>>,
) -> Router<AppState> {
    let protected = protected
        // Read-tier gate runs INSIDE auth (auth inserts claims first, then
        // this gates GETs against them) — spec 0047 F3.
        // Tenant-claim guard: a token with NO tenant is refused instead of being
        // silently promoted to `"default"`, unless the surface is single-tenant
        // (CLOUD-TENANT-MISSING-BECOMES-DEFAULT-01). Inside auth, like the read gate.
        .layer(middleware::from_fn(auth::require_tenant_claim_middleware))
        .layer(middleware::from_fn_with_state(
            surface,
            read_tiers::read_gate_middleware,
        ));

    // ADR-88 D10 tier gate runs INSIDE auth (added before the auth
    // layer below, so an unauthenticated peer still gets the
    // keys-only 401 and no plan oracle) and outside the scope gate,
    // so a tier refusal names the plan remedy rather than a scope
    // the key may already hold. LAN only; other surfaces untouched.
    let protected = if surface == mount::MountSurface::Lan {
        protected.layer(middleware::from_fn_with_state(
            lan_tier,
            lan_tier::lan_tier_middleware,
        ))
    } else {
        protected
    };

    // Write-audit runs INSIDE auth (added before the auth layer, so auth
    // stays outermost and 401s never reach it) and needs the validated
    // claims from request extensions.
    // ADR-88 D6/D7: the LAN rate limiter reports aggregated
    // auth-failure security events to the same sink that records
    // writes; clone before the audit layer consumes it.
    let security_sink = audit.clone();
    let protected = match audit {
        Some(sink) => protected.layer(middleware::from_fn_with_state(
            // ADR-88 D7: the middleware also needs the surface it audits
            // (it records the socket peer and the tenancy posture the
            // mount declared), so the state is the tuple the tests mount.
            (sink, surface),
            api_audit::audit_middleware,
        )),
        None => protected,
    };

    let protected = protected.layer(middleware::from_fn_with_state(
        api_key_auth::CombinedAuthState {
            surface,
            jwt: auth_state,
            keys: api_keys,
        },
        api_key_auth::combined_auth_middleware,
    ));

    // ADR-88 D6: on LAN the per-peer buckets run OUTSIDE auth
    // (added after the auth layer), so a flood sheds before the
    // key verifier touches the database; auth failures feed the
    // stricter bucket and the aggregated security events (D7).
    // Other surfaces are untouched: loopback keeps door limits
    // only, cloud keeps its own limiters.
    if surface == mount::MountSurface::Lan {
        protected.layer(middleware::from_fn_with_state(
            lan_rate_limit::LanRateLimitState {
                limiter: lan_rate_limiter
                    .unwrap_or_else(|| std::sync::Arc::new(lan_rate_limit::LanRateLimiter::new())),
                security: security_sink,
            },
            lan_rate_limit::lan_rate_limit_middleware,
        ))
    } else {
        protected
    }
}

fn finish_app(
    public: Router<AppState>,
    admin: Router<AppState>,
    protected: Router<AppState>,
    surface: mount::MountSurface,
    host_allowlist: Option<Vec<String>>,
    state: AppState,
    cors: CorsLayer,
) -> Router {
    let app = Router::new().merge(public).merge(admin).merge(protected);
    // Tenancy posture from the surface declaration (ADR-88 D4): a
    // single-tenant surface marks every request, so the tenant
    // guard and the mint's caller-supplied-tenant refusal read the
    // same fact the embedder declared in `AppState::surface`
    // instead of depending on the embedder remembering a layer.
    // (The desktop local API also layers the marker; inserting
    // twice is idempotent.)
    let app = if surface.is_single_tenant() {
        app.layer(middleware::from_fn(
            |mut req: axum::extract::Request, next: middleware::Next| async move {
                req.extensions_mut()
                    .insert(routes::tokens::SingleTenantSurface);
                next.run(req).await
            },
        ))
    } else {
        app
    };
    // Host allowlist (ADR-88 D5): parameterised by the embedder;
    // LAN without one refuses every Host (fail closed), other
    // surfaces keep their embedder's guard when none is passed.
    let host_allowlist = match (surface, host_allowlist) {
        (_, Some(allowlist)) => Some(allowlist),
        (mount::MountSurface::Lan, None) => Some(Vec::new()),
        _ => None,
    };
    let app = match host_allowlist {
        Some(allowlist) => app.layer(middleware::from_fn_with_state(
            std::sync::Arc::new(allowlist),
            mount::host_allowlist_middleware,
        )),
        None => app,
    };
    app.with_state(state)
        // Door limits (see `door`): shed past the in-flight ceiling,
        // cut requests past the deadline, pin the body cap explicitly.
        // Inside CORS/security-headers/trace so a 408/503/413 still
        // carries the same headers as every other response.
        .layer(middleware::from_fn_with_state(
            door::concurrency_semaphore(door::MAX_CONCURRENT_REQUESTS),
            door::concurrency_shed_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            door::REQUEST_TIMEOUT,
            door::request_timeout_middleware,
        ))
        .layer(axum::extract::DefaultBodyLimit::max(
            door::MAX_REQUEST_BODY_BYTES,
        ))
        .layer(cors)
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(TraceLayer::new_for_http())
}

/// Validate production-mode secret requirements (API-1 fix).
///
/// Returns `Err` when production mode is enabled but a required secret is
/// missing, so a misconfigured public server refuses to serve instead of
/// falling back to the hard-coded dev signing secret (known-constant JWT
/// forgery) or running an open token mint (no admin key). Mirrors the
/// cloud-server boot gate (`OZ_PRODUCTION=1 requires ...`).
fn validate_production_secrets(
    production: bool,
    api_secret: Option<&str>,
    admin_key: Option<&str>,
) -> Result<(), String> {
    if !production {
        return Ok(());
    }
    if api_secret.is_none_or(|s| s.trim().is_empty()) {
        return Err(
            "OZ_PRODUCTION=1 requires OZ_API_SECRET to be set (no dev-secret fallback)".into(),
        );
    }
    if admin_key.is_none_or(|k| k.trim().is_empty()) {
        return Err("OZ_PRODUCTION=1 requires OZ_ADMIN_KEY to be set (no open token mint)".into());
    }
    Ok(())
}

/// Resolve the standalone door's bind address from an `OZ_API_BIND`
/// value. Unset/blank binds loopback only; an explicit IP is honoured
/// verbatim. Pure so the resolution is testable without env mutation.
pub fn resolve_bind_addr(env: Option<String>, port: u16) -> Result<std::net::SocketAddr, String> {
    match env.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(std::net::SocketAddr::from(([127, 0, 0, 1], port))),
        Some(raw) => raw
            .parse::<std::net::IpAddr>()
            .map(|ip| std::net::SocketAddr::new(ip, port))
            .map_err(|_| {
                format!(
                    "OZ_API_BIND={raw:?} is not an IP address (expected e.g. 127.0.0.1 or 0.0.0.0)"
                )
            }),
    }
}

/// Refuse a non-loopback standalone bind without real secrets.
///
/// `serve()` used to bind `0.0.0.0` unconditionally, and the secret gate
/// only fired under `OZ_PRODUCTION=1` — so the zero-config door was a
/// LAN-reachable plain-HTTP API with an open token mint and a publicly
/// known JWT signing secret, one forgotten env var away. Loopback keeps
/// the zero-config dev shape; reaching past it is an explicit
/// `OZ_API_BIND` choice that must carry both secrets, production flag
/// or not. (Plain HTTP past loopback still needs a TLS-terminating
/// proxy in front — see the cloud mount's Caddy shape.)
fn validate_bind_secrets(
    addr: std::net::SocketAddr,
    api_secret: Option<&str>,
    admin_key: Option<&str>,
) -> Result<(), String> {
    if addr.ip().is_loopback() {
        return Ok(());
    }
    if api_secret.is_none_or(|s| s.trim().is_empty()) {
        return Err(format!(
            "refusing non-loopback bind {addr} without OZ_API_SECRET (no dev-secret fallback past loopback)"
        ));
    }
    if admin_key.is_none_or(|k| k.trim().is_empty()) {
        return Err(format!(
            "refusing non-loopback bind {addr} without OZ_ADMIN_KEY (no open token mint past loopback)"
        ));
    }
    Ok(())
}

/// Start the server, binding to the port from `OZ_API_PORT` (default 3099)
/// on loopback unless `OZ_API_BIND` names another address (which then
/// requires `OZ_API_SECRET` + `OZ_ADMIN_KEY`; see `validate_bind_secrets`).
///
/// Opens the SQLite database at `OZ_DB_PATH` (default `kasir.db`), runs
/// migrations, and blocks on the server loop. Spawn in a background
/// `tokio::task` if the caller needs to continue.
///
/// RUST-07: startup failures (DB open, migration, bind) are returned as
/// [`Result`] instead of panicking, so the caller can log and exit with a
/// structured error rather than a process-fatal panic.
pub async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    serve_with_values(
        std::env::var(OZ_DB_PATH_ENV).unwrap_or_else(|_| "kasir.db".into()),
        std::env::var(OZ_ADMIN_KEY_ENV).ok(),
        std::env::var(OZ_API_SECRET_ENV).ok(),
        production_from_env(),
        image_dir_from_env(),
        std::env::var(OZ_API_PORT_ENV)
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(3099),
        cors_origins_from_env(),
        std::env::var(OZ_API_BIND_ENV).ok(),
    )
    .await
}

/// [`serve`] from already-read env values: build the state, resolve the
/// bind address, enforce the non-loopback secret gate, then bind. Split
/// from `serve` (same seam as [`build_serve_state`]) so every startup
/// refusal is testable without mutating process env; the refusal paths
/// return before any socket is bound.
#[allow(clippy::too_many_arguments)]
async fn serve_with_values(
    db_path: String,
    admin_key: Option<String>,
    api_secret_env: Option<String>,
    production: bool,
    image_dir: std::path::PathBuf,
    port: u16,
    cors_origins: Vec<String>,
    bind_env: Option<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let state = build_serve_state(
        db_path,
        admin_key,
        api_secret_env,
        production,
        image_dir,
        port,
        cors_origins,
    )?;
    let addr =
        resolve_bind_addr(bind_env, state.port).map_err(|e| format!("startup rejected: {e}"))?;
    validate_bind_secrets(
        addr,
        Some(state.api_secret.as_str()).filter(|s| !s.trim().is_empty()),
        state.admin_key.as_deref(),
    )
    .map_err(|e| format!("startup rejected: {e}"))?;
    bind_and_serve(addr, state, std::future::pending()).await
}

/// Build the [`AppState`] `serve` runs with, from already-read env
/// values: open + migrate the SQLite database, enforce the production
/// secret gate, and create the image directory. Split from `serve` so
/// every startup refusal is testable without mutating process env or
/// binding a port; `serve` itself is only the env read.
#[allow(clippy::too_many_arguments)]
fn build_serve_state(
    db_path: String,
    admin_key: Option<String>,
    api_secret_env: Option<String>,
    production: bool,
    image_dir: std::path::PathBuf,
    port: u16,
    cors_origins: Vec<String>,
) -> Result<AppState, Box<dyn std::error::Error + Send + Sync>> {
    let mut conn = Connection::open(&db_path)
        .map_err(|e| format!("failed to open API database at {db_path}: {e}"))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| format!("enabling foreign_keys: {e}"))?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("enabling WAL: {e}"))?;
    kasirmu_core::migrations::run(&mut conn).map_err(|e| format!("running migrations: {e}"))?;

    let admin_key = admin_key.filter(|key| !key.trim().is_empty());
    // API-1 fix: refuse to serve a misconfigured production deployment
    // before any request can hit the dev-secret fallback.
    validate_production_secrets(production, api_secret_env.as_deref(), admin_key.as_deref())
        .map_err(|e| format!("startup rejected: {e}"))?;
    // Spec 0046b §3.4: create the image byte-store directory on startup —
    // no entrypoint change needed (the Northflank volume is already mounted).
    std::fs::create_dir_all(&image_dir)
        .map_err(|e| format!("creating image directory {}: {e}", image_dir.display()))?;
    Ok(AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        admin_key,
        api_secret: api_secret_env.unwrap_or_default(),
        allow_terminal_credentials: true,
        // The standalone door may bind past loopback (OZ_API_BIND), so
        // the loopback premise does not hold: it declares the cloud
        // surface — legacy tokens read-only (ADR-75), no SCOPE_LOCAL
        // routes — even on the loopback default bind.
        surface: mount::MountSurface::Cloud,
        db_path,
        port,
        cors_origins,
        image_dir,
    })
}

/// Bind `addr` and serve the API router until the server exits, under
/// the door limits (connection ceiling, header-read timeout — see
/// [`door::serve_with_limits`], which also installs the peer address
/// the mint rate limiter keys on). Split from `serve` so the bind
/// refusal and a real socket round-trip are testable on an ephemeral
/// port.
async fn bind_and_serve(
    addr: std::net::SocketAddr,
    state: AppState,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed to bind API address {addr}: {e}"))?;
    info!(%addr, "kasir.mu API server listening");
    door::serve_with_limits(
        listener,
        router(state),
        door::DoorLimits::new(256),
        shutdown,
    )
    .await
    .map_err(|e| format!("API server exited with error: {e}"))?;
    Ok(())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

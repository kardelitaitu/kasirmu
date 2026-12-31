//! Headless loopback REST API for kasir.mu, extracted from
//! `apps/desktop-tauri/src/local_api.rs` (Agent 1, Phase 1.2).
//!
//! Owns the settings-driven enable/port/secret resolution, the dedicated
//! per-store WAL connection and the `axum::serve` lifecycle on top of the
//! shared `kasirmu-api` router. No Tauri, windowing or GUI dependency, so a
//! headless binary can drive it directly.
//!
//! Entry points: `start` / `start_with_audit` (yield a `LocalApiHandle`
//! that can be signalled to stop), the minting and rotation helpers
//! (`mint_token`, `rotate_secret`, `load_or_create_secret`), and
//! `StoreAuditSink` for write auditing into the served store's `audit_log`.
//!
//! Local REST API server — embeds the `kasirmu-api` router on loopback so
//! merchants can run their own scripts against the register.
//!
//! Mirrors the `lan_server` precedent: settings-driven, default-off,
//! loopback-only. Settings keys (global DB, device-level):
//! `local_api.enabled` ("1"/"0"), `local_api.port` (default 3099),
//! `local_api.secret` (per-install random hex, generated on first
//! enable — signs API tokens and doubles as the operator admin key, so
//! it is on the settings secret deny-list and never leaves the backend
//! except via the dedicated mint/status commands).
//!
//! The server serves ONE store's database at a time — by default the
//! PRIMARY store, switchable via `local_api.store_id` (Settings panel)
//! — resolved on the GLOBAL DB and opened as a dedicated WAL connection
//! to `store-{id}.sqlite` (the same file the scoped Tauri commands read
//! through `state.resolve_scope()`), so scripts see exactly what the
//! register UI shows. Mutating requests are audited into that store's
//! `audit_log` via [`StoreAuditSink`] — but ONLY when the caller installs it,
//! i.e. through [`start_with_audit`]; the bare [`start`] entry point serves with
//! no sink (it has no store id to attribute a row to). The desktop app uses the
//! audited form. The `local_api.*` settings
//! themselves live on the GLOBAL DB (device-level). CORS is
//! fail-closed (empty allowlist): local scripts are curl/Python/Node,
//! not browser pages. `GET /api/openapi.json` serves
//! `kasirmu_api::spec::local_spec()` — the shared contract
//! (`x-oz-scope: "both"`) plus the local-only operations
//! (`x-oz-scope: "local"`, ADR-87 D3).

#![deny(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use platform_core::StoreDatabaseManager;
use rusqlite::Connection;
use serde::Serialize;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc, oneshot};

pub mod api_key_doors;
pub mod api_keys;
mod audit;
pub mod lan;
pub mod lan_discovery;
pub mod lan_doors;
pub mod tls_identity;
pub mod webhook_destination;
pub mod webhook_doors;
pub mod webhooks;

#[cfg(test)]
pub(crate) use audit::{AlwaysFails, AuditTarget};
pub use audit::{StoreAuditSink, await_audit_writers};
pub use lan::{
    DEFAULT_LAN_PORT, LanApiHandle, LanConfig, LanSettings, LocalApiServers, read_lan_settings,
    start_lan, start_lan_with_discovery, suggested_bind, validate_lan_config, validate_lan_save,
};

/// Settings key: "1" enables the local API (default off).
pub const SETTINGS_ENABLED: &str = "local_api.enabled";
/// Settings key: TCP port (default [`DEFAULT_PORT`]).
pub const SETTINGS_PORT: &str = "local_api.port";
/// Settings key: per-install signing secret (hex, 32 bytes).
pub const SETTINGS_SECRET: &str = "local_api.secret";
/// Settings key: store served by the API (unset = primary store).
pub const SETTINGS_STORE: &str = "local_api.store_id";
/// Default listen port — matches `OZ_API_PORT` in the standalone crate.
pub const DEFAULT_PORT: u16 = 3099;
/// Default token lifetime for UI-minted keys (24 hours).
///
/// M3, 2026-12-26: this was 720 (30 days). A local-API script key is an
/// ordinary (non-device) credential to the authoritative funnel in
/// `kasirmu_api::auth`, which now clamps that class to 24 h — so a 30-day
/// default would have been silently shortened to a day while this constant
/// still advertised a month. Pinning the default to the ceiling means
/// `mint_token` never promises a lifetime the mint will not honour. A device
/// that genuinely needs a longer credential registers a terminal and gets a
/// 7-day device token; a script key is re-minted daily.
pub const DEFAULT_TOKEN_HOURS: i64 = 24;
/// Upper bound for UI-minted token lifetime — the api funnel's own ceiling.
///
/// THE SAME NUMBER EXISTS IN TWO CRATES, deliberately, and they answer different
/// questions. `kasirmu_api::auth::MAX_TOKEN_HOURS` is the authoritative CEILING: it is
/// enforced inside `create_token_full`, which that module documents as "the single funnel
/// both mint doors pass through". This copy supplies the OPERATOR DOOR's clamp, which is
/// `clamp(1, MAX_TOKEN_HOURS)` -- a floor as well as a ceiling, because the IPC mint must
/// refuse a zero-length token. The api funnel enforces the ceiling only and says why: a
/// floor there "would break the legitimate use of this primitive to mint an ALREADY-EXPIRED
/// token". So neither copy can simply become the other.
///
/// M3, 2026-12-26 — WHY THIS IS NOW A REFERENCE AND NOT A SECOND LITERAL.
/// The copies used to be kept "in step by construction": `mint_token` clamped
/// to this value and then delegated to `create_token_full`, which re-clamped to
/// its own, so the effective bound was the `min` of two numbers a human had to
/// keep equal. That construction broke as soon as the api copy dropped to 24 h
/// to bound a leaked credential: the local clamp would still allow a year, the
/// funnel would answer 24 h, and `mint_token_roundtrip_and_clamp` would assert
/// this constant against a token living a day — a test that only passes while
/// both copies agree, i.e. exactly the drift it was supposed to catch. One
/// source of truth cannot drift.
///
/// The OPERATOR DOOR still clamps to `1..=MAX_TOKEN_HOURS`: a floor as well as a
/// ceiling, because the IPC mint must refuse a zero-length token. The api funnel
/// enforces the ceiling only and documents why (minting an already-expired token
/// is a legitimate use of that primitive).
pub const MAX_TOKEN_HOURS: i64 = kasirmu_api::auth::MAX_TOKEN_HOURS;

/// A running local API server and the means to stop it.
pub struct LocalApiHandle {
    /// The port actually bound (the OS picks for port 0 in tests).
    pub port: u16,
    /// Base URL for scripts, e.g. `http://127.0.0.1:3099/api/v1`.
    pub base_url: String,
    /// Store whose database this server serves, when the caller knows
    /// it (the desktop lifecycle sets it; bare `start` does not).
    /// Lets a same-store save no-op against the SERVING store rather
    /// than the persisted selection, which may have diverged.
    pub store_id: Option<String>,
    shutdown: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl LocalApiHandle {
    /// True when this server is serving `store_id` (unknown serving
    /// store — bare `start` — serves nothing by this test).
    pub fn serves(&self, store_id: &str) -> bool {
        self.store_id.as_deref() == Some(store_id)
    }

    /// Signal graceful shutdown and abort the task without waiting.
    /// Used by `AppState::drop` (sync context); prefer [`Self::stop_async`]
    /// when an await point is available — it guarantees the listener
    /// socket is released before returning, so an immediate re-bind of
    /// the same port cannot race the OS teardown.
    pub fn stop(self) {
        let _ = self.shutdown.send(());
        self.task.abort();
        tracing::info!(port = self.port, "local API server stopped");
    }

    /// Graceful shutdown awaited up to 2 s (abort fallback). Returns
    /// only after the serve task — and with it the listener — is gone.
    pub async fn stop_async(self) {
        let LocalApiHandle {
            port,
            shutdown,
            mut task,
            ..
        } = self;
        let _ = shutdown.send(());
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut task)
            .await
            .is_err()
        {
            task.abort();
            tracing::warn!(port, "local API graceful shutdown timed out, aborted");
        }
        tracing::info!(port, "local API server stopped");
    }
}

/// The primary store's id from the GLOBAL DB (`locations`),
/// falling back to `'default'` when no row is flagged (fresh install
/// before `seed_primary_store` promotion, or a corrupted profile).
pub fn primary_store_id(global: &Connection) -> String {
    global
        .query_row(
            "SELECT id FROM locations WHERE is_primary = 1 LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap_or_else(|_| "default".to_string())
}

/// True when `id` names a registered store profile.
pub fn store_exists(global: &Connection, id: &str) -> bool {
    global
        .query_row(
            "SELECT 1 FROM locations WHERE id = ?1 LIMIT 1",
            rusqlite::params![id],
            |_| Ok(true),
        )
        .unwrap_or(false)
}

/// The store the local API serves: `local_api.store_id` when it names a
/// real profile, else the primary store. A stale setting (deleted
/// store) silently degrades to primary rather than failing the boot
/// auto-start — the Settings UI re-validates on the next explicit
/// switch.
pub fn resolve_store_id(global: &Connection) -> String {
    match kasirmu_core::Settings::get(global, SETTINGS_STORE)
        .ok()
        .flatten()
    {
        Some(id) if store_exists(global, id.trim()) => id.trim().to_string(),
        _ => primary_store_id(global),
    }
}

/// Open the dedicated API connection to a store's database.
///
/// Goes through `db_manager.open_store` first so the file exists and is
/// migrated (the manager caches its own std-Mutex connection — the UI's
/// path), then opens a SECOND connection to the same file wrapped in a
/// tokio Mutex, which is what `kasirmu_api::AppState` requires. WAL mode
/// makes the two connections safe to share the file; `busy_timeout`
/// absorbs write contention between API and UI instead of surfacing
/// `SQLITE_BUSY` to scripts.
pub fn open_api_store_connection(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
) -> Result<(Arc<Mutex<Connection>>, PathBuf), String> {
    let (conn, path) = open_store_connection(db_manager, store_id)?;
    Ok((Arc::new(Mutex::new(conn)), path))
}

/// Owned-connection twin of [`open_api_store_connection`] for
/// callers that drive a connection directly rather than sharing
/// it (the ADR-89 webhook daemon drains each store on its own
/// connection, so no shell lock is held across a network send).
pub fn open_store_connection(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
) -> Result<(Connection, PathBuf), String> {
    db_manager
        .open_store(store_id)
        .map_err(|e| format!("preparing store db {store_id}: {e}"))?;
    // PC-1: the id is validated where it is joined into a filename, so this door cannot open a
    // path the store id talked it into.
    let path = db_manager
        .checked_store_db_path(store_id)
        .map_err(|e| format!("preparing store db {store_id}: {e}"))?;
    let conn = open_wal_connection(&path)?;
    Ok((conn, path))
}

/// A dedicated WAL connection to the GLOBAL database file — the
/// webhook registry's home — for callers that must not hold the
/// shell's `state.db` lock across network sends (ADR-89 daemon
/// and ping door). Same pragmas as the store connections.
pub fn open_global_connection(global_db_path: &std::path::Path) -> Result<Connection, String> {
    open_wal_connection(global_db_path)
}

fn open_wal_connection(path: &std::path::Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| format!("opening {}: {e}", path.display()))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| format!("enabling FK on {}: {e}", path.display()))?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("enabling WAL on {}: {e}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("setting busy_timeout on {}: {e}", path.display()))?;
    Ok(conn)
}

/// The validated claims of a request's bearer token, or `None` when the
/// request carries no usable token.
///
/// Takes the `HeaderMap` rather than the whole `Request` on purpose: a
/// `Request` owns an `axum::body::Body`, which is not `Sync`, so borrowing one
/// across the `await` below would make this future `!Send` and the middleware
/// unusable as a `Router` layer. `HeaderMap` is `Sync`, so borrowing it is
/// free.
///
/// A validation failure is deliberately NOT an error here. The router's own
/// auth middleware owns the 401 taxonomy (`missing_token` / `invalid_token` /
/// `token_expired`) and must keep owning it; this helper exists only so the
/// guard below can ask what claims a token the REAL auth would accept carries.
/// It never turns a rejection into a different rejection, only adds one of its
/// own.
async fn bearer_claims(
    headers: &axum::http::HeaderMap,
    secret: &str,
) -> Option<kasirmu_api::auth::ApiTokenClaims> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?
        .strip_prefix("Bearer ")?;
    kasirmu_api::auth::validate_token_with_secret(token, Some(secret))
        .await
        .ok()
}

/// Refuse a WRITE whose token carries a tenant claim this surface's own boot
/// check would reject (C34).
///
/// THE HAZARD. This surface serves exactly ONE store - the app's own
/// `store-{id}.sqlite` - and that store is the `default` tenant by
/// construction. `Store::check_tenant_integrity` refuses to start the app when
/// any `products` or `users` row carries another tenant, and it runs on every
/// launch. The shared `kasirmu-api` write routes stamp the request's tenant
/// claim onto the row they just wrote (`products.rs`, `users.rs`), so a single
/// request carrying a non-default claim can leave a row that makes the next
/// launch fail - a remote way to brick the install.
///
/// WHY THE CLAIM IS REACHABLE AT ALL. `mint_token` (the UI path) passes no
/// tenant, so a UI-minted token is safe. But the embedded router serves
/// `POST /api/v1/tokens` publicly, gated by the per-install secret - which
/// doubles as the operator admin key - and that mint takes `tenant_id`
/// straight from the request body. Nothing between the body and the stamp
/// knows this surface serves a single tenant. This layer is that knowledge.
///
/// WHY WRITES ONLY. A read carrying a foreign claim selects nothing here and
/// cannot affect the next boot, so GET/HEAD/OPTIONS keep their exact
/// behaviour. Only a write can plant the row the boot check rejects.
///
/// WHY `"default"` AND NOT JUST "not empty". The routes resolve the claim with
/// `claims.tenant_id.as_deref().unwrap_or("default")`, which maps `None` to the
/// accepted value but passes any present claim straight through - a foreign
/// claim would stamp that tenant, which the boot check rejects. (A BLANK
/// claim never reaches this guard: token validation refuses it as an
/// invalid token first.) So the ONLY two admitted values are an absent claim
/// and the literal `"default"`.
///
/// The guard is deliberately at the boundary rather than at each stamp: one
/// rule here covers `products`, `users`, `tax_rates` and any stamp site added
/// later, and it cannot drift from the routes it protects. It does not weaken
/// `check_tenant_integrity` - that invariant still refuses a genuinely
/// foreign-tenant store, which is what makes this a boundary guard rather than
/// a second implementation of the check.
async fn reject_foreign_tenant_writes(
    secret: &str,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let is_write = !matches!(req.method().as_str(), "GET" | "HEAD" | "OPTIONS");
    if is_write
        && let Some(claims) = bearer_claims(req.headers(), secret).await
        && let Some(tenant) = claims.tenant_id.as_deref()
        && tenant != "default"
    {
        tracing::warn!(
            tenant = %tenant,
            method = %req.method(),
            path = %req.uri().path(),
            "local API: refused a write carrying a non-default tenant claim - such a row would make the next app launch fail its tenant integrity check"
        );
        return (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": "foreign_tenant_write",
                "message": "this local API serves a single store; a token scoped to another tenant cannot write here",
            })),
        )
            .into_response();
    }
    next.run(req).await
}

/// Refuse a sale submit carrying the `Idempotency-Key` field more
/// than once.
///
/// THE HAZARD. The shared create-sale handler reads the guard key
/// with `headers.get`, which yields only the FIRST value. A request
/// whose first value is blank and whose second is the real key
/// therefore books UNGUARDED while the client believes its replay
/// is protected, and a retry double-books money and stock - the
/// same silent-ignore the handler itself refuses for a non-ASCII
/// key, one header shape over. Two different keys are no better:
/// whichever the handler happens to read is not necessarily the one
/// the client will replay with.
///
/// WHY A LAYER HERE. Both local mounts (loopback and LAN) serve the
/// shared router, and this crate owns their assembly, so one rule
/// at this boundary covers both without forking the handler. It
/// only ever ADDS a refusal for a shape no well-formed client
/// sends; a single key - or none - keeps its exact behaviour.
/// Scoped to the one route that consumes the header, so a stray
/// duplicate on any other request is untouched.
pub(crate) async fn reject_duplicate_idempotency_key(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let guarded_submit =
        req.method() == axum::http::Method::POST && req.uri().path() == "/api/v1/sales";
    if guarded_submit
        && req
            .headers()
            .get_all(kasirmu_api::routes::sales::IDEMPOTENCY_KEY_HEADER)
            .iter()
            .count()
            > 1
    {
        tracing::warn!(
            "local API: refused a sale submit carrying duplicate Idempotency-Key headers - reading only the first value could book it unguarded"
        );
        return (
            axum::http::StatusCode::BAD_REQUEST,
            axum::Json(serde_json::json!({
                "error": "idempotency key must be sent at most once",
            })),
        )
            .into_response();
    }
    next.run(req).await
}

/// Mark every request on this surface as SINGLE-TENANT (C39).
///
/// The shared token route reads this marker and refuses a caller-supplied
/// `tenant_id`; the cloud server never inserts it, so the cloud mint keeps
/// accepting one. One line here, no branch in the route that could drift.
async fn mark_single_tenant(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    req.extensions_mut()
        .insert(kasirmu_api::routes::tokens::SingleTenantSurface);
    next.run(req).await
}

/// The host names this loopback surface answers to.
///
/// THE HAZARD is DNS rebinding, and the loopback BIND does not stop it. Binding
/// `127.0.0.1` keeps a remote machine out, but not a browser on this machine: a
/// page served from `attacker.example` whose A record is re-pointed at
/// 127.0.0.1 can then fetch `http://attacker.example:3099/...`, the packet
/// arrives here with `Host: attacker.example`, and the browser treats the
/// answer as same-origin with the attacker's page. Validating the Host against
/// the names this service is FOR is what separates the two.
///
/// The list is exact: the two literal loopback addresses and the conventional
/// name. A LAN address, `0.0.0.0`, a trailing attacker domain, or any name that
/// merely contains one of these is not a match.
///
/// There is deliberately NO escape hatch. `start_with_audit` binds
/// 127.0.0.1 unconditionally, so a non-loopback dev bind would need its own
/// listener anyway, and an env flag here could only weaken a check the product
/// never needs to relax.

/// True when `value` names this service: a loopback host,
/// optionally with a port. Delegates to the shared allowlist
/// logic ([`kasirmu_api::mount::host_allowed`]) so loopback and
/// LAN guards cannot drift in what a well-formed Host is.
fn is_loopback_host(value: &str) -> bool {
    kasirmu_api::mount::host_allowed(&kasirmu_api::mount::loopback_host_allowlist(), value)
}

/// Refuse any request whose Host (or HTTP/2 `:authority`) is not one of
/// the loopback allowlist
/// ([`kasirmu_api::mount::loopback_host_allowlist`]).
///
/// Layered OUTSIDE the router, so it runs before routing: an unrouteable path is
/// refused by the same rule, and nothing downstream (auth, CORS, handlers) ever
/// sees a request carrying an attacker's name.
///
/// MISSING HOST is refused too. HTTP/1.1 requires the header; HTTP/2 carries the
/// same value as `:authority`, which hyper exposes on the request URI rather
/// than as a header, so that is read as a fallback before answering. A request
/// with neither cannot be attributed to any name and is refused with its own
/// error, so an operator can tell the two refusals apart.
async fn reject_non_loopback_host(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let header_host = req
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok());
    let host = header_host.or_else(|| req.uri().authority().map(|a| a.as_str()));

    match host {
        Some(host) if is_loopback_host(host) => next.run(req).await,
        Some(host) => {
            tracing::warn!(
                host = %host,
                method = %req.method(),
                path = %req.uri().path(),
                "local API: refused a request whose Host is not a loopback name - a browser on this machine can be steered at this socket by DNS rebinding, so only the names the service is for are accepted"
            );
            (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "error": "invalid_host",
                    "message": "this API only answers to the loopback names 127.0.0.1, localhost and [::1]",
                })),
            )
                .into_response()
        }
        None => {
            tracing::warn!(
                method = %req.method(),
                path = %req.uri().path(),
                "local API: refused a request with no Host header and no :authority - it cannot be attributed to a loopback name"
            );
            (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "error": "missing_host",
                    "message": "this API requires a Host header naming a loopback address",
                })),
            )
                .into_response()
        }
    }
}

/// Read `local_api.enabled` from the settings table.
///
/// MSL-33: a failed READ is propagated, not answered `false`. The two used
/// to be the same thing because `.unwrap_or(None)` mapped every
/// `rusqlite::Error` to "no such key" — but this is the flag that decides
/// whether an HTTP surface is exposed at all, and a wrong `false` is the one
/// direction that is NOT safe here: it is silent (the merchant ticked the
/// box and the API simply never came up) and it is the opposite of the
/// sibling `load_or_create_secret`, which has always propagated the same
/// read. The `local_api.enabled = "0"` case still answers `false` — that is a
/// value, not a failure.
pub fn is_enabled(conn: &Connection) -> Result<bool, String> {
    let raw = kasirmu_core::Settings::get(conn, SETTINGS_ENABLED)
        .map_err(|e| format!("reading {SETTINGS_ENABLED}: {e}"))?;
    Ok(raw.as_deref() == Some("1"))
}

/// Read and validate `local_api.port`; falls back to [`DEFAULT_PORT`] when
/// the key is absent or unparseable.
///
/// MSL-33: a failed READ propagates (same reasoning as [`is_enabled`]). An
/// ABSENT or unparseable value still falls back to [`DEFAULT_PORT`] — that is
/// a stored value this function is specified to reject, not a database fault,
/// and it is what `resolve_port_defaults_and_validates` pins.
pub fn resolve_port(conn: &Connection) -> Result<u16, String> {
    let Some(raw) = kasirmu_core::Settings::get(conn, SETTINGS_PORT)
        .map_err(|e| format!("reading {SETTINGS_PORT}: {e}"))?
    else {
        return Ok(DEFAULT_PORT);
    };
    Ok(raw
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| (1024..=65535).contains(p))
        .unwrap_or(DEFAULT_PORT))
}

/// Generate a fresh per-install secret value (NOT persisted here).
/// 32 CSPRNG bytes as 64 lowercase hex chars — the same strength
/// guidance as a cloud `OZ_API_SECRET` (review LOW-4: replaced a
/// two-UUIDv7 construction whose 48-bit timestamps shave no entropy
/// but add structure for no benefit).
fn new_secret() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Load the per-install secret, generating and persisting one on first
/// use.
///
/// **Encrypted at rest as of C14(a).** The value used to be written by a bare
/// `Settings::set`, so it sat in cleartext in `settings.value` and in every
/// unfiltered `.db` / `.backup.db` snapshot — while doubling as the token
/// signing key and the operator admin key. Two things happen here now:
///
/// 1. A **legacy plaintext row is migrated in place** before it is read, so an
///    existing install stops leaking on its next boot rather than waiting for an
///    operator to rotate. The migration is idempotent and cannot double-encrypt:
///    the ciphertext form (124 base64url chars) and the legacy form (64 lowercase
///    hex chars) are disjoint on both length and alphabet.
/// 2. A **newly generated** secret is written through the encrypting setter.
pub fn load_or_create_secret(conn: &Connection) -> Result<String, String> {
    match platform_core::settings::Settings::migrate_local_api_secret(conn) {
        Ok(true) => tracing::info!(
            "local API: migrated the per-install signing secret to encrypted-at-rest storage (C14a)"
        ),
        Ok(false) => {}
        // A failed migration must not stop the API loading its secret: the read
        // below still works, and the next boot retries.
        Err(e) => tracing::warn!(
            error = %e,
            "local API: could not migrate the signing secret to encrypted storage; continuing"
        ),
    }

    if let Some(existing) = kasirmu_core::Settings::get_local_api_secret(conn)
        .map_err(|e| format!("reading {SETTINGS_SECRET}: {e}"))?
        .filter(|s| !s.trim().is_empty())
    {
        return Ok(existing);
    }
    let secret = new_secret();
    kasirmu_core::Settings::set_local_api_secret(conn, &secret)
        .map_err(|e| format!("persisting {SETTINGS_SECRET}: {e}"))?;
    tracing::info!("local API: generated new per-install signing secret");
    Ok(secret)
}

/// The outcome of [`rotate_secret`]: the fresh secret (backend-only,
/// never crosses IPC) and how many named API keys the rotation
/// revoked — the count ADR-87 D5's confirm copy names, surfaced to
/// the IPC layer for logging until the key UI (4C) carries it.
pub struct RotatedSecret {
    /// The fresh per-install secret.
    pub secret: String,
    /// Live API keys this rotation transitioned to revoked.
    pub revoked_api_keys: usize,
}

impl std::fmt::Debug for RotatedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the secret itself: a stray `{:?}` in a log line must
        // not leak the credential rotation just minted.
        f.debug_struct("RotatedSecret")
            .field("secret", &"<redacted>")
            .field("revoked_api_keys", &self.revoked_api_keys)
            .finish()
    }
}

/// Replace the persisted per-install secret with a fresh one and
/// revoke every live named API key (ADR-87 D5), returning both.
/// Every token minted under the old key stops validating
/// immediately, and the operator `X-Admin-Key` changes with it — the
/// UI must warn before calling this (review MED-2: rotation is also
/// the recovery path when a backup carrying the old secret leaked).
///
/// The secret write and the key revoke-all are ONE transaction on
/// the global DB (`conn` is the global connection, where `api_keys`
/// is authoritative): a failed rotation changes neither, and a
/// landed one never leaves keys alive under a secret the operator
/// believes they killed. This is deliberately separate from the
/// JWT revoke-all (`kasirmu_api::revocation`), which records a
/// token cutoff and does not touch `api_keys`; rotation does both
/// halves that apply to it — new secret plus key revoke-all.
pub fn rotate_secret(conn: &Connection) -> Result<RotatedSecret, String> {
    let secret = new_secret();
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("persisting {SETTINGS_SECRET}: {e}"))?;
    kasirmu_core::Settings::set_local_api_secret(&tx, &secret)
        .map_err(|e| format!("persisting {SETTINGS_SECRET}: {e}"))?;
    let revoked_api_keys = api_keys::revoke_all_on(&tx, chrono::Utc::now())
        .map_err(|e| format!("revoking API keys on secret rotation: {e}"))?;
    tx.commit()
        .map_err(|e| format!("persisting {SETTINGS_SECRET}: {e}"))?;
    tracing::info!(
        revoked_api_keys,
        "local API: signing secret rotated — previously minted tokens are invalid and live API keys are revoked"
    );
    Ok(RotatedSecret {
        secret,
        revoked_api_keys,
    })
}

/// Resolve the desktop mint door's scope choice (ADR-87 D9
/// Stage A), mirroring the HTTP mint: a named `preset` wins its
/// key list, `full_access: true` alone is the explicit legacy
/// opt-in (`None`), and neither defaults to the `dashboard` read
/// preset — scopeless no longer means legacy at either door.
/// Naming both a preset and full access, or an unknown preset,
/// is a caller error (`Err`, mapped to the IPC `Invalid` kind).
pub fn resolve_mint_permissions(
    preset: Option<&str>,
    full_access: Option<bool>,
) -> Result<Option<&'static [&'static str]>, String> {
    match (preset, full_access) {
        (Some(_), Some(true)) => Err("choose a preset or full access, not both".to_string()),
        (Some(name), _) => kasirmu_api::read_tiers::resolve_preset(name)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "unknown preset: {name} (expected one of {})",
                    kasirmu_api::read_tiers::PRESET_NAMES.join(", ")
                )
            }),
        (None, Some(true)) => Ok(None),
        (None, _) => Ok(Some(kasirmu_api::read_tiers::DASHBOARD_PRESET)),
    }
}

/// Mint an API token signed with the local secret, carrying
/// `permissions` as its scope claim (`None` = legacy, no claim).
///
/// `expiry_hours` is clamped to `1..=MAX_TOKEN_HOURS`. Callers
/// resolve the scope choice through [`resolve_mint_permissions`]
/// so the Stage A dashboard default and the explicit legacy
/// opt-in live in one place.
pub fn mint_token_scoped(
    secret: &str,
    label: &str,
    expiry_hours: Option<i64>,
    permissions: Option<&[&str]>,
) -> Result<kasirmu_api::auth::TokenResponse, String> {
    let hours = expiry_hours
        .unwrap_or(DEFAULT_TOKEN_HOURS)
        .clamp(1, MAX_TOKEN_HOURS);
    let label = if label.trim().is_empty() {
        "local-script"
    } else {
        label.trim()
    };
    let permissions: Option<Vec<String>> =
        permissions.map(|keys| keys.iter().map(|k| k.to_string()).collect());
    kasirmu_api::auth::create_token_full(
        label,
        Some(hours),
        None,
        None,
        permissions.as_deref(),
        Some(secret),
    )
    .map_err(|e| format!("minting local API token: {e}"))
}

/// Mint a legacy API token signed with the local secret.
///
/// The token carries no `permissions` claim — on this
/// loopback-only bind the operator is the tenant, so it is
/// full-read/full-write here; on the multi-tenant cloud mount
/// the same token is read-only (ADR-75). Master-data writes
/// still additionally require `X-Admin-Key: <secret>` (the
/// operator tier, D1). Kept for existing callers; the desktop
/// mint door goes through [`mint_token_scoped`] with
/// [`resolve_mint_permissions`], where legacy is the explicit
/// `full_access` opt-in rather than the default.
pub fn mint_token(
    secret: &str,
    label: &str,
    expiry_hours: Option<i64>,
) -> Result<kasirmu_api::auth::TokenResponse, String> {
    mint_token_scoped(secret, label, expiry_hours, None)
}

/// Named API key mount for [`start_with_audit_and_keys`] (ADR-87 D4):
/// where the authoritative key table lives (the GLOBAL database file)
/// and which store this server serves (the binding every key is
/// checked against, fail-closed).
#[derive(Debug, Clone)]
pub struct ApiKeyMount {
    /// Path to the global database file holding `api_keys`.
    pub global_db_path: PathBuf,
    /// Store this server serves; keys bound elsewhere refuse.
    pub store_id: String,
}

impl ApiKeyMount {
    /// Mount keys from the global DB file, bound to `store_id`.
    pub fn new(global_db_path: PathBuf, store_id: &str) -> Self {
        Self {
            global_db_path,
            store_id: store_id.to_string(),
        }
    }
}

/// [`kasirmu_api::api_key_auth::ApiKeyVerifier`] over the global DB's
/// [`api_keys::ApiKeyStore`], on its dedicated WAL connection. No
/// positive cache: every verify is one index seek, so revocation
/// lands on the next request (D4). Store failures fail closed as
/// `Unknown` — a broken key table grants nothing.
struct StoreApiKeyVerifier {
    store: Arc<api_keys::ApiKeyStore>,
}

impl kasirmu_api::api_key_auth::ApiKeyVerifier for StoreApiKeyVerifier {
    fn verify(
        &self,
        presented: &str,
        served_store_id: Option<&str>,
    ) -> kasirmu_api::api_key_auth::ApiKeyOutcome {
        use kasirmu_api::api_key_auth::ApiKeyOutcome;
        // Binding first, for every known outcome: a revoked/expired
        // key bound to another store answers WrongStore (wire:
        // invalid_token), never a code that oracles which store the
        // key belongs to. Unknown served store refuses every key.
        let bound_to_served = |store_id: &str| served_store_id == Some(store_id);
        match self.store.verify(presented, chrono::Utc::now()) {
            Ok(api_keys::VerifyOutcome::Valid(key)) if bound_to_served(&key.store_id) => {
                ApiKeyOutcome::Valid(kasirmu_api::api_key_auth::VerifiedApiKey {
                    key_id: key.id,
                    name: key.name,
                    permissions: key.permissions,
                })
            }
            Ok(api_keys::VerifyOutcome::Valid(_)) => ApiKeyOutcome::WrongStore,
            Ok(api_keys::VerifyOutcome::Revoked(id)) if bound_to_served(&id.store_id) => {
                ApiKeyOutcome::Revoked
            }
            Ok(api_keys::VerifyOutcome::Revoked(_)) => ApiKeyOutcome::WrongStore,
            Ok(api_keys::VerifyOutcome::Expired(id)) if bound_to_served(&id.store_id) => {
                ApiKeyOutcome::Expired
            }
            Ok(api_keys::VerifyOutcome::Expired(_)) => ApiKeyOutcome::WrongStore,
            Ok(api_keys::VerifyOutcome::Unknown) => ApiKeyOutcome::Unknown,
            Err(e) => {
                tracing::warn!(error = %e, "local API: API key verification failed; refusing");
                ApiKeyOutcome::Unknown
            }
        }
    }

    fn touch(&self, key_id: &str) {
        // Throttled inside the store; called off the request path by
        // the middleware, and a failure here never fails a request.
        if let Err(e) = self.store.touch_if_stale(key_id, chrono::Utc::now()) {
            tracing::warn!(error = %e, "local API: API key last_used touch failed");
        }
    }
}

/// Binds `127.0.0.1:port` and serve the `kasirmu-api` router until the
/// returned handle is stopped.
///
/// ⚠️ `LOCAL-API-UNAUDITED-START-01`: this entry point installs NO audit sink —
/// it is handed the store connection but not the store ID that a `StoreAuditSink`
/// row must carry, so there is nothing to attribute a write to. Writes served
/// through it leave no `audit_log` row. Prefer [`start_with_audit`] (the desktop
/// app does); this form exists for embedders and tests that do not need the
/// merchant-visible trail.
///
/// `port` 0 lets the OS choose (tests); the actual port is reported on
/// the handle. Binding is done BEFORE spawning so a port conflict
/// returns `Err` to the caller instead of dying in a background task.
pub async fn start(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    port: u16,
) -> Result<LocalApiHandle, String> {
    start_with_audit(db, db_path, image_dir, secret, port, None).await
}

/// [`start`] with the write-audit sink (the merchant-visible record of
/// API mutations; see [`StoreAuditSink`]). No API key mount: `kasir_`
/// bearers refuse as `invalid_token` on this form.
#[allow(clippy::too_many_arguments)]
pub async fn start_with_audit(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    port: u16,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
) -> Result<LocalApiHandle, String> {
    start_inner(db, db_path, image_dir, secret, port, audit, None).await
}

/// [`start_with_audit`] with named API keys accepted (ADR-87 D4): the
/// verifier opens the global DB at `keys.global_db_path` on its own
/// WAL connection and checks every key's binding against
/// `keys.store_id`, fail-closed. The desktop app uses this form;
/// opening the key store failing refuses the start rather than
/// serving a surface where keys silently do not work.
#[allow(clippy::too_many_arguments)]
pub async fn start_with_audit_and_keys(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    port: u16,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
) -> Result<LocalApiHandle, String> {
    start_inner(db, db_path, image_dir, secret, port, audit, Some(keys)).await
}

#[allow(clippy::too_many_arguments)]
async fn start_inner(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    port: u16,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: Option<ApiKeyMount>,
) -> Result<LocalApiHandle, String> {
    // LOCALAPI-EMPTY-SECRET-01: an EMPTY secret is not a weak secret, it is two
    // failures at once. `admin_key: Some("")` makes `admin_key_authorised` accept
    // a request whose `X-Admin-Key` header is empty, and `signing_secret` filters
    // the empty string out and signs with the public DEV fallback — so every token
    // this server would mint is forgeable by anyone who reads the repository.
    // No in-tree caller passes an empty secret (the desktop generates 32 OsRng
    // bytes), which is exactly why the guard belongs here: the failure is silent
    // and only a future embedder could reach it. Fail closed, before binding.
    if secret.trim().is_empty() {
        return Err(
            "refusing to start the local API with an empty secret: an empty admin key \
             authorises an empty X-Admin-Key header and the signing key would fall back \
             to the public development constant"
                .to_owned(),
        );
    }

    // Open the key store BEFORE binding: a mount that promises keys
    // but cannot read the global DB refuses to start (fail closed,
    // surfaced to the operator) instead of serving JWT-only silently.
    let api_keys = match keys {
        Some(mount) => {
            let store = api_keys::ApiKeyStore::open(&mount.global_db_path).map_err(|e| {
                format!(
                    "opening API key store at {}: {e}",
                    mount.global_db_path.display()
                )
            })?;
            Some(kasirmu_api::api_key_auth::ApiKeyAuth {
                verifier: Arc::new(StoreApiKeyVerifier {
                    store: Arc::new(store),
                }),
                served_store_id: Some(mount.store_id),
            })
        }
        None => None,
    };

    // Bind BEFORE building the router so the self-documenting
    // /api/openapi.json handler can advertise the actual port
    // (OS-chosen when 0).
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("binding 127.0.0.1:{port}: {e}"))?;
    let bound_port = listener
        .local_addr()
        .map_err(|e| format!("reading bound address: {e}"))?
        .port();

    let api_state = kasirmu_api::AppState {
        db,
        pg: None,
        // The per-install secret doubles as the operator admin key: token
        // minting over HTTP and master-data writes require X-Admin-Key.
        admin_key: Some(secret.clone()),
        // Cloned so the C34 boundary layer below can validate with the very
        // same secret the router's auth middleware uses.
        api_secret: secret.clone(),
        db_path: db_path.display().to_string(),
        port: bound_port,
        // Device credentials are a cloud-fleet provisioning concept; a
        // terminal secret must not become a local-API credential the
        // operator never minted (review MED-5).
        allow_terminal_credentials: false,
        // ADR-75/ADR-88 D4: loopback-only bind — the operator is the
        // tenant, so a legacy (unscoped) local token keeps full write
        // on this surface.
        surface: kasirmu_api::mount::MountSurface::Loopback,
        // Fail-closed: no browser origin may call the local API. Local
        // scripts (curl/Python/Node) do not send CORS preflights.
        cors_origins: Vec::new(),
        image_dir,
    };
    // Mirror serve()'s contract: the content-addressed image store must
    // exist before the image routes can write to it.
    std::fs::create_dir_all(&api_state.image_dir)
        .map_err(|e| format!("creating image dir {}: {e}", api_state.image_dir.display()))?;
    // The OpenAPI document (shared `x-oz-scope: "both"` operations
    // plus local-only `"local"` ones, ADR-87 D3) served locally —
    // scripts can discover the contract from the
    // running server instead of the repo docs. Built once with the
    // actual bound port and registered INSIDE router()'s layer scope
    // (review MED-4: routes appended to the returned Router escape the
    // CORS/security-headers/trace layers).
    let app = kasirmu_api::router_with_options(
        api_state,
        kasirmu_api::RouterOptions {
            openapi_json: Some(kasirmu_api::spec::local_spec(bound_port)),
            audit,
            api_keys,
            // This embedder layers its own loopback Host guard
            // outside the router (below); the parameterised guard
            // is the LAN embedder's (ADR-88 D5).
            host_allowlist: None,
            lan_tier: None,
            lan_rate_limiter: None,
        },
    )
    // C34: the embedded surface must not let a request write a tenant value
    // its OWN boot check will reject. Applied here (outside the router) so it
    // runs BEFORE the router's auth layer, which means it sees the request
    // even when the token is one the auth layer would accept - and it never
    // needs the router to expose its claims. See
    // [`reject_foreign_tenant_writes`] for why the claim is reachable and why
    // only writes are gated.
    .layer(axum::middleware::from_fn({
        let guard_secret = Arc::new(secret);
        move |req: axum::extract::Request, next: axum::middleware::Next| {
            let guard_secret = guard_secret.clone();
            async move { reject_foreign_tenant_writes(&guard_secret, req, next).await }
        }
    }))
    // C39: declare this surface single-tenant, so the shared token route
    // refuses a caller-supplied `tenant_id` instead of minting a token this
    // store can never honour.
    //
    // Order against the C34 guard is immaterial: `Router::layer` makes the
    // LAST call outermost, so this marker runs before the guard, and the two
    // are independent anyway - the guard reads the TENANT CLAIM off the
    // bearer token, the marker writes an extension the token route reads.
    .layer(axum::middleware::from_fn(reject_duplicate_idempotency_key))
    .layer(axum::middleware::from_fn(mark_single_tenant))
    // The guard is the OUTERMOST layer, so its refusal short-circuits before
    // the router's own security-headers layer runs and would otherwise be the
    // one response on this surface without them (the MED-4 finding: anything
    // outside the router's layer scope escapes it). Re-applying the SAME
    // public middleware here - rather than copying its header list - keeps one
    // definition of what those headers are; the insert is idempotent for every
    // response that already passed through the inner copy.
    // L2: refuse a request that reached this socket under a name the service is
    // not for (DNS rebinding). Layered OUTSIDE the router, so it runs before
    // routing; placed INSIDE the security-headers layer below so a refusal still
    // carries the same headers as every other response.
    .layer(axum::middleware::from_fn(reject_non_loopback_host))
    .layer(axum::middleware::from_fn(
        kasirmu_api::security_headers_middleware,
    ));

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        // Door limits (kasirmu_api::door): connection ceiling and a
        // header-read timeout axum::serve does not install — a local
        // process or a rebinding browser must not be able to park
        // unbounded half-open requests on the register. 128 connections
        // is far past any script fleet this surface serves; the router
        // itself sheds past 64 in-flight requests.
        let serve = kasirmu_api::door::serve_with_limits(
            listener,
            app,
            kasirmu_api::door::DoorLimits::new(128),
            async move {
                let _ = shutdown_rx.await;
            },
        );
        if let Err(e) = serve.await {
            tracing::error!(error = %e, "local API server exited with error");
        }
    });

    let base_url = format!("http://127.0.0.1:{bound_port}/api/v1");
    tracing::info!(port = bound_port, "local API server listening on loopback");
    Ok(LocalApiHandle {
        port: bound_port,
        base_url,
        store_id: None,
        shutdown: shutdown_tx,
        task,
    })
}

/// Wire status for the Settings UI — never carries the secret itself.
/// IPC DTO convention: camelCase on the wire (see `OfflineQueueSummaryDto`).
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalApiStatus {
    /// Whether the setting is on (persisted intent).
    pub enabled: bool,
    /// Whether a server is currently listening.
    pub running: bool,
    /// The configured port (from settings, even when not running).
    pub port: u16,
    /// Base URL when running.
    pub base_url: Option<String>,
    /// The store currently served (resolved: configured or primary).
    pub store_id: String,
}

/// Wire result of secret rotation: the resulting status plus how
/// many live named API keys the rotation revoked (ADR-87 D5 — the
/// count the confirm copy names, carried in the return since 4C
/// instead of only the log).
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalApiRotateResult {
    /// Status after rotation (restarted when it was running).
    pub status: LocalApiStatus,
    /// Live API keys this rotation transitioned to revoked.
    pub revoked_api_keys: u32,
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "e2e_adr87_tests.rs"]
mod e2e_adr87_tests;

#[cfg(test)]
#[path = "e2e_adr89_tests.rs"]
mod e2e_adr89_tests;

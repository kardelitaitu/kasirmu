//! kasir.mu Cloud Sync Server — headless binary (no Tauri, no WebView).
//!
//! Serves both the REST API (`kasirmu-api` routes) and sync-push/pull endpoints
//! on the same HTTP port. Run in production behind a reverse proxy.
//!
//! # Usage
//!
//! ```bash
//! OZ_DB_PATH=/data/kasir.db OZ_API_PORT=3099 kasirmu-cloud
//! ```
//!
//! # Environment variables
//!
//! | Variable | Default | Description |
//! |---|---|---|
//! | `OZ_DB_PATH` | `kasir.db` | Path to the SQLite database file |
//! | `OZ_API_PORT` | `3099` | HTTP server listen port |
//! | `OZ_ADMIN_KEY` | — | Admin key gating `POST /api/v1/tokens`, the admin surface (ADR sync-auth-hardening P2) and `GET /metrics` (M4: presented as `X-Admin-Key`, compared in constant time). **Required in every environment** (ADR-83): startup is refused without it, so the token mint is never open by accident. |
//! | `OZ_ALLOW_OPEN_MINT` | — | `1`/`true`/`on` waives the mandatory `OZ_ADMIN_KEY` for LOCAL DEVELOPMENT ONLY; each such boot logs an ERROR banner and `/health` reports `posture_ok:false`. `0`/`false`/empty do not waive. **The waiver does not publish metrics**: with no key configured `/metrics` fails closed (so Prometheus scrapes need the key even in a waived dev boot). |
//! | `OZ_ALLOW_RLS_UNENFORCED` | — | `1`/`true`/`on` waives the mandatory PostgreSQL tenant-isolation (RLS) posture for the cutover window or local development (`OZ_ALLOW_INERT_RLS` is the legacy alias). Logged at ERROR, reported on `/health`. |
//! | `OZ_ENFORCE_PLANS` | — | When `1`/`true`/`on`, sync requests from tenants on the `free` plan (or with no plan row) are rejected with `403 plan_required` (ADR sync-plan-gating). When unset, plan gating is off — dev mode keeps working as before. |
//! | `OZ_REDIRECT_ONLY` | — | Run in redirect-only mode (ADR #11). Requires `OZ_SYNC_REDIRECT_URL`. Skips DB, prune, metrics, API — only serves the migration redirect. |
//! | `OZ_SYNC_REDIRECT_URL` | — | New server URL for migration redirect. When set, all `/api/sync/*` requests return `{"error":"server_migrated","new_url":"<url>"}` with HTTP 421. |
//! | `OZ_WORKER_THREADS` | `2` | Tokio runtime worker threads (0 = logical CPU count, capped at 256). Tune higher for multi-tenant deployments under sustained sync load. |
//! | `RUST_LOG` | `info` | Log level filter (e.g. `debug`, `kasirmu_cloud=debug`) |

// serde_json's `json!` recurses once per key/value pair, and the OpenAPI
// spec's `paths` object is one long literal (exchange-rates endpoints,
// 2026-08-31, pushed it past the default 128).
#![recursion_limit = "512"]
// P2-6: the crate has no production `unsafe` — the only occurrences are
// `std::env::set_var`/`remove_var` calls in `db_tests.rs`, which are unsafe
// since Rust 2024 and are TEST-ONLY. A crate-level deny therefore holds for
// every shipping path, and that one test file opts out with its own
// `#![allow(unsafe_code)]` — the file-scoped precedent documented at
// `kasirmu-security/src/windows.rs:13`.
#![deny(unsafe_code)]

mod config;
mod conflict_resolution;
mod db;
mod email;
mod email_pg;
mod image_gc;
mod metrics;
mod midtrans_ledger;
mod openapi;
mod outbound_webhooks;
mod outbox;
mod payment_api;
mod prune;
mod quota_detector;
mod rate_limit;
mod redirect;
mod redis_backend;
mod shutdown;
mod sync_api;
mod sync_store;
mod webhooks;

use std::sync::Arc;
use std::time::Instant;

use axum::{Json, Router};
use foundation::time_verdict::{Boundary, deadline_verdict};
use rusqlite::Connection;
use serde::Serialize;
use tokio::sync::Mutex;
use tower::limit::ConcurrencyLimitLayer;
use tracing::info;

use crate::rate_limit::{RateLimiterState, start_rate_limit_cleanup};
use crate::sync_api::SyncState;

/// Short-TTL cache for the health endpoint's `sync_queue_depth` field.
///
/// The Docker healthcheck probes `/health` every 5 s, and each probe runs
/// `SELECT COUNT(*) FROM offline_queue WHERE status = 'pending'` — an
/// indexed scan that grows with the total queue size.  A 10 s cache means
/// consecutive probes within a burst reuse the same depth without hitting
/// the DB, while the `db_connected` ping stays live (the healthcheck's
/// primary purpose).
#[derive(Clone, Default)]
pub struct HealthDepthCache(Arc<Mutex<Option<(Instant, i64)>>>);

impl HealthDepthCache {
    const TTL: std::time::Duration = std::time::Duration::from_secs(10);

    async fn cached(&self) -> Option<i64> {
        let guard = self.0.lock().await;
        guard
            .as_ref()
            .filter(|(at, _)| {
                deadline_verdict(at.elapsed(), Self::TTL, Boundary::Exclusive).is_live()
            })
            .map(|(_, count)| *count)
    }

    async fn store(&self, depth: i64) {
        let mut guard = self.0.lock().await;
        *guard = Some((Instant::now(), depth));
    }
}

/// Shared application state for the cloud server.
///
/// Provides the database connection and any additional server-wide state.
#[derive(Clone)]
pub struct CloudServerState {
    /// Database connection wrapped for axum's `State` extractor.
    pub db: Arc<Mutex<Connection>>,
    /// Optional Postgres pool (Phase 1.2). `Some` on the Postgres branch;
    /// the health handler reads the sync queue from it instead of the
    /// (empty, in-memory) SQLite fallback.
    pub pg: Option<deadpool_postgres::Pool>,
    /// Instant captured at startup for uptime calculation.
    pub started_at: Instant,
    /// Short-TTL cache for the health endpoint's sync queue depth, so the
    /// Docker healthcheck's 5s probes don't each run a `COUNT(*)` scan.
    pub health_depth_cache: HealthDepthCache,
    /// P5-3: Stripe webhook signing secret (loaded from `STRIPE_WEBHOOK_SECRET` env var).
    pub stripe_webhook_secret: Option<String>,
    /// Stripe price ids that entitle Pro (`STRIPE_PRO_PRICE_IDS`); empty
    /// is fail-closed — subscription webhooks grant nothing.
    pub stripe_pro_price_ids: Vec<String>,
    /// P5-3: Square webhook signature key (loaded from `SQUARE_WEBHOOK_SIGNATURE_KEY` env var).
    pub square_webhook_signature_key: Option<String>,
    /// P5-3: Public Square webhook URL (loaded from `SQUARE_WEBHOOK_URL` env var).
    pub square_webhook_url: Option<String>,
    /// agents-1: Midtrans server key (loaded from `MIDTRANS_SERVER_KEY` env
    /// var). Platform-wide; doubles as the webhook recomputation secret.
    pub midtrans_server_key: Option<String>,
    /// agents-1: `MIDTRANS_SANDBOX` flag — steers only the charge endpoint.
    pub midtrans_sandbox: bool,
    /// Optional QRIS acquirer (`MIDTRANS_QRIS_ACQUIRER`), forwarded to the
    /// charge processor. `None` — the default — keeps the charge generic (no
    /// `qris.acquirer` on the wire). Process-wide and read once at startup,
    /// NOT a per-terminal setting; see
    /// `config::CloudServerConfig::midtrans_qris_acquirer` for the scope note.
    pub midtrans_qris_acquirer: Option<String>,
}

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_WORKER_THREADS_ENV: &str = "OZ_WORKER_THREADS";

/// Read the Tokio worker-thread count from `OZ_WORKER_THREADS`.
///
/// Defaults to 2 (the historical value, conservative for a cheap single
/// instance). `0` maps to the machine's logical CPU count
/// (`available_parallelism`). Values past [`MAX_WORKER_THREADS`] are
/// clamped with a warning: a typo with extra zeros must not make boot
/// try to spawn that many workers. Unparseable values fall back to 2
/// with a warning so a bad env var can never crash startup.
fn worker_threads_from_env() -> usize {
    parse_worker_threads(std::env::var(OZ_WORKER_THREADS_ENV))
}

/// Ceiling for `OZ_WORKER_THREADS`, past any real deployment of this
/// server; the intent behind a larger value ("many") is honoured up to
/// here and no further.
const MAX_WORKER_THREADS: usize = 256;

/// Pure parsing half of [`worker_threads_from_env`], split out so tests can
/// exercise the env semantics without mutating process env vars.
fn parse_worker_threads(raw: Result<String, std::env::VarError>) -> usize {
    match raw {
        Ok(v) => match v.trim().parse::<usize>() {
            Ok(0) => {
                std::thread::available_parallelism().map_or(2, |n| n.get().min(MAX_WORKER_THREADS))
            }
            Ok(n) if n > MAX_WORKER_THREADS => {
                tracing::warn!(
                    value = n,
                    cap = MAX_WORKER_THREADS,
                    "OZ_WORKER_THREADS exceeds the ceiling — clamping"
                );
                MAX_WORKER_THREADS
            }
            Ok(n) => n,
            Err(_) => {
                tracing::warn!(
                    value = %v,
                    "OZ_WORKER_THREADS is not a valid usize — falling back to 2"
                );
                2
            }
        },
        Err(_) => 2,
    }
}

/// Connect the optional Redis backend (ADR #43 D4).
///
/// Returns `Some(backend)` when `OZ_REDIS_URL` is set and reachable, and
/// `None` when the URL is unset, the connection was refused, or the URL is
/// malformed — in every `None` case the server keeps working with the
/// in-process snapshot cache and rate limiter (single-instance shape).
async fn connect_redis(url: Option<&str>) -> Option<crate::redis_backend::RedisBackend> {
    match url {
        Some(url) => match crate::redis_backend::RedisBackend::connect(url).await {
            Ok(Some(backend)) => Some(backend),
            Ok(None) => None, // unreachable — fallback logged by connect()
            Err(e) => {
                tracing::warn!(error = %e, "Redis disabled — falling back to in-process");
                None
            }
        },
        None => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let worker_threads = worker_threads_from_env();
    tracing::info!(worker_threads, "starting tokio multi-thread runtime");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()?;
    runtime.block_on(async_main())
}

async fn async_main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // ── tokio-console (RUSTFLAGS="--cfg tokio_unstable" + feature "console") ─
    // console-subscriber panics if tokio was not built with `tokio_unstable`,
    // so the init is gated on BOTH the feature and the cfg — `--all-features`
    // without RUSTFLAGS must not crash startup.
    #[cfg(all(feature = "console", tokio_unstable))]
    {
        console_subscriber::init();
        tracing::info!("tokio-console subscriber initialised");
    }
    #[cfg(not(all(feature = "console", tokio_unstable)))]
    {
        tracing::debug!(
            "tokio-console disabled — compile with `--features console` + RUSTFLAGS=\"--cfg tokio_unstable\" to enable"
        );
    }

    // ── Configuration ────────────────────────────────────────────────
    let config =
        config::CloudServerConfig::from_env().map_err(|e| format!("invalid configuration: {e}"))?;

    // ── Logging ──────────────────────────────────────────────────────
    match config.log_format {
        config::LogFormat::Json => {
            kasirmu_logging::try_init_json()
                .map_err(|e| format!("logging init_json failed: {e}"))?;
        }
        config::LogFormat::Plain => {
            kasirmu_logging::try_init().map_err(|e| format!("logging init failed: {e}"))?;
        }
    }

    // ── Security posture (ADR-83) ────────────────────────────────────
    // One ERROR line per waived control, on every boot. Silence means the
    // full posture. Logged here (not in config loading) because the tracing
    // subscriber is only installed above; a banner emitted before this point
    // would be dropped and the waiver would be invisible — the exact failure
    // ADR-83 exists to end.
    config.posture().report();

    // One line, presence only: which portable key derivation this process
    // picked. Emitted at boot because a re-keyed deployment is silent by
    // default, and the value itself is never read or logged here.
    if kasirmu_core::crypto::master_key_derivation_active() {
        tracing::warn!(
            "portable credential derivation: master-key path ACTIVE (see portable_derivation_uses_master_key on /health)"
        );
    }

    // ── Config validation (--validate-config skips the server) ───────
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--validate-config") {
        info!("running config validation only (--validate-config)");
        match kasirmu_core::config_validator::validate_config() {
            Ok(()) => {
                info!("all configuration checks passed");
                std::process::exit(0);
            }
            Err(errors) => {
                for err in &errors {
                    tracing::error!(%err, "configuration error");
                }
                eprintln!(
                    "Configuration validation failed with {} error(s):",
                    errors.len()
                );
                for err in &errors {
                    eprintln!("  • {err}");
                }
                std::process::exit(1);
            }
        }
    }

    // ── Startup config validation ───────────────────────────────────
    // Check critical env vars before the server starts. Failures are
    // logged as warnings (non-blocking) because the server may still
    // function with SQLite defaults if DATABASE_URL is misconfigured.
    if let Err(errors) = kasirmu_core::config_validator::validate_config() {
        for err in &errors {
            tracing::warn!(%err, "configuration warning");
        }
    }

    // ── Redirect-only mode (ADR #11) ──────────────────────────────────
    // When OZ_REDIRECT_ONLY is set, skip all infrastructure (DB, prune,
    // metrics, API) and run a minimal server that only returns the
    // migration redirect. This keeps the old VPS cheap during the
    // 15-30 day migration window.
    if config.redirect_only {
        info!("running in redirect-only mode (ADR #11)");
        let redirect_url = config
            .sync_redirect_url
            .clone()
            // SAFETY: redirect_only mode validates sync_redirect_url at
            // construction, so the URL is always present here — SAFETY.
            .expect("validated at construction");
        let redirect_router = Router::new()
            .fallback(|| async { axum::http::StatusCode::MISDIRECTED_REQUEST })
            .layer(axum::middleware::from_fn_with_state(
                Some(redirect_url),
                redirect::redirect_middleware,
            ));
        serve(redirect_router, config).await?;
        return Ok(());
    }

    // ── Database ─────────────────────────────────────────────────────
    // Supports both SQLite (OZ_DB_PATH) and PostgreSQL (DATABASE_URL).
    // SQLite is the default backend.
    info!("starting database connection (this may take up to 60s on first boot)...");
    let pool = db::DbPool::from_config(&config)
        .await
        .map_err(|e| format!("failed to initialise database: {e}"))?;
    info!("database connection established");

    match &pool {
        db::DbPool::Sqlite(conn) => {
            info!("running with SQLite backend");
            let state = CloudServerState {
                db: conn.clone(),
                pg: None,
                started_at: Instant::now(),
                health_depth_cache: HealthDepthCache::default(),
                stripe_webhook_secret: config.stripe_webhook_secret.clone(),
                square_webhook_signature_key: config.square_webhook_signature_key.clone(),
                square_webhook_url: config.square_webhook_url.clone(),
                midtrans_server_key: config.midtrans_server_key.clone(),
                midtrans_sandbox: config.midtrans_sandbox,
                midtrans_qris_acquirer: config.midtrans_qris_acquirer.clone(),
                stripe_pro_price_ids: config.stripe_pro_price_ids.clone(),
            };
            // Start the background prune loop (ADR #6 Q4 / P-1 Ledger Retention).
            prune::start_prune_loop(conn.clone());

            // M8: fix the per-tenant image quota ONCE, before the first
            // request. `OZ_IMAGE_QUOTA_BYTES` (default 256 MiB) is otherwise
            // resolved lazily on the first upload; doing it here keeps boot
            // log the authority on the active cap.
            let image_quota = kasirmu_api::routes::images::init_image_quota_from_env();
            info!(
                quota_bytes = image_quota,
                "per-tenant image upload quota fixed for this process"
            );

            // Start the background image GC loop (spec 0046b §3.4/§3.7) —
            // sweeps orphaned `image_refs` (refcount = 0, 24h grace) and
            // deletes the corresponding files from the image volume.
            image_gc::start_image_gc_loop(conn.clone(), kasirmu_api::image_dir_from_env());

            // P55-3: Start the scheduled report sender loop.
            email::start_report_sender_loop(conn.clone());

            // ADR #43 D7: outbox drainer for async email/webhook delivery.
            // The report sender now enqueues into the outbox; this task
            // drains pending entries and sends with retry/backoff.
            // Outbound webhooks (2026-09-03) share the same pipeline via
            // the `webhook` topic — dispatch routes by topic.
            outbox::start_drainer_sqlite(
                conn.clone(),
                &crate::outbound_webhooks::deliver_outbox_entry_sqlite,
            );

            // ADR #57 §2.4 (Option A): Server-side quota effect detector for
            // products and staff limits.
            quota_detector::start_quota_detector_loop_sqlite(conn.clone(), config.clone());

            // P8-1: Per-tenant rate limiter state + background cleanup.
            // ADR #43 D4: prefer the shared Redis token bucket when a
            // backend is configured; the in-process shards remain the
            // fallback.
            let rate_limiter = match connect_redis(config.redis_url.as_deref()).await {
                Some(redis) => RateLimiterState::with_redis(redis),
                None => RateLimiterState::new(),
            };
            start_rate_limit_cleanup(rate_limiter.clone());

            let app = build_router(state, rate_limiter, &config, None);
            serve(app, config).await?;
        }
        db::DbPool::Postgres(pg_pool) => {
            info!("running with PostgreSQL backend");
            // Tenant isolation: check once at boot whether the connection can
            // bypass row-level security. The generated schema enables RLS and
            // creates a tenant_isolation policy on every tenant table, but a
            // superuser - and the table owner, absent FORCE ROW LEVEL SECURITY -
            // bypasses those policies, which leaves them inert while looking
            // present. On a shared cloud database that means one tenant can read
            // another's rows, so a non-enforced posture is fatal in EVERY
            // environment (ADR-83 D2), not only under OZ_PRODUCTION=1, unless
            // OZ_ALLOW_RLS_UNENFORCED=1 says so out loud (see
            // report_rls_posture).
            report_rls_posture(pg_pool, config.allow_rls_unenforced)
                .await
                .map_err(|e| format!("startup rejected: {e}"))?;
            // The kasirmu-api REST handlers dispatch on `state.pg` (Some →
            // Postgres data layer, None → the SQLite `Store` path), so the
            // API layer reads/writes Postgres here. The in-memory SQLite is
            // only a never-touched fallback for handlers that were never
            // ported (health is PG-aware) — production data never lands in
            // it.
            let conn = db::DbPool::connect_sqlite_in_memory()
                .map_err(|e| format!("failed to create in-memory SQLite for API: {e}"))?;
            let state = CloudServerState {
                db: conn.sqlite_conn(),
                pg: Some(pg_pool.clone()),
                started_at: Instant::now(),
                health_depth_cache: HealthDepthCache::default(),
                stripe_webhook_secret: config.stripe_webhook_secret.clone(),
                square_webhook_signature_key: config.square_webhook_signature_key.clone(),
                square_webhook_url: config.square_webhook_url.clone(),
                midtrans_server_key: config.midtrans_server_key.clone(),
                midtrans_sandbox: config.midtrans_sandbox,
                midtrans_qris_acquirer: config.midtrans_qris_acquirer.clone(),
                stripe_pro_price_ids: config.stripe_pro_price_ids.clone(),
            };

            // P8-1: Per-tenant rate limiter state + background cleanup.
            let rate_limiter = match connect_redis(config.redis_url.as_deref()).await {
                Some(redis) => RateLimiterState::with_redis(redis),
                None => RateLimiterState::new(),
            };
            start_rate_limit_cleanup(rate_limiter.clone());

            // Phase 1.5: P-1 offline-queue retention on Postgres (the SQLite
            // prune loop does not run on this branch).
            prune::start_prune_loop_pg(pg_pool.clone());

            // Phase 1.5: scheduled report sender on Postgres (the SQLite
            // loop reads the same settings/analytics surface via rusqlite).
            email_pg::start_report_sender_loop_pg(pg_pool.clone());

            // Outbound webhooks: the PG outbox drainer (previously built
            // but unwired — email never uses the outbox on this branch).
            outbox::start_drainer_pg(
                pg_pool.clone(),
                &crate::outbound_webhooks::deliver_outbox_entry_pg,
            );

            // ADR #57 §2.4 (Option A): Server-side quota effect detector for
            // products and staff limits on PostgreSQL.
            quota_detector::start_quota_detector_loop_pg(pg_pool.clone(), config.clone());

            // M8: the image spine lives in Postgres on this branch, so both the
            // upload quota and the GC sweep must read it from THERE. The SQLite
            // image GC above is not started on this branch (its in-memory
            // connection is an empty fixture), which is why PG deployments used
            // to collect nothing.
            let image_quota = kasirmu_api::routes::images::init_image_quota_from_env();
            info!(
                quota_bytes = image_quota,
                "per-tenant image upload quota fixed for this process"
            );
            image_gc::start_image_gc_loop_pg(pg_pool.clone(), kasirmu_api::image_dir_from_env());

            let app = build_router(state, rate_limiter, &config, Some(pg_pool.clone()));
            serve(app, config).await?;
        }
    }
    Ok(())
}

/// Report the live PostgreSQL tenant-isolation posture at boot.
///
/// The posture is MANDATORY in every environment (ADR-83 D2), not only under
/// `OZ_PRODUCTION=1`: a run that cannot show the complete generated policy
/// set, RLS and FORCE on every expected table, and a role that cannot bypass
/// RLS, refuses to boot. Missing catalog evidence and an empty/incomplete
/// schema fail closed just like an observed bypass.
///
/// `OZ_ALLOW_RLS_UNENFORCED=1` (legacy alias `OZ_ALLOW_INERT_RLS=1`,
/// resolved into `config.allow_rls_unenforced`) is the explicit, loud escape
/// hatch for the cutover window: it is echoed at ERROR on every boot by
/// `config::Posture::report`, and again here when it actually relaxes a
/// refusal.
///
/// # Errors
///
/// Returns `Err` when RLS is not positively verified and the waiver is not
/// set.
async fn report_rls_posture(
    pool: &deadpool_postgres::Pool,
    allow_rls_unenforced: bool,
) -> Result<(), String> {
    let facts = match pool.get().await {
        Ok(client) => match crate::db::rls_facts(&client).await {
            Ok(facts) => facts,
            Err(e) => {
                let message =
                    format!("tenant-isolation posture unknown: could not read the catalog: {e}");
                if rls_evidence_is_fatal(false, allow_rls_unenforced) {
                    tracing::error!(error = %e, "{}; refusing startup", message);
                    return Err(message);
                }
                tracing::warn!(error = %e, "{}", message);
                if allow_rls_unenforced {
                    tracing::error!(
                        "OZ_ALLOW_RLS_UNENFORCED=1 is set — starting without verified tenant isolation"
                    );
                }
                return Ok(());
            }
        },
        Err(e) => {
            let message =
                format!("tenant-isolation posture unknown: no connection from the pool: {e}");
            if rls_evidence_is_fatal(false, allow_rls_unenforced) {
                tracing::error!(error = %e, "{}; refusing startup", message);
                return Err(message);
            }
            tracing::warn!(error = %e, "{}", message);
            if allow_rls_unenforced {
                tracing::error!(
                    "OZ_ALLOW_RLS_UNENFORCED=1 is set — starting without verified tenant isolation"
                );
            }
            return Ok(());
        }
    };

    let posture = crate::db::RlsPosture::from_facts(&facts);
    let message = posture.message(&facts.role);

    if posture.is_enforced() {
        info!(rls_posture = posture.as_str(), "{}", message);
        return Ok(());
    }

    // The tenant tables and RLS policies are a required part of the cloud
    // deployment. Anything other than a positive Enforced verdict is a failure
    // in production, including no policies and partial policy-set drift.
    // Report every non-enforced posture at ERROR with the measured counts.
    tracing::error!(
        rls_posture = posture.as_str(),
        role = %facts.role,
        forced_tables = facts.forced_tables,
        protected_tables = facts.protected_tables,
        "{}",
        message
    );

    // The decision is pure (rls_verdict_is_fatal); the branches below only
    // render it. Asked ONCE with the resolved waiver flag (read once by config
    // loading) so the hatch path stays reachable — an earlier shape folded
    // `allow_inert_rls()` into `fatal`, which made the "starting anyway"
    // branch below dead code (the hatch silently skipped the ERROR that is its
    // whole purpose).
    if !rls_verdict_is_fatal(posture, allow_rls_unenforced) {
        tracing::error!(
            rls_posture = posture.as_str(),
            "OZ_ALLOW_RLS_UNENFORCED=1 is set — starting anyway with tenant isolation NOT \
             enforced. Unset it once the FORCE ROW LEVEL SECURITY cutover has run."
        );
        return Ok(());
    }

    Err(format!(
        "tenant isolation is not positively verified (rls_posture={}, role={}, {}/{} protected tables FORCEd, {}/{} expected policies). \
         Startup requires all expected tenant policies, ENABLE ROW LEVEL SECURITY and FORCE ROW LEVEL SECURITY, \
         in every environment (ADR-83): run scripts/db/rls-cutover.sql, then \
         scripts/db/rls-cutover-force-remaining.sql, and confirm /health reports \"rls_posture\":\"enforced\". \
         OZ_ALLOW_RLS_UNENFORCED=1 is the explicit cutover-window override; it is logged at ERROR \
         and reported on /health.",
        posture.as_str(),
        facts.role,
        facts.forced_tables,
        facts.protected_tables,
        facts.expected_tables_present,
        crate::db::EXPECTED_RLS_TABLES.len()
    ))
}

/// Whether a non-enforced posture must refuse startup.
///
/// Pure so the policy table is unit-testable without a database — the same split
/// parse_worker_threads and RlsPosture::from_facts use. The waiver is resolved
/// ONCE, in config loading, and passed in as a plain bool; there is no second
/// environment read on any branch (see the module docs of
/// `config::Posture`).
///
/// The rule (ADR-83): only a positive `Enforced` verdict is acceptable, in
/// every environment; unknown evidence and every other posture fail closed
/// unless the operator explicitly accepted the weakening.
fn rls_verdict_is_fatal(posture: crate::db::RlsPosture, allow_rls_unenforced: bool) -> bool {
    !posture.is_enforced() && !allow_rls_unenforced
}

/// Whether missing catalog evidence must refuse startup.
///
/// The same waiver that softens a concrete non-enforced posture also softens an
/// unreadable catalog; otherwise a positive `Enforced` verdict is required.
fn rls_evidence_is_fatal(evidence_available: bool, allow_rls_unenforced: bool) -> bool {
    !evidence_available && !allow_rls_unenforced
}

/// Start the HTTP server on the configured port with graceful shutdown.
///
/// Listens for SIGTERM (Docker/K8s) or Ctrl+C. On receiving the signal:
/// 1. Stops accepting new connections
/// 2. Drains in-flight connections up to the door's drain deadline
/// 3. Logs the shutdown and exits cleanly, without an extra fixed delay
async fn serve(
    app: Router,
    config: config::CloudServerConfig,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    serve_with_shutdown(app, config, shutdown::shutdown_signal()).await
}

/// [`serve`] with the shutdown future injected, so tests can drive a real
/// bind/serve/shutdown cycle without sending the test process a signal.
///
/// Production binds every interface: the cloud server runs in a container
/// whose port the compose profile / platform publishes, and the door
/// limits below are what bound that exposure. The address choice stays
/// here, in the production entry point — [`serve_on`] takes it as a
/// parameter so tests can bind loopback only.
async fn serve_with_shutdown(
    app: Router,
    config: config::CloudServerConfig,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let bind_addr = format!("0.0.0.0:{}", config.port)
        .parse::<std::net::SocketAddr>()
        .map_err(|e| format!("invalid bind address: {e}"))?;
    serve_on(app, config, bind_addr, shutdown).await
}

/// [`serve_with_shutdown`] on an explicit bind address.
async fn serve_on(
    app: Router,
    config: config::CloudServerConfig,
    bind_addr: std::net::SocketAddr,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let port = config.port;

    // RUST-07: a port bind failure (e.g. port already in use) is a recoverable
    // operational error and now propagates to main instead of panicking.
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("failed to bind port {port}: {e}"))?;
    info!(port, "kasir.mu cloud server listening");

    // Door limits (kasirmu_api::door): connection ceiling with shedding
    // and a header-read timeout. `axum::serve` installs neither — hyper's
    // header timeout only runs with a timer it never sets — so a partial
    // header block could be held open indefinitely, one task per attempt,
    // on a port the production compose profile publishes directly. The
    // door loop also installs `ConnectInfo<SocketAddr>` on every request,
    // which the mint rate limiter reads to key on an unforgeable peer
    // address instead of a client-supplied header
    // (CLOUD-RATELIMIT-XFF-KEYED-01). 512 connections is past the
    // 200-400 terminal ceiling the sync limiter is sized for, with the
    // per-group request limits inside doing the finer accounting.
    kasirmu_api::door::serve_with_limits(
        listener,
        app,
        kasirmu_api::door::DoorLimits::new(512),
        shutdown,
    )
    .await
    .map_err(|e| format!("server exited with error: {e}"))?;

    // The door has already drained in-flight connections up to its drain
    // deadline before returning, so there is nothing left to wait for:
    // return now instead of sleeping a fixed extra period that only
    // delays process exit (and can outlive a supervisor's grace period,
    // turning this clean shutdown into a SIGKILL).
    info!("graceful shutdown complete");
    Ok(())
}

/// Build the combined router: REST API + sync endpoints.
/// Response from the health endpoint (P8-3: enhanced with DB ping and queue depth).
#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
    db: String,
    uptime_seconds: u64,
    /// Whether the database is reachable (actual ping, not static).
    db_connected: bool,
    /// Database ping latency in microseconds.
    db_latency_us: u64,
    /// Number of items in the sync queue with status `pending`, or -1 when the
    /// count could not be read. 0 is a real answer -- an idle but healthy queue --
    /// so an unreadable count must not borrow it.
    sync_queue_depth: i64,
    /// ISO-8601 timestamp of the most recent sync activity, or null.
    last_sync_at: Option<String>,
    /// Whether tenant isolation (PostgreSQL row-level security) is actually in
    /// force on the connection this process uses. One of the
    /// db::RlsPosture verdict ids ("enforced", "bypassed_by_superuser",
    /// "bypassed_by_owner_role", "partially_enforced",
    /// "no_protected_tables"), plus "not_applicable" on SQLite and "unknown"
    /// when the catalog could not be read.
    ///
    /// A report only: the policies are enabled on every table in
    /// `EXPECTED_RLS_TABLES` (31 today), but a superuser or a table owner
    /// bypasses them, so their presence is not the same claim as their effect.
    rls_posture: &'static str,
    /// Counts behind `rls_posture`, read on the same client as the ping.
    /// `None` on SQLite, or when the catalog read failed — the verdict already
    /// says which; these numbers explain it without a second query.
    rls_protected_tables: Option<u32>,
    /// Protected tables with FORCE ROW LEVEL SECURITY enabled.
    rls_forced_tables: Option<u32>,
    /// Protected tables the connection role holds SELECT on. Below
    /// `rls_protected_tables` means the posture reads `incomplete_policy_set`
    /// even though every policy exists.
    rls_granted_tables: Option<u32>,
    /// Which portable key derivation THIS process selected: true when the
    /// at-rest credential families derive through the master key, false when
    /// they derive through the legacy static path.
    ///
    /// A selection report only. It carries no value, no length and no digest
    /// of anything, and it is not a security assertion in either direction.
    /// Note what false does and does not mean: this process is not using a
    /// master key, which is NOT the claim that no such variable was set - a
    /// malformed value selects legacy for exactly the reason the derivation
    /// falls back.
    ///
    /// Publishable because the operator already controls the setting: knowing
    /// which path a running service chose discloses nothing they do not know,
    /// while its absence is what leaves them unable to explain why five
    /// credential families stopped decrypting.
    portable_derivation_uses_master_key: bool,

    /// Which at-rest master-key state the boot resolved (ADR-83, H1
    /// follow-up): `"valid"`, `"absent"` or `"malformed"`.
    ///
    /// The distinction `portable_derivation_uses_master_key` cannot make, and
    /// the reason H1's fix stayed half-visible: that bool is `false` both when
    /// no key is configured and when the configured key is unusable, so an
    /// operator could not tell "no key" from "broken key" before writes began
    /// failing. A malformed key now REFUSES the boot
    /// (`config::validate_master_key_posture`), so a running process reports
    /// only the first two — and this field is the boot decision's own answer,
    /// not a fresh read of the environment, so it cannot disagree with the gate
    /// that let the process start. A hand-built configuration that carries
    /// `malformed` also reports `posture_ok:false`.
    master_key_posture: &'static str,

    /// Whether this process booted at the FULL posture (ADR-83): true only
    /// when every mandatory control is at full strength, i.e. neither
    /// `open_mint_waived` nor `rls_unenforced_waived` is set.
    ///
    /// Additive to the existing payload so probes written before ADR-83 keep
    /// working. A false value means an escape hatch is active and the startup
    /// log carries one ERROR banner per weakened control.
    posture_ok: bool,
    /// `OZ_ALLOW_OPEN_MINT=1`: the process booted without `OZ_ADMIN_KEY`, so
    /// token minting, admin settings, plan changes and the outbound webhook
    /// registry are open. Local development only.
    open_mint_waived: bool,
    /// `OZ_ALLOW_RLS_UNENFORCED=1` (or the legacy `OZ_ALLOW_INERT_RLS=1`):
    /// the process booted with the mandatory PostgreSQL tenant-isolation
    /// posture waived. Read this together with `rls_posture` — the waiver
    /// says the gate was opened, `rls_posture` says what was actually found.
    rls_unenforced_waived: bool,
}

/// Request extension carrying the configured admin credential for the
/// `/metrics` gate (M4).
///
/// A dedicated extension rather than a field on [`CloudServerState`]: that
/// struct is built as a literal by ~20 sites (nearly all test fixtures), so a
/// new field would sweep files this change has no business touching. Inserted
/// once by `build_router_with_plan_cache`, absent everywhere else, so the
/// handler cannot disagree with the boot config.
#[derive(Clone)]
struct MetricsAdminKey(Option<String>);

/// Manual: the tuple holds the admin credential itself; a derived
/// Debug would print it into any stray `{:?}` log/panic. Presence
/// stays visible (`Some(<redacted>)` vs `None`) for boot diagnostics.
impl std::fmt::Debug for MetricsAdminKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(_) => f.write_str("MetricsAdminKey(Some(<redacted>))"),
            None => f.write_str("MetricsAdminKey(None)"),
        }
    }
}

/// Whether a `/metrics` request may proceed (M4).
///
/// Reuses the admin API's extractor —
/// `kasirmu_api::routes::tokens::admin_key_authorised` — which is the same
/// constant-time (HMAC + `subtle`) comparison behind every `X-Admin-Key`
/// route, rather than inventing a second scheme.
///
/// The `OZ_ALLOW_OPEN_MINT` waiver does NOT publish metrics: with no admin
/// key configured there is no credential to compare, so the answer is
/// `false`. The waiver is about the mint; a per-process waiver must not turn
/// the port into a public dump of tenant volumes.
fn metrics_authorised(headers: &axum::http::HeaderMap, admin_key: Option<&str>) -> bool {
    match admin_key {
        // Same second factor as the admin API, compared in constant time.
        Some(key) => kasirmu_api::routes::tokens::admin_key_authorised(headers, Some(key)),
        // Fail closed: a waiver means "no key configured", never "open".
        None => false,
    }
}

/// `GET /metrics` — Prometheus metrics endpoint.
///
/// Gated by the admin credential (`X-Admin-Key`) exactly like the admin API
/// (M4). Failure returns `401` with an EMPTY body: no reason and never the
/// presented value, so a probe cannot tell "missing" from "wrong" and nothing
/// about the credential is echoed.
async fn metrics_handler(
    headers: axum::http::HeaderMap,
    axum::extract::Extension(admin_key): axum::extract::Extension<MetricsAdminKey>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if !metrics_authorised(&headers, admin_key.0.as_deref()) {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    }
    crate::metrics::render_metrics_cached().into_response()
}

/// `GET /health` — public health check, no auth required.
///
/// Performs an actual DB ping, reports sync queue depth, last sync
/// timestamp, uptime, and the resolved security posture (ADR-83:
/// `posture_ok` plus the two waiver flags). Used by the Tauri app's
/// ConnectionStatus component and by Docker healthchecks.
///
/// All DB queries are performed in a single lock acquisition to
/// minimise contention with concurrent sync handlers (P8-3).
async fn health_handler(
    axum::extract::State(state): axum::extract::State<CloudServerState>,
    // The posture the process actually booted with, installed once by
    // `build_router` from the same config the boot decision used. Not read
    // from the environment here: /health must not be able to disagree with
    // the startup gate.
    axum::extract::Extension(posture): axum::extract::Extension<config::Posture>,
) -> Json<HealthResponse> {
    let uptime = state.started_at.elapsed().as_secs();

    // P8-3: all DB queries in a single lock acquisition. On the Postgres
    // branch the queue depth / last-sync are read from the real database
    // (the in-memory SQLite fallback is empty by design).
    type RlsCounts = (u32, u32, u32);
    let (
        db_connected,
        db_latency_us,
        sync_queue_depth,
        last_sync_at,
        db_kind,
        rls_posture,
        rls_counts,
    ) = if let Some(pool) = &state.pg {
        let db_start = std::time::Instant::now();
        // The health endpoint must fail fast under pool saturation:
        // the Docker healthcheck has its own --timeout=5s, so waiting
        // the full 5s builder wait_timeout here would let the
        // container be marked unhealthy during a burst. Bound the
        // health-path wait to 2s — a degraded "db_connected: false"
        // response is better than a container restart.
        let (connected, last, posture, counts): (
            bool,
            Option<String>,
            &'static str,
            Option<RlsCounts>,
        ) = match tokio::time::timeout(std::time::Duration::from_secs(2), pool.get()).await {
            Ok(Ok(client)) => {
                let last = client
                    .query_one(
                        "SELECT MAX(synced_at) FROM offline_queue \
                             WHERE synced_at IS NOT NULL",
                        &[],
                    )
                    .await
                    .map_or(None, |r| r.get::<_, Option<String>>(0));
                // Tenant-isolation posture, read on the SAME client the
                // ping just used — one checkout, no extra pool slot. A
                // catalog read that fails is reported as "unknown" rather
                // than degrading the health status: whether RLS is in
                // force and whether the DB answers are separate questions.
                let (posture, counts) = match crate::db::rls_facts(&client).await {
                    Ok(facts) => {
                        let posture = crate::db::RlsPosture::from_facts(&facts);
                        crate::metrics::record_rls_facts(&facts, posture.is_enforced());
                        (
                            posture.as_str(),
                            Some((
                                facts.protected_tables,
                                facts.forced_tables,
                                facts.granted_tables,
                            )),
                        )
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "could not read the tenant-isolation posture");
                        ("unknown", None)
                    }
                };
                (true, last, posture, counts)
            }
            // Timeout (2s guard) OR deadpool error → degraded health.
            Ok(Err(_)) => (false, None, "unknown", None),
            Err(_) => (false, None, "unknown", None),
        };
        let latency = db_start.elapsed().as_micros() as u64;

        // The queue-depth COUNT (indexed scan) is served from a 10s
        // cache — the healthcheck probes every 5s, so consecutive
        // probes reuse the same depth instead of re-scanning the
        // queue. The live DB ping above is what the healthcheck
        // actually needs; depth is informational. An unreadable count
        // is -1, never 0: 0 is the idle-healthy answer, and borrowing
        // it hides a stalled sync behind a green-looking number (the
        // SQLite arm below honours the same contract).
        let depth = match state.health_depth_cache.cached().await {
            Some(d) => d,
            None => {
                let fresh = if connected {
                    match tokio::time::timeout(std::time::Duration::from_secs(2), pool.get()).await
                    {
                        Ok(Ok(client)) => client
                            .query_one(
                                "SELECT COUNT(*) FROM offline_queue WHERE status = 'pending'",
                                &[],
                            )
                            .await
                            .map_or(-1, |r| r.get::<_, i64>(0)),
                        _ => -1,
                    }
                } else {
                    -1
                };
                state.health_depth_cache.store(fresh).await;
                fresh
            }
        };

        (connected, latency, depth, last, "postgres", posture, counts)
    } else {
        let db_start = std::time::Instant::now();
        let conn = state.db.lock().await;

        let ping_result = conn.query_row("SELECT 1", [], |_| Ok(()));
        let latency = db_start.elapsed().as_micros() as u64;
        let connected = ping_result.is_ok();

        // Same 10s depth cache on the SQLite branch. A count that could not
        // be read is reported as -1, NOT as 0: the field is `sync_queue_depth`,
        // and "0 pending items" is the answer an idle but healthy queue gives.
        // A failed COUNT therefore used to render as a healthy empty queue on
        // the very signal an operator watches for a stalled sync. The PG arm
        // above reports -1 the same way. -1 is the same "unknown" the
        // `rls_posture` field already uses, and the field is documented as a
        // report rather than a guarantee.
        let depth = match state.health_depth_cache.cached().await {
            Some(d) => d,
            None => {
                let fresh = conn
                    .query_row(
                        "SELECT COUNT(*) FROM offline_queue WHERE status = 'pending'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap_or(-1);
                state.health_depth_cache.store(fresh).await;
                fresh
            }
        };

        // Likewise for `last_sync_at`: null means "nothing has synced yet",
        // which is the correct answer for a fresh deployment and a lie for a
        // database we could not read. A broken read is reported as null AND
        // logged, so the value is not the only evidence.
        let last = conn
            .query_row(
                "SELECT MAX(synced_at) FROM offline_queue WHERE synced_at IS NOT NULL",
                [],
                |row| row.get::<_, Option<String>>(0),
            )
            .map_err(|e| {
                tracing::warn!(error = %e, "could not read the last sync timestamp");
            })
            .unwrap_or(None);

        // SQLite has no row-level security, so the question does not arise.
        (
            connected,
            latency,
            depth,
            last,
            "sqlite",
            "not_applicable",
            None,
        )
    };

    // P8-3: record health check Prometheus metrics.
    crate::metrics::HEALTH_CHECKS_TOTAL.inc();
    if !db_connected {
        crate::metrics::HEALTH_CHECK_FAILURES_TOTAL.inc();
    }
    crate::metrics::HEALTH_DB_LATENCY_MICROS.observe(db_latency_us as f64);

    Json(HealthResponse {
        status: if db_connected { "ok" } else { "degraded" },
        version: env!("CARGO_PKG_VERSION"),
        db: db_kind.into(),
        uptime_seconds: uptime,
        db_connected,
        db_latency_us,
        sync_queue_depth,
        last_sync_at,
        rls_posture,
        rls_protected_tables: rls_counts.map(|(protected, ..)| protected),
        rls_forced_tables: rls_counts.map(|(_, forced, ..)| forced),
        rls_granted_tables: rls_counts.map(|(.., granted)| granted),
        // Read per request, never cached: the answer describes the process
        // that is answering, and it costs one env read plus one hex decode.
        portable_derivation_uses_master_key: kasirmu_core::crypto::master_key_derivation_active(),
        // The boot-resolved master-key state, from the same extension the
        // boot gate used. A malformed key never reaches a served process.
        master_key_posture: posture.master_key_posture.as_str(),
        // ADR-83: the posture report an operator reads after setting a
        // deployment flag. Ops' check is `posture_ok: true` together with
        // `rls_posture: "enforced"`.
        posture_ok: posture.ok(),
        open_mint_waived: posture.open_mint_waived,
        rls_unenforced_waived: posture.rls_unenforced_waived,
    })
}

/// Build the combined router: REST API + sync endpoints + rate limiting.
///
/// `pg` is the optional Postgres pool for the sync data layer (Phase 1.2).
/// When set, push/pull/status/snapshot/plan read and write Postgres; when
/// `None`, the sync function keeps using the shared SQLite connection.
/// Longest incoming `x-request-id` honoured verbatim; longer values are
/// replaced with a generated id. Generous past a UUID (36) or any sane
/// correlation id a client mints.
const MAX_REQUEST_ID_LEN: usize = 128;

/// Request correlation ID middleware.
///
/// Reads incoming `x-request-id` header or generates a new UUID v7 if it
/// is missing, blank, or oversize (past [`MAX_REQUEST_ID_LEN`]: the id is
/// echoed into the response and stamped on log lines, so an unbounded
/// client-supplied value would be a log-amplification knob, and a blank
/// one would collide with every other blank-keyed request). Attaches the
/// ID to request headers and injects it into response headers for
/// end-to-end request traceability across POS client and server logs.
pub async fn request_id_middleware(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let req_id = request
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= MAX_REQUEST_ID_LEN)
        .map(|s| s.to_string())
        .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());

    if let Ok(val) = axum::http::HeaderValue::from_str(&req_id) {
        request.headers_mut().insert("x-request-id", val.clone());
    }

    let mut response = next.run(request).await;
    if let Ok(val) = axum::http::HeaderValue::from_str(&req_id) {
        response.headers_mut().insert("x-request-id", val);
    }
    response
}

/// Build the combined router: REST API + sync endpoints + rate limiting + correlation ID middleware.
///
/// `pg` is the optional Postgres pool for the sync data layer (Phase 1.2).
/// When set, push/pull/status/snapshot/plan read and write Postgres; when
/// `None`, the sync function keeps using the shared SQLite connection.
pub fn build_router(
    state: CloudServerState,
    rate_limiter: RateLimiterState,
    config: &config::CloudServerConfig,
    pg: Option<deadpool_postgres::Pool>,
) -> Router {
    build_router_with_plan_cache(state, rate_limiter, config, pg, None)
}

/// [`build_router`] with an explicit sync plan cache (O-H09).
///
/// `None` gives the production wiring: `sync_router` installs a default
/// [`crate::sync_store::PlanCache`]. `Some` exists for tests that change a
/// tenant's plan AFTER the router is built and must still observe it — a
/// default cache would legitimately keep serving the answer it just cached,
/// so such a test supplies a zero-TTL cache instead of the production one.
pub fn build_router_with_plan_cache(
    state: CloudServerState,
    rate_limiter: RateLimiterState,
    config: &config::CloudServerConfig,
    pg: Option<deadpool_postgres::Pool>,
    plan_cache: Option<Arc<crate::sync_store::PlanCache>>,
) -> Router {
    // CORS allowlist shared with the kasirmu-api router
    // (docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md
    // §11): documented defaults, overridable via OZ_CORS_ORIGINS.
    let cors_origins = kasirmu_api::cors_origins_from_env();
    let cors = kasirmu_api::build_cors(&cors_origins);

    // Build the kasirmu-api router (products, categories, sales, health, tokens).
    let api_state = kasirmu_api::AppState {
        db: state.db.clone(),
        // Phase 1.2: the REST handlers read/write Postgres on the cloud
        // branch instead of the in-memory SQLite fallback.
        pg: pg.clone(),
        // ADR sync-auth-hardening P2: gate token minting with the admin key
        // when configured; open in dev mode when unset.
        admin_key: config.admin_key.clone(),
        // `unwrap_or_default()` here yields "" only in NON-PRODUCTION, verified
        // rather than assumed: `config::validate_production` (`config.rs:442`,
        // called at `config.rs:238` while the config is built) refuses to load a
        // production config whose `OZ_API_SECRET` is unset or empty, and the
        // loader filters an empty env var to `None` first (`config.rs:231-232`),
        // so it cannot pass as a non-empty secret. `kasirmu-api`'s standalone
        // `serve()` has the mirror-image guard (`kasirmu-api/src/lib.rs:764`,
        // API-1). An empty secret therefore never reaches a production router;
        // in dev it is the intended no-JWT-signing mode.
        api_secret: config.api_secret.clone().unwrap_or_default(),
        allow_terminal_credentials: true,
        // ADR-75/ADR-88 D4: the cloud surface is multi-tenant, so a
        // legacy token (no `permissions` claim, e.g. minted by a
        // local door) is read-only here; writes need a scoped token
        // and `kasir_` keys are refused.
        surface: kasirmu_api::mount::MountSurface::Cloud,
        db_path: config.db_path.clone(),
        port: config.port,
        cors_origins: cors_origins.clone(),
        // Spec 0046b §3.4: content-addressed image store on the Northflank
        // volume (default `/data/images` in prod, `./data/images` in dev).
        image_dir: kasirmu_api::image_dir_from_env(),
    };
    let api_router = kasirmu_api::router(api_state);

    // P8-3: Rate-limit token minting per client IP. This needs its own clone
    // of the limiter because /api/v1/tokens runs BEFORE auth (it mints the
    // JWT), so the per-tenant limiter has no claims to key on.
    let token_rate_limiter = rate_limiter.clone();

    // Clone state for the health endpoint BEFORE SyncState::from consumes the original.
    let health_state = state.clone();

    // Build the sync router (push/pull endpoints) from sync_api module.
    // P8-1: Share the same RateLimiterState with the cleanup task.
    let mut sync_state = SyncState::from_with_rate_limiter(state.clone(), rate_limiter);
    sync_state.pg = pg;
    let sync_router = crate::sync_api::sync_router_with_floor(
        sync_state,
        config.enforce_plans,
        plan_cache,
        config.sync_min_app_version.clone(),
    );

    // Build the webhook router (unauthenticated — HMAC signature verification).
    let webhook_router = webhooks::webhooks_router(state.clone());

    // agents-1: Midtrans QRIS charge endpoint (JWT + per-tenant rate limit).
    // Built from a clone before any later consumer moves the state.
    let payment_router =
        payment_api::payment_router(payment_api::PaymentState::from(state.clone()));

    // Outbound webhook endpoint registry (admin-key gated). Built from a
    // clone BEFORE SyncState::from consumes the state.
    let outbound_router = outbound_webhooks::outbound_router(outbound_webhooks::OutboundState {
        db: state.db.clone(),
        pg: state.pg.clone(),
        admin_key: config.admin_key.clone(),
    });

    // P-2: Per-route-group concurrency limits prevent sync bursts
    // from starving the product/sales/health API routes.
    // API: 10 concurrent, sync: 40 concurrent. The queueing limits are
    // bounded by the whole-request deadline layered below — a queued
    // request that outlives it is cut with 408 instead of waiting
    // forever — and by the accept loop's connection ceiling.
    let api_router = api_router
        .layer(ConcurrencyLimitLayer::new(10))
        .layer(axum::middleware::from_fn(
            crate::rate_limit::token_rate_limit_middleware,
        ))
        .layer(axum::Extension(token_rate_limiter));
    let sync_router = sync_router.layer(ConcurrencyLimitLayer::new(40));

    // Wave5 network doors: the remaining groups had NO concurrency bound
    // at all — an unauthenticated flood on the webhook receivers (body
    // buffered before signature verification, by necessity) or the docs
    // routes could park unbounded tasks. Shed past a per-group ceiling
    // instead of queueing. The outbound registry additionally gets the
    // admin gate as middleware, so its credential is checked before the
    // create handler's Json extractor buffers a body (the in-handler
    // check stays as defence in depth).
    let webhook_router = webhook_router.layer(axum::middleware::from_fn_with_state(
        kasirmu_api::door::concurrency_semaphore(16),
        kasirmu_api::door::concurrency_shed_middleware,
    ));
    let payment_router = payment_router.layer(axum::middleware::from_fn_with_state(
        kasirmu_api::door::concurrency_semaphore(16),
        kasirmu_api::door::concurrency_shed_middleware,
    ));
    let outbound_router = outbound_router
        .layer(axum::middleware::from_fn_with_state(
            kasirmu_api::door::concurrency_semaphore(8),
            kasirmu_api::door::concurrency_shed_middleware,
        ))
        .layer(axum::middleware::from_fn_with_state(
            (
                kasirmu_api::mount::MountSurface::Cloud,
                config.admin_key.clone(),
            ),
            kasirmu_api::door::require_admin_middleware,
        ));

    // OpenAPI documentation routes — Swagger UI + Scalar + raw OpenAPI JSON.
    // Public and unauthenticated by design, so they get the same shed
    // ceiling as the other unauthenticated groups.
    let docs_router = Router::new()
        .route(
            "/api/openapi.json",
            axum::routing::get(openapi::openapi_json_handler),
        )
        .route("/api/docs", axum::routing::get(openapi::swagger_ui_handler))
        .route(
            "/api/docs/scalar",
            axum::routing::get(openapi::scalar_ui_handler),
        )
        .layer(axum::middleware::from_fn_with_state(
            kasirmu_api::door::concurrency_semaphore(16),
            kasirmu_api::door::concurrency_shed_middleware,
        ));

    // Ops routes: health is unauthenticated and does a DB ping per
    // request, metrics renders the registry. Both bounded; the ceiling
    // is far past any probe cadence.
    let ops_router = Router::new()
        .route("/health", axum::routing::get(health_handler))
        .route("/api/health", axum::routing::get(health_handler))
        .route("/metrics", axum::routing::get(metrics_handler))
        .with_state(health_state)
        .layer(axum::middleware::from_fn_with_state(
            kasirmu_api::door::concurrency_semaphore(16),
            kasirmu_api::door::concurrency_shed_middleware,
        ));

    Router::new()
        .merge(ops_router)
        .merge(docs_router)
        .merge(api_router)
        .merge(sync_router)
        .merge(webhook_router)
        .merge(payment_router)
        .merge(outbound_router)
        // ADR-83: the boot-resolved posture, for `GET /health`. Layered
        // after every route has been merged so the handler sees it on both
        // `/health` and `/api/health`.
        .layer(axum::Extension(config.posture()))
        // M4: the admin credential the `/metrics` gate compares against.
        // Layered after every route is merged, like the posture extension.
        .layer(axum::Extension(MetricsAdminKey(config.admin_key.clone())))
        .layer(axum::middleware::from_fn_with_state(
            config.sync_redirect_url.clone(),
            redirect::redirect_middleware,
        ))
        // Wave5 network doors, whole-router: pin the body cap the
        // extractors already effectively served (sync push batches are
        // client-capped at 64 KiB; 2 MiB is headroom) and cut any
        // request — body drip, queued concurrency wait, hung handler —
        // at the shared deadline. Inside CORS/security-headers/
        // request-id so refusals carry the same headers as any response.
        .layer(axum::extract::DefaultBodyLimit::max(
            kasirmu_api::door::MAX_REQUEST_BODY_BYTES,
        ))
        .layer(axum::middleware::from_fn_with_state(
            kasirmu_api::door::REQUEST_TIMEOUT,
            kasirmu_api::door::request_timeout_middleware,
        ))
        // NOTE: gzip compression is handled by Caddy (Caddyfile:104).
        // The Rust CompressionLayer was removed to save ~0.01 core CPU.
        .layer(cors)
        .layer(axum::middleware::from_fn(
            kasirmu_api::security_headers_middleware,
        ))
        .layer(axum::middleware::from_fn(request_id_middleware))
} // ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;

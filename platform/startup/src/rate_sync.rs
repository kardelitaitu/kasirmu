//! Exchange rate auto-sync daemon.
/*
last audited 25-07-26 by RSA-Agent (platform-startup slice B: rate_sync deep read)
crate: platform-startup | status: SAFE | lint: CLEAN
findings: exemplary — Frankfurter fetch with per-phase error capture into status; f64 rate to i64 millionths via documented fixed-point rounding with bounded-range safety rationale; RUST-07 poison recovery on both DB phases; spawn_blocking isolation with join-error handling; watch-channel graceful shutdown; per-rate upsert failure warns and continues; settings re-read per tick (no restart needed)
next: none | perf: blocking DB work off the async runtime
*/
//!
//! A background task that periodically fetches exchange rates from the
//! Frankfurter public API (`https://api.frankfurter.app`) and stores them
//! in the `exchange_rates` table using [`modules_currency::repository::CurrencyRepository::upsert_exchange_rate`].
//!
//! # Wiring status: started by both shells (2026-09-29)
//!
//! **The daemon now has callers.** Before this, `grep -rn init_rate_sync` over
//! every `*.rs` in the tree returned exactly one hit — its own definition — and
//! `ui/src` had zero hits for any rate-sync control, so it was unreachable from
//! both ends: nothing started it and nothing configured it. As of 2026-09-29:
//!
//! - **Backend:** each Tauri shell's `setup` closure starts it via
//!   `platform_startup::spawn_once("rate-sync", …)` → [`init_rate_sync_at`](crate::init_rate_sync_at) with
//!   the shared `AppState` connection (`apps/desktop-tauri/src/lib.rs`,
//!   `apps/mobile-tauri/src/lib.rs`). The cloud server deliberately does not:
//!   rates are a per-store client concern. (The wrapper takes a
//!   `&Path` and opens its own connection, which is the only call shape
//!   the shells can build from a `setup` closure.)
//! - **Frontend:** the currency screen's auto-sync toggle writes
//!   `rate_sync.enabled`.
//! - **Cycle order changed with the wiring:** the daemon now TICKS FIRST and
//!   sleeps after, and re-reads `rate_sync.enabled` + `rate_sync.interval` every
//!   cycle, so enabling takes effect on the next round (≤ 5 min while disabled)
//!   instead of never / after a full interval.
//!
//! Starting it is still inert until `rate_sync.enabled` is on: the default is
//! `"0"`, and `run_tick` re-checks the setting before any network call, so an
//! install that never touches the toggle never fetches anything.
//!
//! Retiring rate-sync would still not be a deletion of dead code — it would
//! take this module, four settings keys, eight typed accessors and roughly
//! fourteen test functions together.

use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use modules_currency::repository::CurrencyRepository;
use serde::Deserialize;
use tokio::sync::{Mutex, Notify, RwLock, watch};
use tracing;

/// A reference to a shared DB connection, used by the daemon to create
/// temporary [`CurrencyRepository`] instances inside `spawn_blocking` closures.
pub type DbConnection = Arc<std::sync::Mutex<rusqlite::Connection>>;

/// Fixed-point scale from `f64` API rate to `i64` millionths for the
/// `exchange_rates.rate_millionths` column. `1.0` decimal rate = 1_000_000.
/// `6` decimals is sufficient for every fixture in the test suite
/// including the `0.00025` (JPY→KWD) extreme.
const RATE_SCALE: f64 = 1_000_000.0;

/// Upper bound on the Frankfurter response body. A real answer is a
/// few kilobytes (~30 rates); the cap stops a broken or hostile
/// endpoint streaming arbitrary bytes into memory inside the client
/// timeout, which bounds time but not size.
const MAX_RATE_RESPONSE_BYTES: usize = 1024 * 1024;

/// Convert an untrusted `f64` API rate to fixed-point `rate_millionths`.
///
/// Returns `None` for values that must never reach the repository:
/// non-finite (NaN/±inf), non-positive, magnitudes at or above `1e10`
/// (the bare `as i64` cast *saturates* to `i64::MAX`, which then passes
/// the repo's `> 0` validation and persists a garbage rate), and rates
/// below the fixed-point resolution that would round to zero. Legitimate
/// FX rates sit far inside the bound — the largest real-world pair is
/// ~10^4 per unit.
fn rate_to_millionths(rate: f64) -> Option<i64> {
    if !rate.is_finite() || rate <= 0.0 || rate >= 1e10 {
        return None;
    }
    let scaled = (rate * RATE_SCALE).round();
    if scaled < 1.0 {
        return None;
    }
    // 0 < scaled < 1e16 — far inside the i64 range, so the cast cannot
    // saturate or truncate.
    #[allow(clippy::cast_possible_truncation)]
    Some(scaled as i64)
}

/// Snapshot of the daemon's current state.
#[derive(Debug, Clone, Default)]
pub struct RateSyncStatus {
    /// Whether the daemon is currently running.
    pub running: bool,
    /// ISO-8601 timestamp of the last completed sync cycle.
    pub last_sync_at: Option<String>,
    /// Number of rates updated in the last cycle.
    pub rates_updated: usize,
    /// Base currency used in the last cycle.
    pub base_currency: String,
    /// Error message from the last cycle, if any.
    pub last_error: Option<String>,
}

/// Response shape from the Frankfurter API.
#[derive(Debug, Deserialize)]
struct FrankfurterResponse {
    amount: f64,
    base: String,
    date: String,
    rates: HashMap<String, f64>,
}

/// Production base URL of the Frankfurter API.
///
/// `run_tick` takes this as a parameter so tests can point the enabled
/// tick at a loopback stub instead of the real service; production
/// callers always pass this constant, so behaviour is unchanged.
const FRANKFURTER_API_BASE_URL: &str = "https://api.frankfurter.app";

/// Default interval between sync cycles (6 hours).
const DEFAULT_SYNC_INTERVAL_MINUTES: u64 = 360;

/// Delay between cycles while `rate_sync.enabled` is off.
///
/// The daemon runs even when disabled so an operator who flips the toggle in
/// the UI gets their first sync within minutes — but it polls cheaply: one
/// settings read, no network call (`run_tick` returns before fetching).
const DISABLED_POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Lower clamp for `rate_sync.interval` (minutes).
///
/// The value is an operator-editable settings row, so it is untrusted input:
/// a `0` would turn the loop into a hot fetch loop against a third-party API,
/// and a negative cannot be parsed. Clamped rather than rejected — a too-small
/// setting still syncs, just at the floor.
const MIN_SYNC_INTERVAL_MINUTES: u64 = 5;

/// Upper clamp for `rate_sync.interval` (minutes) — one day.
const MAX_SYNC_INTERVAL_MINUTES: u64 = 24 * 60;

/// Map a client-builder result to the daemon's client: success
/// keeps the bounded client, failure is `None` (the daemon does
/// not start). The old plain-`Client::new()` fallback was unbounded,
/// proxy-honouring and redirect-following; even against the fixed
/// https rates endpoint, `Policy::none()` costs nothing (the API
/// answers directly) and keeps a 3xx from re-aiming the fetch.
/// Split out so the failure arm is testable without breaking TLS.
fn finish_rate_http_client<E: std::fmt::Display>(
    built: Result<reqwest::Client, E>,
) -> Option<reqwest::Client> {
    built
        .map_err(|e| {
            tracing::error!(
                error = %e,
                "could not build bounded HTTP client for rate sync; daemon not started"
            );
        })
        .ok()
}

/// A background task that periodically fetches exchange rates from the
/// Frankfurter public API and stores them in the database.
///
/// Settings are read from the database on every tick, so configuration
/// changes take effect on the next cycle without restarting.
pub struct RateSyncDaemon {
    interval: Duration,
    status: Arc<RwLock<RateSyncStatus>>,
    shutdown_tx: Arc<Mutex<Option<watch::Sender<bool>>>>,
    start_gate: Arc<Mutex<()>>,
    stopping: Arc<AtomicBool>,
    worker_done: Arc<Notify>,
}

impl RateSyncDaemon {
    /// Create a new rate sync daemon with the default interval (6 hours).
    pub fn new() -> Self {
        Self {
            interval: Duration::from_secs(DEFAULT_SYNC_INTERVAL_MINUTES * 60),
            status: Arc::new(RwLock::new(RateSyncStatus::default())),
            shutdown_tx: Arc::new(Mutex::new(None)),
            start_gate: Arc::new(Mutex::new(())),
            stopping: Arc::new(AtomicBool::new(false)),
            worker_done: Arc::new(Notify::new()),
        }
    }

    /// Create a new rate sync daemon with a custom interval.
    pub fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            status: Arc::new(RwLock::new(RateSyncStatus::default())),
            shutdown_tx: Arc::new(Mutex::new(None)),
            start_gate: Arc::new(Mutex::new(())),
            stopping: Arc::new(AtomicBool::new(false)),
            worker_done: Arc::new(Notify::new()),
        }
    }

    /// Start the background rate sync daemon.
    ///
    /// Spawns a `tokio` task that periodically:
    /// 1. Reads settings from the DB (blocking)
    /// 2. Fetches rates from the Frankfurter API (async)
    /// 3. Stores rates in the DB (blocking)
    ///
    /// If the daemon is already running, this is a no-op.
    pub async fn start(&self, db: DbConnection) {
        loop {
            let _start_guard = self.start_gate.lock().await;
            if !self.stopping.load(Ordering::Acquire) {
                break;
            }
            drop(_start_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
            tokio::task::yield_now().await;
        }
        let _start_guard = self.start_gate.lock().await;
        if self.is_running().await {
            tracing::warn!("rate sync daemon is already running");
            return;
        }

        let (tx, rx) = watch::channel(false);
        // The worker holds its own sender clone, like the sync daemons:
        // the shells start this daemon through `init_rate_sync_at`, which
        // discards the handle, so a sender living only in the handle
        // would drop at once and `changed()` would read as shutdown
        // after the first tick. `stop()` still ends the worker by
        // sending `true` on this same channel through the slot.
        let own_shutdown = tx.clone();
        *self.shutdown_tx.lock().await = Some(tx);

        let daemon_status = Arc::clone(&self.status);
        let worker_done = Arc::clone(&self.worker_done);
        let stopping = Arc::clone(&self.stopping);

        {
            let mut s = daemon_status.write().await;
            s.running = true;
            s.last_error = None;
        }

        // COR-31: was a bare Client::new(), which has no timeout. In a
        // daemon this is worse than a hang in a request path, not better:
        // run_tick never returns, the loop never reaches the next tick, and
        // daemon_status.running stays true — so rate sync silently stops
        // updating while still reporting itself healthy. Small JSON GETs to
        // a rates API, so 10s connect / 30s total, matching the convention
        // used elsewhere for non-bulk calls.
        let Some(http_client) = finish_rate_http_client(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build(),
        ) else {
            let mut s = daemon_status.write().await;
            s.running = false;
            s.last_error = Some("could not build HTTP client".into());
            return;
        };
        let fallback_interval = self.interval;

        tokio::spawn(async move {
            let _own_shutdown = own_shutdown;
            let mut rx = rx;

            tracing::info!("rate sync daemon started");

            // TICK FIRST, THEN SLEEP — and re-read the cycle delay every round.
            // The old order slept a full interval before the first tick, so an
            // install that had just enabled the setting waited six hours (the
            // default) for its first fetch, and `rate_sync.interval` was read
            // inside `run_tick` and then discarded. `next_cycle_delay` does the
            // read now: disabled → the short poll above, enabled → the configured
            // interval, unreadable → the constructor's interval. Enabling,
            // disabling and retuning therefore all take effect without a restart.
            loop {
                Self::run_tick(&db, &daemon_status, &http_client, FRANKFURTER_API_BASE_URL).await;

                let delay = Self::next_cycle_delay(&db, fallback_interval).await;
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    res = rx.changed() => {
                        if res.is_err() || *rx.borrow() {
                            tracing::info!("rate sync daemon shutting down");
                            break;
                        }
                    }
                }
            }

            let mut s = daemon_status.write().await;
            s.running = false;
            worker_done.notify_waiters();
            stopping.store(false, Ordering::Release);
        });
    }

    /// How long to wait before the next cycle, read fresh from settings each round.
    ///
    /// See the note at the call site: this is where `rate_sync.enabled` and
    /// `rate_sync.interval` are honoured. `fallback` is the interval the daemon
    /// was constructed with, used when the row is absent, unparsable, or when
    /// the settings read itself panics (recovered via `spawn_blocking`'s join
    /// error — a daemon that cannot read its own config must keep its last
    /// known cadence, not stop syncing or spin).
    async fn next_cycle_delay(db: &DbConnection, fallback: Duration) -> Duration {
        let db_clone = db.clone();
        match tokio::task::spawn_blocking(move || {
            // RUST-07: recover from a poisoned lock by reusing the guard.
            let conn = db_clone.lock().unwrap_or_else(|e| e.into_inner());
            let enabled =
                kasirmu_core::settings::Settings::is_rate_sync_enabled(&conn).unwrap_or(false);
            // Read the persisted row directly so the daemon's defensive clamp
            // handles out-of-range values instead of the typed accessor rejecting
            // them before they reach it.
            let minutes = match platform_core::settings::Settings::get(
                &conn,
                platform_core::settings::keys::RATE_SYNC_INTERVAL,
            ) {
                Ok(Some(raw)) => raw.trim().parse::<u64>().ok(),
                Ok(None) => Some(DEFAULT_SYNC_INTERVAL_MINUTES),
                Err(_) => None,
            };
            (enabled, minutes)
        })
        .await
        {
            Ok((false, _)) => DISABLED_POLL_INTERVAL,
            Ok((true, Some(minutes))) => Duration::from_secs(
                minutes.clamp(MIN_SYNC_INTERVAL_MINUTES, MAX_SYNC_INTERVAL_MINUTES) * 60,
            ),
            Ok((true, None)) => fallback,
            Err(join_err) => {
                tracing::error!(
                    error = %join_err,
                    "rate sync: cycle-delay settings read panicked; keeping the built-in interval"
                );
                fallback
            }
        }
    }

    /// One sync cycle. `api_base_url` is [`FRANKFURTER_API_BASE_URL`] in
    /// production; tests pass a loopback stub (see the constant).
    async fn run_tick(
        db: &DbConnection,
        daemon_status: &Arc<RwLock<RateSyncStatus>>,
        client: &reqwest::Client,
        api_base_url: &str,
    ) {
        let db_clone = db.clone();
        let (enabled, base_currency) = match tokio::task::spawn_blocking(move || {
            // RUST-07: recover from a poisoned lock by reusing the guard
            // (the Connection itself is still usable) instead of panicking.
            let conn = db_clone.lock().unwrap_or_else(|e| e.into_inner());
            let enabled =
                kasirmu_core::settings::Settings::is_rate_sync_enabled(&conn).unwrap_or(false);
            let base = kasirmu_core::settings::Settings::get_rate_sync_base_currency(&conn)
                .unwrap_or_else(|_| "USD".into());
            (enabled, base)
        })
        .await
        {
            Ok(v) => v,
            Err(join_err) => {
                let msg = format!("rate sync settings read panicked: {join_err}");
                tracing::error!(error = %msg, "rate sync read phase failed");
                let mut s = daemon_status.write().await;
                s.last_sync_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                s.last_error = Some(msg);
                s.rates_updated = 0;
                return;
            }
        };

        // Update status with base currency
        {
            let mut s = daemon_status.write().await;
            s.base_currency = base_currency.clone();
        }

        if !enabled {
            tracing::debug!("rate sync is disabled, skipping cycle");
            return;
        }

        // Fetch rates from the API (Frankfurter in production).
        let url = format!("{api_base_url}/latest?from={base_currency}");
        let mut resp = match client.get(&url).send().await {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("HTTP request failed: {e}");
                tracing::error!(error = ?err_msg, "rate sync fetch failed");
                let mut s = daemon_status.write().await;
                s.last_sync_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                s.last_error = Some(err_msg);
                s.rates_updated = 0;
                return;
            }
        };

        // A non-2xx answer is a failed fetch, whatever its body holds:
        // a 500 from a caching layer can serve a stale rates-shaped
        // body, and the no-redirect client surfaces a 3xx with its
        // body intact. Parsing either as rates would overwrite good
        // stored rates and clear the recorded error, reporting a healthy
        // sync that never happened. Refuse before parsing.
        if !resp.status().is_success() {
            let err_msg = format!("HTTP request failed: status {}", resp.status());
            tracing::error!(error = ?err_msg, "rate sync fetch refused");
            let mut s = daemon_status.write().await;
            s.last_sync_at =
                Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            s.last_error = Some(err_msg);
            s.rates_updated = 0;
            return;
        }

        // Bounded body read: `resp.json()` would buffer however many
        // bytes the endpoint streams. Read in chunks and refuse past
        // the cap before any of it is parsed or stored.
        let mut body: Vec<u8> = Vec::new();
        let body_result: Result<(), String> = loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if body.len() + chunk.len() > MAX_RATE_RESPONSE_BYTES {
                        break Err(format!(
                            "rate sync response too large: exceeds {MAX_RATE_RESPONSE_BYTES} bytes"
                        ));
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break Ok(()),
                Err(e) => break Err(format!("HTTP request failed: {e}")),
            }
        };
        if let Err(err_msg) = body_result {
            tracing::error!(error = ?err_msg, "rate sync fetch refused");
            let mut s = daemon_status.write().await;
            s.last_sync_at =
                Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            s.last_error = Some(err_msg);
            s.rates_updated = 0;
            return;
        }

        let parsed: FrankfurterResponse = match serde_json::from_slice(&body) {
            Ok(p) => p,
            Err(e) => {
                let err_msg = format!("JSON parse failed: {e}");
                tracing::error!(error = ?err_msg, "rate sync parse failed");
                let mut s = daemon_status.write().await;
                s.last_sync_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                s.last_error = Some(err_msg);
                s.rates_updated = 0;
                return;
            }
        };

        // The response must answer the request that was sent: no
        // `amount` parameter goes out, so rates are per 1 unit of
        // `base_currency`. A different amount means every rate is
        // scaled by that amount and storing it as a per-unit rate
        // persists a wrong-money conversion; a different base means
        // the requested base was not updated, however the rows would
        // be labelled. Refuse the whole response, like a parse failure.
        if parsed.amount != 1.0
            || !parsed
                .base
                .trim()
                .eq_ignore_ascii_case(base_currency.trim())
        {
            let msg = format!(
                "Frankfurter response mismatch: amount {} base {:?}, \
                 expected amount 1 base {:?}",
                parsed.amount, parsed.base, base_currency
            );
            tracing::error!(error = %msg, "rate sync response refused");
            let mut s = daemon_status.write().await;
            s.last_sync_at =
                Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            s.last_error = Some(msg);
            s.rates_updated = 0;
            return;
        }

        // A future-dated response must never be stored: latest-rate
        // selection orders by effective_date descending, so one
        // future row becomes the effective rate indefinitely and
        // every later legitimate sync inserts earlier dates that
        // never win again — rates frozen at the bad values while
        // each cycle reports success. The Frankfurter date is the
        // ECB reference date and is never in the future; one day of
        // slack covers timezone edges. An unparsable date is left to
        // the repository, whose per-rate refusals surface through
        // the zero-stored error below.
        if let Ok(effective) = chrono::NaiveDate::parse_from_str(parsed.date.trim(), "%Y-%m-%d") {
            let latest_legitimate = chrono::Utc::now().date_naive() + chrono::Duration::days(1);
            if effective > latest_legitimate {
                let msg = format!(
                    "Frankfurter response refused: future effective date {}",
                    parsed.date
                );
                tracing::error!(error = %msg, "rate sync response refused");
                let mut s = daemon_status.write().await;
                s.last_sync_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                s.last_error = Some(msg);
                s.rates_updated = 0;
                return;
            }
        }

        // Target codes must be unique after the repository's
        // normalization (trim + uppercase): "EUR" and "eur" are two
        // different values for the same stored pair, and HashMap
        // iteration order would pick the winner nondeterministically
        // while rates_updated counted both. An ambiguous response is
        // refused whole, like an amount/base mismatch.
        {
            let mut seen = std::collections::HashSet::new();
            let duplicate = parsed
                .rates
                .keys()
                .map(|code| code.trim().to_uppercase())
                .find(|code| !seen.insert(code.clone()));
            if let Some(code) = duplicate {
                let msg = format!(
                    "Frankfurter response refused: duplicate rate for {code} after normalization"
                );
                tracing::error!(error = %msg, "rate sync response refused");
                let mut s = daemon_status.write().await;
                s.last_sync_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                s.last_error = Some(msg);
                s.rates_updated = 0;
                return;
            }
        }

        // All rates returned are FROM base_currency TO target_currency
        let effective_date = parsed.date.clone();
        let source = "auto-sync";
        let rates = parsed.rates.clone();
        let count = rates.len();
        let base = parsed.base.clone();

        // Store rates in the DB (blocking)
        let db_clone = db.clone();
        let base_inner = base.clone();
        let date_inner = effective_date.clone();
        let result = tokio::task::spawn_blocking(move || {
            // RUST-07: recover from a poisoned lock by reusing the guard
            // (the Connection itself is still usable) instead of panicking.
            let conn = db_clone.lock().unwrap_or_else(|e| e.into_inner());
            let repo = CurrencyRepository::new(&conn);
            let mut updated = 0usize;
            for (to_currency, rate) in &rates {
                // The Frankfurter API returns `f64` rates. Conversion to
                // `i64` millionths goes through `rate_to_millionths`,
                // which rejects non-finite, non-positive, sub-resolution,
                // and absurd-magnitude values outright — an untrusted
                // response can no longer saturate the cast into a
                // "valid" i64::MAX rate.
                let Some(rate_millionths) = rate_to_millionths(*rate) else {
                    tracing::warn!(
                        from = %base_inner,
                        to = %to_currency,
                        rate = %rate,
                        "rejected out-of-range API exchange rate"
                    );
                    continue;
                };
                if let Err(e) = repo.upsert_exchange_rate(
                    &base_inner,
                    to_currency,
                    rate_millionths,
                    source,
                    &date_inner,
                ) {
                    tracing::warn!(
                        from = %base_inner,
                        to = %to_currency,
                        error = %e,
                        "failed to upsert exchange rate"
                    );
                } else {
                    updated += 1;
                }
            }
            updated
        })
        .await
        .unwrap_or_else(|join_err| {
            tracing::error!(
                error = %join_err,
                "rate sync: rate storage spawn_blocking panicked"
            );
            0
        });

        tracing::info!(
            base_currency = %base,
            rates = count,
            updated = result,
            date = %effective_date,
            "rate sync cycle completed"
        );

        let mut s = daemon_status.write().await;
        s.last_sync_at =
            Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        s.rates_updated = result;
        // Storing nothing is not a success: an empty rates map, every
        // rate rejected as out-of-range, or every upsert refused
        // (garbage date, unknown codes) leaves stored rates exactly
        // as stale as before the cycle. Clearing the error there
        // reports a healthy sync that never happened. Partial
        // storage stays a success — the valid rates did land.
        s.last_error = if result == 0 {
            Some(format!(
                "rate sync stored no rates ({count} returned for {effective_date})"
            ))
        } else {
            None
        };
    }

    /// Gracefully stop the background rate sync daemon.
    pub async fn stop(&self) {
        let _start_guard = self.start_gate.lock().await;
        let tx = self.shutdown_tx.lock().await.take();
        let Some(tx) = tx else {
            // An idle stop must be a true no-op. Leaving `stopping` set here
            // makes every later start spin forever waiting for a worker that
            // does not exist.
            self.stopping.store(false, Ordering::Release);
            return;
        };
        self.stopping.store(true, Ordering::Release);
        {
            // Register before signalling so an immediate worker exit cannot be missed.
            let worker_done = self.worker_done.notified();
            let _ = tx.send(true);
            let _ = tokio::time::timeout(Duration::from_millis(100), worker_done).await;
        }
    }

    /// Check if the daemon is currently running.
    pub async fn is_running(&self) -> bool {
        self.status.read().await.running
    }

    /// Get a snapshot of the daemon's current status.
    pub async fn status(&self) -> RateSyncStatus {
        self.status.read().await.clone()
    }

    /// Set the sync interval (applied on next cycle).
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// Get the current sync interval.
    pub fn interval(&self) -> Duration {
        self.interval
    }
}

impl Default for RateSyncDaemon {
    fn default() -> Self {
        Self::new()
    }
}

// Unit tests live in a sibling file per AGENTS.md ("never put unit tests
// inside production .rs files").
#[cfg(test)]
#[path = "rate_sync_tests.rs"]
mod conversion_tests;

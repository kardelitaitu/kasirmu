//! PostgreSQL Sync Daemon — background task that periodically pushes pending
//! offline mutations directly to a remote PostgreSQL database.
/*
last audited 25-07-26 by RSA-Agent (platform-sync slice G: pg_daemon deep read)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: exemplary — full SYNC-01/02/09/10 parity with the SQLite daemon: durable anchor advanced only after the page plus the ADR #6 stock_summary rebuild succeed, SYNC-09 mid-pull rewind detection under one lock hold, shared ADR #21 conflict service, SYNC-10 settings re-emit after commit; documented pull-every-cycle fix (pull was previously unreachable on push-idle cycles, starving relay terminals); anchor anchored on created_at never synced_at (documented NULL-stamp rationale); recover_pg_snapshot imports BEFORE resetting the anchor (test-pinned both orderings); tenant fallback chain (license setting, then queue tenant, then default); require_tls fail-closed; per-phase panic capture into status
next: none | perf: blocking DB phases in spawn_blocking
*/
//!
//! Operates similarly to [`crate::daemon::SyncDaemon`] but uses a
//! [`PgTransport`] instead of HTTP transport. Configuration is read from
//! the local settings table on every tick, so changes take effect without
//! restarting.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{Mutex, Notify, RwLock, watch};

use kasirmu_core::db::Store;
use kasirmu_core::events::SettingsUpdated;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;

use crate::daemon::{HasRunningFlag, RunningFlagGuard, SettingsChangedSink, SyncIdleReason};
use crate::pg_transport::PgTransport;
use crate::queue::SyncQueue;
use crate::{SyncError, SyncResult, import_snapshot};

/// Default interval between PG sync cycles (60 seconds — PG sync is
/// typically less time-sensitive than HTTP sync).
const DEFAULT_PG_SYNC_INTERVAL: Duration = Duration::from_secs(60);

/// Grace period [`PgSyncDaemon::stop`] allows the run loop to finish an
/// in-flight sync cycle before giving up and reporting a timeout. A tick
/// performs real remote round trips (each bounded by the transport's 30s
/// request ceiling), so a grace shorter than one request cycle — the old
/// fixed 100ms sleep — could never cover an in-flight cycle.
const PG_STOP_GRACE: Duration = Duration::from_secs(30);

/// Debounce window applied after a [`PgSyncDaemon::nudge`] wakeup (SYNC-EW).
///
/// Matches the HTTP daemon's debounce: absorbs rapid bursts from batch-scan
/// workflows before running a single PG round-trip.
const PG_WAKEUP_DEBOUNCE: Duration = Duration::from_millis(1_500);

// The sentinel is defined once, in `daemon.rs` beside `DaemonStatus`; both
// daemons share the value so a client cannot read one queue depth as 0 and the
// other as unknown. Re-exported here to keep the `pg_daemon::PENDING_COUNT_UNKNOWN`
// path this daemon's own code and tests use.
pub use crate::daemon::PENDING_COUNT_UNKNOWN;
/// Snapshot of the PG daemon's current state, observable via
/// [`PgSyncDaemon::status`]. Serialized camelCase for the Tauri command
/// boundary (the desktop client's `pg_sync_status` IPC returns this
/// directly, matching the app's DTO convention).
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PgDaemonStatus {
    /// Whether the daemon is currently running.
    pub running: bool,
    /// ISO-8601 timestamp of the last completed sync cycle (or error).
    pub last_sync_at: Option<String>,
    /// Number of items pushed in the last cycle.
    pub last_pushed: usize,
    /// Number of items pulled in the last cycle.
    pub last_pulled: usize,
    /// Error message from the last cycle, if any.
    pub last_error: Option<String>,
    /// Why the last cycle attempted no transport, when it idled by
    /// configuration rather than draining or failing. `None` on a
    /// cycle that ran (clean or failed); see [`SyncIdleReason`].
    pub idle_reason: Option<SyncIdleReason>,
    /// Number of items currently pending in the offline queue, or
    /// [`PENDING_COUNT_UNKNOWN`] when the count could not be read.
    ///
    /// The third state exists because `0` is a real measurement of an empty
    /// queue, and the same value must not also mean "the read failed". A
    /// caller that reads a failure as `0` concludes the backlog is drained and
    /// stops retrying — the same defect the HTTP `SyncStatusResponse::
    /// pending_count` and `HealthResponse::sync_queue_depth` already avoid with
    /// the `-1` sentinel.
    pub pending_count: i64,
    /// Number of dead-lettered remote items in `sync_remote_failures`, or
    /// [`PENDING_COUNT_UNKNOWN`] when the count could not be read.
    ///
    /// `-1` means unknown, NOT zero dead letters. A manager badge that reads
    /// unknown as "0 dead letters" would hide failures from the operator.
    pub dead_letter_count: i64,
}

impl HasRunningFlag for PgDaemonStatus {
    fn running_mut(&mut self) -> &mut bool {
        &mut self.running
    }
}

/// A reference to a shared DB connection, used by the daemon to create
/// temporary [`Store`] instances inside `spawn_blocking` closures.
pub type DbConnection = Arc<Mutex<rusqlite::Connection>>;

/// A background task that periodically syncs the local offline queue with a
/// remote PostgreSQL database.
///
/// The daemon reads PG connection settings from the database settings table
/// on every tick, so configuration changes take effect on the next cycle
/// without restarting.
pub struct PgSyncDaemon {
    interval: Duration,
    status: Arc<RwLock<PgDaemonStatus>>,
    shutdown_tx: Arc<Mutex<Option<watch::Sender<bool>>>>,
    /// Join handle of the spawned run-loop task. [`PgSyncDaemon::stop`]
    /// awaits it (bounded by [`PG_STOP_GRACE`]) so a stop observes the
    /// actual loop exit — and the `running` flag being cleared — instead
    /// of guessing with a sleep.
    worker: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    settings_sink: SettingsChangedSink,
    /// Notifier for event-triggered wakeups (SYNC-EW). Call
    /// [`PgSyncDaemon::nudge`] to wake the run loop early.
    wakeup: Arc<Notify>,
}

impl PgSyncDaemon {
    /// Create a new PostgreSQL sync daemon.
    pub fn new() -> Self {
        Self {
            interval: DEFAULT_PG_SYNC_INTERVAL,
            status: Arc::new(RwLock::new(PgDaemonStatus::default())),
            shutdown_tx: Arc::new(Mutex::new(None)),
            worker: Arc::new(Mutex::new(None)),
            settings_sink: Arc::new(|_: &SettingsUpdated| {}),
            wakeup: Arc::new(Notify::new()),
        }
    }

    /// Create a new PostgreSQL sync daemon with a custom interval.
    pub fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            status: Arc::new(RwLock::new(PgDaemonStatus::default())),
            shutdown_tx: Arc::new(Mutex::new(None)),
            worker: Arc::new(Mutex::new(None)),
            settings_sink: Arc::new(|_: &SettingsUpdated| {}),
            wakeup: Arc::new(Notify::new()),
        }
    }

    /// Start the background PG sync daemon.
    ///
    /// Spawns a `tokio` task that periodically:
    /// 1. Reads PG connection settings + pending items from the local DB
    /// 2. Pushes pending items to the remote PostgreSQL database
    /// 3. Updates item statuses in the local DB
    ///
    /// Returns `true` when a new daemon task was spawned, `false` when the
    /// daemon was already running. The boolean is an explicit report — the
    /// historical silent no-op made an already-running start
    /// indistinguishable from a fresh one at the IPC boundary.
    pub async fn start(&self, db: DbConnection) -> bool {
        self.start_inner(db, self.settings_sink.clone()).await
    }

    /// Start the background PG sync daemon with a custom settings-change
    /// sink (SYNC-10 parity with the SQLite daemon).
    ///
    /// The sink is invoked after each remote `settings.update`/`settings.change`
    /// the pull phase applies, carrying the changed key and its originating
    /// terminal — the desktop client uses this to emit the `settings_updated`
    /// Tauri event so the UI refetches a setting changed on a remote
    /// PostgreSQL terminal.
    /// Returns `true` when a new daemon task was spawned, `false` when one
    /// was already running (same contract as [`PgSyncDaemon::start`]).
    pub async fn start_with_sink(
        &self,
        db: DbConnection,
        settings_sink: SettingsChangedSink,
    ) -> bool {
        self.start_inner(db, settings_sink).await
    }

    /// Shared start path used by [`PgSyncDaemon::start`] and
    /// [`PgSyncDaemon::start_with_sink`]. Returns `true` when a new daemon
    /// task was spawned, `false` when one was already running.
    async fn start_inner(&self, db: DbConnection, settings_sink: SettingsChangedSink) -> bool {
        if self.is_running().await {
            tracing::warn!("pg sync daemon is already running");
            return false;
        }

        let (tx, rx) = watch::channel(false);
        let shutdown_slot = Arc::clone(&self.shutdown_tx);
        // See SyncDaemon::start_inner: the guard identifies supersession by
        // channel identity, so it needs its own handle to this run's sender.
        let own_shutdown = tx.clone();
        *shutdown_slot.lock().await = Some(tx);

        let interval = self.interval;
        let daemon_status = Arc::clone(&self.status);
        let wakeup_clone = Arc::clone(&self.wakeup);

        {
            let mut s = daemon_status.write().await;
            s.running = true;
            s.last_error = None;
            s.idle_reason = None;
        }

        let worker = tokio::spawn(async move {
            // C23: own the `running` flag for the whole life of this task, so a
            // panic inside a tick clears it during unwinding. Clearing only
            // after the loop, as this used to, is skipped entirely by a panic
            // — leaving `running = true` and `start` refusing with "already
            // running" until the process restarted. Same defect and same fix
            // as `SyncDaemon`; see RunningFlagGuard.
            let running_guard = RunningFlagGuard::arm(
                Arc::clone(&daemon_status),
                Arc::clone(&shutdown_slot),
                own_shutdown,
            );

            let mut rx = rx;

            tracing::info!(interval_ms = interval.as_millis(), "pg sync daemon started");

            loop {
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {
                        Self::run_tick(&db, &daemon_status, &settings_sink, None).await;
                    }
                    result = rx.changed() => {
                        if result.is_err() || *rx.borrow() {
                            tracing::info!("pg sync daemon shutting down");
                            break;
                        }
                    }
                    // SYNC-EW: event-triggered wakeup path (mirrors SyncDaemon).
                    _ = wakeup_clone.notified() => {
                        tracing::debug!(
                            debounce_ms = PG_WAKEUP_DEBOUNCE.as_millis(),
                            "pg sync daemon woken by nudge — debouncing"
                        );
                        tokio::time::sleep(PG_WAKEUP_DEBOUNCE).await;
                        Self::run_tick(&db, &daemon_status, &settings_sink, None).await;
                    }
                }
            }

            // Clear on the orderly path; the guard's Drop covers a panic or
            // an early return, which never reach this line.
            running_guard.clear().await;
        });

        *self.worker.lock().await = Some(worker);
        true
    }

    /// Run a single PG sync tick: read -> send -> apply.
    ///
    /// `transport_override` is the harness seam: production passes
    /// `None` and the transport is built from PG settings exactly as
    /// before; tests pass a scripted [`PgTransport`] (see
    /// `PgTransport::scripted`) and the settings-built transport is
    /// never used. The config/read phase
    /// runs either way, so a harness tick still exercises pending/anchor
    /// reads against its seeded DB.
    async fn run_tick(
        db: &DbConnection,
        daemon_status: &Arc<RwLock<PgDaemonStatus>>,
        settings_sink: &SettingsChangedSink,
        transport_override: Option<&PgTransport>,
    ) {
        // Phase 1: Read PG settings + pending items from local DB (blocking)
        let db_clone = db.clone();
        let (pg_config, pending, pull_since, pull_cursor, idle_reason, read_error) =
            match tokio::task::spawn_blocking(move || {
                let conn = db_clone.blocking_lock();
                let store = Store::new(&conn);

                // An unreadable enabled flag is NOT a deliberate OFF:
                // `.unwrap_or(false)` reported the explicit PgSyncDisabled
                // idle state for a settings-table failure, clean and
                // error-free while the backlog grew. Propagate like every
                // other settings read below (and like the HTTP lane's
                // sync_enabled read).
                let enabled = Settings::is_pg_sync_enabled(&conn)
                    .map_err(|e| format!("could not read pg_sync.enabled: {e}"))?;
                // A queue read that failed must NOT collapse into an empty push
                // list: `pending.is_empty()` gates the whole push phase below, so
                // a failed read would skip the push and report a clean cycle while
                // the durable backlog kept growing — indistinguishable from a
                // healthy idle terminal. Propagate so it reaches `read_error`.
                let pending = store
                    .list_pending_offline_for_push_bounded(crate::daemon::DEFAULT_MAX_OUTBOX_BATCH_ITEMS)
                    .map_err(|e| {
                        format!("could not read the offline queue; refusing to report an empty push list: {e}")
                    })?;
                // SYNC-01 parity: the durable pull anchor (since + composite
                // cursor) survives restarts and advances only after a page
                // applied — never re-derive it from the local queue's synced
                // timestamps (pulled remote items do not move those).
                //
                // An unreadable anchor must NOT default to `(None, None)`: that
                // is the SAME state an operator rewind requests, so a read
                // failure would silently force a full re-pull of the entire
                // history every cycle. Propagate it to `read_error` instead.
                let pull_state = store.get_sync_pull_state().map_err(|e| {
                    format!("could not read the durable pull anchor; refusing to replay all history: {e}")
                })?;
                let pull_since = pull_state.since.clone();
                let pull_cursor = pull_state.cursor.clone();

                // Build the transport whenever PG sync is ENABLED — not only
                // when there are pending items — so a pull-only terminal (a
                // pure consumer of another terminal's rows on a shared remote
                // PG) still pulls every cycle. Previously the pull phase was
                // unreachable on push-idle cycles, which would have starved
                // relay terminals of remote updates.
                let pg_config = if enabled {
                    // These three carried `.unwrap_or_default().unwrap_or_default()`,
                    // which collapses BOTH the `Result` error and the `None` into
                    // `""` -- the same shape the password fix below documents: a
                    // read failure is not an unset value, and an empty host/db/user
                    // is presented to PostgreSQL as a blank connection target rather
                    // than as the integrity failure it is. `Ok(None)` stays the ONE
                    // legitimate absence and still becomes an empty string, because
                    // that is what the transport expects for "not configured".
                    //
                    // Propagated with `?` like the two reads above, into the same
                    // `read_error` channel.
                    let host = Settings::get_pg_sync_host(&conn)
                        .map_err(|e| format!("could not read pg_sync.host: {e}"))?
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    // The port keeps its literal default, which is what an absent
                    // or cleared setting already means. A PRESENT value that is
                    // not a usable port is a different fact: it used to reach
                    // the transport construction as `parse().unwrap_or(5432)`,
                    // silently connecting to 5432 -- possibly a different
                    // PostgreSQL than the operator configured -- and reporting
                    // whatever that target answered as this sync's outcome.
                    // The bridge producer validates 1-65535 (trimmed) and
                    // stores trimmed, so an unusable stored value is
                    // legacy/corrupt/direct-written; refuse it naming the
                    // setting, like the missing-target refusal below. Trimming
                    // here mirrors the producer's validator, so a padded
                    // legacy value still means the port it names.
                    let port_raw = Settings::get_pg_sync_port(&conn)
                        .map_err(|e| format!("could not read pg_sync.port: {e}"))?;
                    let port: u16 = match port_raw.as_deref().map(str::trim) {
                        None | Some("") => 5432,
                        Some(raw) => match raw.parse::<u16>() {
                            Ok(parsed) if parsed > 0 => parsed,
                            _ => {
                                return Err(format!(
                                    "pg_sync.port {raw:?} is not a usable port (1-65535); refusing to connect to a guessed target"
                                ));
                            }
                        },
                    };
                    let dbname = Settings::get_pg_sync_dbname(&conn)
                        .map_err(|e| format!("could not read pg_sync.dbname: {e}"))?
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    let user = Settings::get_pg_sync_user(&conn)
                        .map_err(|e| format!("could not read pg_sync.user: {e}"))?
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    // A decrypt failure is NOT "no password set". The typed
                    // getter fails closed on a value with ciphertext shape that
                    // decrypts under no derivation; collapsing that into an
                    // EMPTY password presented an integrity failure to
                    // PostgreSQL as a blank credential -- which a
                    // trust-authenticated or passwordless role would accept,
                    // syncing under an identity the operator never proved.
                    // Propagated like every neighbouring read: the cycle
                    // refuses by name and attempts no transport. `Ok(None)`
                    // stays the one legitimate absence (no password set).
                    let password = Settings::get_pg_sync_password(&conn)
                        .map_err(|e| format!("could not read pg_sync.password: {e}"))?
                        .unwrap_or_default();
                    // TLS enforcement: when pg_sync.require_tls is set, the
                    // transport refuses plaintext connections (fail-closed
                    // for cloud PostgreSQL). Defaults to plaintext to match
                    // the historical NoTls transport.
                    // Propagates for the same reason as the reads above, and with a
                    // sharper consequence: `.unwrap_or(false)` turned a read FAILURE
                    // into "TLS not required", i.e. it silently DOWNGRADED the
                    // transport to plaintext -- the opposite of the fail-closed
                    // intent this setting exists for.
                    let require_tls = Settings::get_pg_sync_require_tls(&conn)
                        .map_err(|e| format!("could not read pg_sync.require_tls: {e}"))?;
                    // The transport scopes every query to this tenant, so a
                    // shared multi-tenant database never leaks another
                    // tenant's rows to this terminal. Falls back to the
                    // local queue's tenant when the license setting is
                    // absent (pre-license installs).
                    // Propagated, not defaulted: `.unwrap_or_default()` here turned a
                    // read failure into "no tenant", which fell through the `or_else`
                    // to the local queue's tenant and then to `"default"`. On a
                    // shared multi-tenant remote that is a cross-tenant read, which
                    // is exactly what the scoping passed to the transport prevents.
                    // Trimmed, not just non-empty (HTTP-lane parity): a
                    // whitespace-only licence tenant would scope the
                    // transport and the pull guard to a blank tenant, so
                    // real rows mismatch into quarantine while the anchor
                    // advances. It falls through like the empty value; a
                    // padded value means the tenant it names.
                    let tenant_id: String = Settings::get(&conn, "license.tenant_id")
                        .map_err(|e| format!("could not read license.tenant_id: {e}"))?
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            pending
                                .first()
                                .map(|i| i.tenant_id.trim().to_owned())
                                .filter(|s| !s.is_empty())
                        })
                        .unwrap_or_else(|| "default".into());
                    // C3 S5: this install's own identity, read here in the
                    // existing blocking config phase (alongside the tenant
                    // read above) rather than as a query on the pull path.
                    // The pull then excludes rows this terminal pushed, so a
                    // terminal is never handed back its own work — the
                    // server-side half of the self-origin gate, which matters
                    // because the daemons apply against this global database
                    // while checkout wrote a per-store one.
                    //
                    // `None` is the UNPAIRED INSTALL: no filter, every tenant
                    // row returned, exactly today's behaviour. A lookup error
                    // also degrades to None here — the filter is defence in
                    // depth behind the per-effect receipt, so a failed read
                    // must not stop the daemon from syncing at all.
                    let sync_terminal_id = Settings::get_sync_terminal_id(&conn)
                        .ok()
                        .flatten()
                        .filter(|s| !s.is_empty());

                    // The three target fields are trimmed above, as the
                    // bridge producer trims before storing: a whitespace-only
                    // stored value is therefore the empty/missing field it
                    // names, not a blank connection target whose connect
                    // failure names no setting, and a padded legacy value
                    // still means the target it names.
                    //
                    // An ENABLED install with an incomplete target must not
                    // collapse into "disabled": `None` below makes the tick a
                    // clean idle cycle (last_error None, nothing attempted), so
                    // an operator sees sync "on" while nothing ever syncs.
                    // Report the missing fields instead.
                    let mut missing = Vec::new();
                    if host.is_empty() {
                        missing.push("pg_sync.host");
                    }
                    if dbname.is_empty() {
                        missing.push("pg_sync.dbname");
                    }
                    if user.is_empty() {
                        missing.push("pg_sync.user");
                    }
                    if !missing.is_empty() {
                        return Err(format!(
                            "pg sync is enabled but {} is not configured; refusing to report a clean idle cycle",
                            missing.join(" / ")
                        ));
                    }
                    Some((
                        host,
                        port,
                        dbname,
                        user,
                        password,
                        tenant_id,
                        require_tls,
                        sync_terminal_id,
                    ))
                } else {
                    None
                };

                // Disabled is the one deliberate idle state; enabled
                // with an incomplete target already returned `Err`
                // above, so it can never reach here as an idle cycle.
                let idle_reason = if enabled {
                    None
                } else {
                    Some(SyncIdleReason::PgSyncDisabled)
                };
                Ok::<_, String>((pg_config, pending, pull_since, pull_cursor, idle_reason))
            })
            .await
            {
                Ok(Ok((cfg, pending, since, cursor, idle))) => {
                    (cfg, pending, since, cursor, idle, None)
                }
                // The queue read failed inside the blocking closure. Report it as
                // the cycle's read error so `last_error` shows a failed read rather
                // than a clean, idle-looking tick.
                Ok(Err(msg)) => {
                    tracing::error!(error = %msg, "pg sync daemon read phase failed");
                    (None, Vec::new(), None, None, None, Some(msg))
                }
                Err(join_err) => {
                    let msg = format!("pg sync config read panicked: {join_err}");
                    tracing::error!(error = %msg, "pg sync daemon read phase failed");
                    (None, Vec::new(), None, None, None, Some(msg))
                }
            };

        // Phase 2: Do async PG sync if configured
        let mut pushed = 0usize;
        let mut pulled = 0usize;
        let mut sync_error: Option<String> = None;
        // The tenant this tick's PULL is scoped to; `None` on an unpaired install.
        let mut pull_tenant: Option<String> = None;

        // A construction failure is NOT "sync disabled": `.ok()` used to swallow
        // it, so an enabled install with an unusable target skipped every cycle
        // and reported a clean tick (last_error None) while its backlog grew.
        // Propagate it into the cycle's error, the way the read failures above do.
        let pg_transport = match pg_config.as_ref() {
            None => None,
            Some((
                host,
                port,
                dbname,
                user,
                password,
                tenant_id,
                require_tls,
                sync_terminal_id,
            )) => {
                // Already validated in the read phase: no parse, no guessed
                // 5432 fallback at construction time.
                let port_u16: u16 = *port;
                pull_tenant = Some(tenant_id.clone());
                match PgTransport::new_with_tls(
                    host,
                    port_u16,
                    dbname,
                    user,
                    password,
                    tenant_id,
                    *require_tls,
                ) {
                    // An unpaired install carries None → the pull stays unfiltered.
                    Ok(transport) => Some(transport.with_terminal_id(sync_terminal_id.clone())),
                    Err(e) => {
                        sync_error = Some(format!("pg sync transport construction failed: {e}"));
                        None
                    }
                }
            }
        };

        // The override is gated on a built config, mirroring the HTTP
        // lane: disabled or enabled-but-incomplete means NO transport
        // is attempted, harness included — an override that ran
        // anyway would push/pull in exactly the states whose contract
        // is "attempt nothing", and the pin for that could not exist.
        let transport: Option<&PgTransport> = if pg_config.is_some() {
            transport_override.or(pg_transport.as_ref())
        } else {
            None
        };

        if let Some(transport) = transport {
            // Phase 3: push pending items (no-op when nothing is pending).
            if !pending.is_empty() {
                match transport.push_items(&pending).await {
                    Ok(results) => {
                        pushed = results.len(); // Phase 3: Apply push results to local DB (blocking)
                        let db_clone = db.clone();
                        let outcome = tokio::task::spawn_blocking(move || {
                            let conn = db_clone.blocking_lock();
                            let store = Store::new(&conn);
                            let queue = SyncQueue::new();
                            apply_push_outcomes(&queue, &store, &pending, &results)
                        })
                        .await;

                        match outcome {
                            // An apply write failure is the cycle's
                            // error, not a log line behind a clean
                            // status (HTTP-lane parity).
                            Ok(Some(msg)) => {
                                if sync_error.is_none() {
                                    sync_error = Some(msg);
                                }
                            }
                            Ok(None) => {}
                            Err(e) => {
                                sync_error = Some(format!("apply push phase: {e}"));
                            }
                        }
                    }
                    Err(e) => {
                        sync_error = Some(e.to_string());
                    }
                }
            }

            // Phase 4: Pull remote updates and apply them locally.
            // SYNC-01 parity: the `since` anchor + composite `(created_at,
            // id)` cursor come from the durable `sync_pull_state` row, each
            // item applies atomically with the idempotency ledger, and the
            // anchor advances only after the page applied — so a replaying
            // remote queue can never re-apply a mutation, and a poison item
            // dead-letters instead of erroring forever. Pages loop while the
            // remote returns a next cursor (P-3 pagination). The pull runs on
            // every enabled cycle, independent of whether anything was
            // pending to push.
            // The anchor this tick CAPTURED, kept apart from the loop's
            // advancing copy: if the tick-end summary rebuild fails, the
            // durable anchor must go back to THIS pair so the next tick
            // re-pulls the movement pages and retries the rebuild.
            // Restoring the loop's advanced copy would be a no-op write
            // that strands the stale summary (harness-pinned).
            let tick_start_since = pull_since.clone();
            let tick_start_cursor = pull_cursor.clone();
            let mut pull_since = pull_since;
            let mut pull_cursor = pull_cursor;
            // O-H18: tick-scoped, not page-scoped. The ADR #6 summary rebuild
            // is an aggregate over the ENTIRE delta ledger, so running it per
            // page (as this loop used to) cost O(pages × all movements) for
            // one tick's backlog. Instead each applied page reports whether it
            // carried a `stock.movement`, this flag OR-folds those reports,
            // and the rebuild runs at most ONCE after the loop — when every
            // page of the tick has landed, exactly as correctness requires.
            //
            // Deliberately survives an error/early `break` below: the
            // movements that DID apply are still in the ledger and still
            // missing from `stock_summary`, so the rebuild after the loop runs
            // over a partial tick too — partial correctness beats none. Where
            // the loop broke on a retryable item the anchor was retained, so
            // the next tick re-pulls that page at no extra cost; where it broke
            // on a transport error the page did not apply at all, so there is
            // nothing outstanding. A FAILED rebuild is the one case that must
            // block forward progress, and it does: see after the loop, which
            // puts the anchor back.
            let mut tick_carried_movements = false;
            // SYNC-09: whether a mid-pull operator rewind was seen this tick. A rewound
            // tick never restores the in-memory anchor on a rebuild failure (that would
            // clobber the rewind) — see rebuild_failure_restore.
            let mut rewound_mid_pull = false;
            // Every cursor this tick has stood on, seeded with the
            // durable resume point: a `next_cursor` naming any of
            // them again is a cycle, not progress (engine parity,
            // see `crate::cursor_revisited`).
            let mut seen_cursors: std::collections::HashSet<String> =
                pull_cursor.iter().cloned().collect();
            loop {
                match transport
                    .pull_updates(pull_since.as_deref(), pull_cursor.as_deref())
                    .await
                {
                    Ok(pull_resp) => {
                        pulled += pull_resp.items.len();
                        let next_cursor = pull_resp.next_cursor;
                        if pull_resp.items.is_empty() {
                            // HTTP-lane parity: an empty page carrying a
                            // next_cursor can never advance the anchor
                            // (the producer only emits a cursor when a
                            // full page overflowed), so breaking clean
                            // re-pulls the same empty page every cycle —
                            // a silent pull livelock. Surface it; the
                            // anchor is retained either way.
                            if next_cursor.is_some() && sync_error.is_none() {
                                sync_error = Some(
                                    "empty pull page carried a next_cursor; refusing to report a clean cycle while the pull anchor cannot advance"
                                        .into(),
                                );
                            }
                            break;
                        }
                        // Position check against the cursor this
                        // page was fetched from: a
                        // regressing-but-unseen next cursor is a
                        // stall no revisit can name (engine/HTTP
                        // parity, see `crate::cursor_stalled`).
                        let non_advancing_cursor =
                            crate::cursor_stalled(pull_cursor.as_deref(), next_cursor.as_deref());
                        let db_clone = db.clone();
                        let items = pull_resp.items;
                        // SYNC-APPLY-IGNORES-ITEM-TENANT-01: the tenant this page was
                        // requested for, carried into the blocking apply so the applier
                        // can refuse a row claiming another one.
                        let pull_tenant = pull_tenant.clone();
                        // Cloned, not moved: the tick-end summary rebuild below
                        // restores this value if it fails, so the loop must
                        // still own the anchor after handing it to the closure.
                        let prev_since = pull_since.clone();
                        let prev_cursor = pull_cursor.clone();
                        // The closure needs the cursor to persist it with the
                        // anchor; the outer loop re-owns the original for the
                        // next pull iteration.
                        let next_cursor_for_persist = next_cursor.clone();
                        let settings_sink = settings_sink.clone();
                        let outcome = tokio::task::spawn_blocking(move || {
                            let conn = db_clone.blocking_lock();
                            let store = Store::new(&conn);
                            // None = retryable failure: the durable anchor is
                            // retained and pagination stops so the next cycle
                            // re-pulls the same page (`?` early-returns None
                            // from the closure).
                            //
                            // The second half of the tuple is the page's
                            // ADR #6 report: it carried a `stock.movement`,
                            // so the derived `stock_summary` is now stale for
                            // this tick. Only the per-page outcome is read
                            // here; the rebuild itself happens once, outside
                            // this loop (O-H18).
                            let (new_since, page_carried_movements) = apply_pulled_page(
                                &store,
                                &items,
                                prev_since.as_deref(),
                                pull_tenant.as_deref(),
                                &settings_sink,
                            )?;
                            // SYNC-09: re-read the DURABLE pull state before
                            // advancing (parity with the SQLite daemon). An
                            // operator rewind (`requeue_remote_failure` sets
                            // since = NULL) can land while this page was in
                            // flight; writing new_since blindly would clobber
                            // it and the requeued item would never be
                            // re-fetched. Skip the write when the durable
                            // (since, cursor) no longer matches what this tick
                            // captured — full-state comparison, so a
                            // concurrent writer moving the anchor can never
                            // be overwritten with our now-stale value. Both
                            // the read and the (skipped) write hold the same
                            // `blocking_lock()`, so nothing can interleave.
                            // Fail-SAFE, not fail-blind: a failed re-read yields
                            // `(None, None)`, which will not match the captured
                            // `(prev_since, prev_cursor)` (unless both were already
                            // `None`, the first-sync case), so `rewound` is true and
                            // we retain the anchor without advancing. The worst case
                            // is a spurious 'rewind detected'; it can never overwrite
                            // a live anchor with a stale one. Contrast the anchor READ
                            // at the top of the tick, which must error.
                            let durable = store.get_sync_pull_state().unwrap_or_default();
                            let rewound = anchor_moved(
                                durable.since.as_deref(),
                                durable.cursor.as_deref(),
                                prev_since.as_deref(),
                                prev_cursor.as_deref(),
                            );
                            let mut anchor_error = None;
                            if rewound {
                                tracing::warn!(
                                    "pg sync daemon: operator rewind detected mid-pull — retaining rewound anchor for full re-pull"
                                );
                                // Pagination may still continue in-memory: the
                                // retained NULL anchor makes the NEXT tick a
                                // full re-pull (ledger absorbs the replay).
                            } else if let Err(e) = store.set_sync_pull_state(
                                Some(&new_since),
                                next_cursor_for_persist.as_deref(),
                            ) {
                                tracing::error!(
                                    error = %e,
                                    "pg sync daemon: failed to persist pull anchor"
                                );
                                // HTTP-lane parity (its anchor_error): a
                                // failed anchor persist is the cycle's
                                // error, not a log line behind a clean
                                // status. The page already applied and
                                // the ledger absorbs the re-pull, but the
                                // durable anchor still points at the old
                                // watermark, so a clean report would hide
                                // a pull that can never make progress.
                                anchor_error =
                                    Some(format!("persist pg pull anchor: {e}"));
                            }
                            Some((
                                new_since,
                                page_carried_movements,
                                rewound,
                                anchor_error,
                            ))
                        })
                        .await;
                        match outcome {
                            Ok(Some((
                                new_since,
                                page_carried_movements,
                                page_rewound,
                                page_anchor_error,
                            ))) => {
                                tick_carried_movements |= page_carried_movements;
                                rewound_mid_pull |= page_rewound;
                                if sync_error.is_none() {
                                    sync_error = page_anchor_error;
                                }
                                pull_since = Some(new_since);
                                pull_cursor = next_cursor;
                                if pull_cursor.is_none() {
                                    break;
                                }
                                // Same forward-progress guard as the engine:
                                // a cursor this tick already stood on —
                                // the one just sent, or an earlier one in
                                // a longer A -> B -> A cycle — or any
                                // cursor at or behind the one just sent,
                                // would re-fetch applied pages for ever
                                // in one tick.
                                if crate::cursor_revisited(
                                    &mut seen_cursors,
                                    pull_cursor.as_deref(),
                                ) || non_advancing_cursor
                                {
                                    tracing::error!(
                                        cursor = ?pull_cursor,
                                        "pg sync daemon: server returned a non-advancing cursor — stopping the pull instead of re-fetching the same page forever"
                                    );
                                    // HTTP-daemon parity: stopping alone
                                    // reported a clean cycle while every
                                    // later tick re-pulled this page and
                                    // rows beyond it never arrived. The
                                    // page applied and its anchor/cursor
                                    // persisted above; an earlier anchor
                                    // error keeps precedence.
                                    if sync_error.is_none() {
                                        sync_error = Some(
                                            "pull page returned a non-advancing cursor; refusing to report a clean cycle while the pull cannot advance"
                                                .into(),
                                        );
                                    }
                                    break;
                                }
                            }
                            // Retryable failure — retain anchor, stop paginating.
                            Ok(None) => break,
                            Err(e) => {
                                if sync_error.is_none() {
                                    sync_error = Some(format!("apply pull phase: {e}"));
                                }
                                break;
                            }
                        }
                    }
                    Err(SyncError::AnchorExpired { oldest_available }) => {
                        tracing::warn!(
                            oldest_available = ?oldest_available,
                            "pg sync anchor expired — fetching snapshot to recover"
                        );
                        match transport.fetch_snapshot().await {
                            Ok(snapshot) => {
                                let db_clone = db.clone();
                                let anchor = oldest_available.clone();
                                let recovery = tokio::task::spawn_blocking(move || {
                                    let conn = db_clone.blocking_lock();
                                    let store = Store::new(&conn);
                                    recover_pg_snapshot(&store, &snapshot, anchor.as_deref())
                                })
                                .await;
                                match recovery {
                                    Ok(Ok(imported)) => {
                                        tracing::info!(
                                            imported,
                                            "pg snapshot imported after anchor expiry"
                                        );
                                    }
                                    Ok(Err(e)) => {
                                        if sync_error.is_none() {
                                            sync_error =
                                                Some(format!("snapshot recovery failed: {e}"));
                                        }
                                    }
                                    Err(e) => {
                                        if sync_error.is_none() {
                                            sync_error =
                                                Some(format!("snapshot recovery panicked: {e}"));
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                if sync_error.is_none() {
                                    sync_error =
                                        Some(format!("snapshot recovery fetch failed: {e}"));
                                }
                            }
                        }
                        break;
                    }
                    Err(e) => {
                        if sync_error.is_none() {
                            sync_error = Some(format!("pull phase: {e}"));
                        }
                        break;
                    }
                }
            }

            // O-H18 / ADR #6: the ONE rebuild for this whole tick.
            //
            // Why here and why exactly once: every page that applied has
            // already committed its ledger row and advanced its anchor, and a
            // single `rebuild_stock_summary()` is an aggregate over the whole
            // ledger — so one call after the last page is equivalent to one
            // call after each page, minus the multiplicative cost. Nothing
            // between the pages can make an earlier rebuild necessary: the
            // apply path never reads `stock_summary`, and this loop is the only
            // writer during the phase.
            //
            // The flag is the TICK's, not the last page's: a backlog whose
            // final page carries no movement, or a tick that broke out early on
            // an error after a movement page, still rebuilds. Skipping it there
            // would advance the anchor over a stale on-hand cache — the data
            // bug, not a missed optimisation.
            //
            // FAILURE: the rebuild is attempted regardless of `sync_error`.
            // Movements applied before an error are real, so the summary is
            // rebuilt from whatever reached the ledger (partial correctness
            // beats none). If the rebuild FAILS, the durable anchor is restored
            // to the value this tick captured — the pages committed ledger rows
            // and advanced the anchor inside their own transactions, so the
            // anchor is the only thing left that can force a retry. Restoring
            // it to the start of the tick (not to the last good page) is
            // deliberate: it is the coarse, always-safe choice. The re-pull
            // costs at most one tick's pages and the idempotency ledger absorbs
            // the replay, so the next tick retries both the failed page(s) and
            // the derived-state rebuild — the same contract the per-page code
            // had ("a rebuild failure retains the anchor").
            let (restore_since, restore_cursor) = rebuild_failure_restore(
                rewound_mid_pull,
                tick_start_since.as_deref(),
                tick_start_cursor.as_deref(),
            );
            if tick_carried_movements
                && let Some(failure) =
                    rebuild_tick_summary(db, restore_since.as_deref(), restore_cursor.as_deref())
                        .await
            {
                if rewound_mid_pull {
                    tracing::warn!(
                        "pg sync daemon: stock summary rebuild failed after an operator rewind — the rewind (NULL anchor) is retained; the next tick re-pulls everything"
                    );
                }
                let msg = failure.message();
                match failure {
                    TickRebuild::Restored => tracing::warn!(
                        since = ?restore_since,
                        cursor = ?restore_cursor,
                        "pg sync daemon: stock summary rebuild failed — pull anchor restored so the next tick retries the rebuild"
                    ),
                    TickRebuild::RestoreFailed(_) => tracing::error!(
                        error = msg,
                        "pg sync daemon: stock summary rebuild failed AND the anchor restore failed; the next tick's summary rebuild must still run to heal the cache"
                    ),
                }
                if sync_error.is_none() {
                    sync_error = Some(msg);
                }
            }
        }

        // Get pending count. A read that fails reports PENDING_COUNT_UNKNOWN
        // rather than 0: `pg_sync_status` feeds the operator's "is my backlog
        // draining?" indicator, so answering 0 for a dropped table / poisoned
        // lock / panicked worker tells a broken terminal its queue is empty.
        // The two failure points are logged distinctly (the HTTP status path
        // does the same for its four).
        let db_clone = db.clone();
        let pending_count = match tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            store.pending_offline_count()
        })
        .await
        {
            Ok(Ok(count)) => count,
            Ok(Err(e)) => {
                tracing::warn!(
                    error = %e,
                    "pg sync status: could not read the offline queue depth; reporting unknown"
                );
                PENDING_COUNT_UNKNOWN
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "pg sync status: the queue-depth read panicked; reporting unknown"
                );
                PENDING_COUNT_UNKNOWN
            }
        };

        // Get dead-letter count. Same sentinel logic as pending_count: -1 means
        // the read failed, not that there are no dead letters. A manager badge
        // that reads -1 as 0 would silently hide quarantined items from the
        // operator on every tick where the read fails.
        let db_clone = db.clone();
        let dead_letter_count = match tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            store.count_dead_lettered_remote_failures()
        })
        .await
        {
            Ok(Ok(count)) => count,
            Ok(Err(e)) => {
                tracing::warn!(
                    error = %e,
                    "pg sync status: could not read dead-letter count; reporting unknown"
                );
                PENDING_COUNT_UNKNOWN
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "pg sync status: dead-letter count read panicked; reporting unknown"
                );
                PENDING_COUNT_UNKNOWN
            }
        };

        // Update daemon status
        let mut s = daemon_status.write().await;
        s.last_sync_at =
            Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        s.pending_count = pending_count;
        s.dead_letter_count = dead_letter_count;
        s.last_pushed = pushed;
        s.last_pulled = pulled;
        // If the read phase panicked, surface that error in the status.
        s.last_error = sync_error.clone().or_else(|| read_error.clone());
        // Idle and error are mutually exclusive states: a cycle that
        // failed (or was refused) never also claims it idled by choice.
        s.idle_reason = if s.last_error.is_some() {
            None
        } else {
            idle_reason
        };

        if sync_error.is_some() {
            tracing::error!(error = ?sync_error, "pg sync cycle failed");
        } else {
            tracing::info!(pushed, pulled, "pg sync cycle completed");
        }
    }

    /// Gracefully stop the background PG sync daemon.
    ///
    /// Signals the run loop and then WAITS for it to exit — including an
    /// in-flight sync cycle — for up to [`PG_STOP_GRACE`]. Returns `true`
    /// when the loop exit was observed (so `running` is cleared and an
    /// immediate [`PgSyncDaemon::start`] can take over); `false` means the
    /// grace expired with the loop still running — the timeout is reported
    /// to the caller and logged, never pretended away. The loop keeps
    /// exiting in the background and clears `running` when it finishes.
    pub async fn stop(&self) -> bool {
        if let Some(tx) = self.shutdown_tx.lock().await.take() {
            let _ = tx.send(true);
        }
        let Some(worker) = self.worker.lock().await.take() else {
            return true;
        };
        match tokio::time::timeout(PG_STOP_GRACE, worker).await {
            Ok(_) => true,
            Err(_) => {
                tracing::error!(
                    grace_ms = PG_STOP_GRACE.as_millis() as u64,
                    "pg sync daemon stop timed out — the run loop is still finishing its cycle in the background"
                );
                false
            }
        }
    }

    /// Check if the daemon is currently running.
    pub async fn is_running(&self) -> bool {
        self.status.read().await.running
    }

    /// Get a snapshot of the daemon's current status.
    pub async fn status(&self) -> PgDaemonStatus {
        self.status.read().await.clone()
    }

    /// Set the sync interval (applied on next cycle start).
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// Get the current sync interval.
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Signal the run loop to wake up and run a PG sync tick immediately
    /// (SYNC-EW — event-triggered wakeup).
    ///
    /// Identical semantics to [`crate::daemon::SyncDaemon::nudge`]: safe from
    /// any thread, coalesces bursts, is a no-op when the daemon is stopped.
    pub fn nudge(&self) {
        self.wakeup.notify_one();
    }

    /// Return a clone of the underlying [`Arc<Notify>`] for test inspection.
    #[cfg(test)]
    pub(crate) fn wakeup_handle(&self) -> Arc<Notify> {
        Arc::clone(&self.wakeup)
    }
}

impl Default for PgSyncDaemon {
    fn default() -> Self {
        Self::new()
    }
}

// O-H18: ONE rebuild per pull tick, not one per page.
/// Why the post-loop summary rebuild of one tick failed, and whether the
/// durable pull anchor could be restored so a later tick retries it.
///
/// Returned (as `Some`) only on failure; `None` from
/// [`rebuild_tick_summary`] means "rebuilt, nothing to do".
#[derive(Debug, Clone, PartialEq, Eq)]
enum TickRebuild {
    /// The rebuild failed, the anchor was restored to the value the tick
    /// started from, and the next tick will therefore re-pull and retry.
    Restored,
    /// The rebuild failed AND the anchor could not be restored. The summary
    /// is still stale and the anchor still points past the movement pages, so
    /// nothing triggers a re-pull — this carries the restore error so the
    /// cycle reports both facts instead of only the first.
    RestoreFailed(String),
}

impl TickRebuild {
    /// The message this failure contributes to the tick's `last_error`.
    fn message(&self) -> String {
        match self {
            Self::Restored => {
                "stock summary rebuild failed; pull anchor restored for retry".to_string()
            }
            Self::RestoreFailed(e) => format!(
                "stock summary rebuild failed and the pull anchor could not be restored ({e}); \
                 the summary stays stale until the next movement page or a local sale"
            ),
        }
    }
}

/// The ONE ADR #6 summary rebuild of a pull tick (O-H18).
///
/// Runs after the pull loop, once, when ANY page of the tick carried a
/// `stock.movement` — so a backlog of N movement pages costs one whole-ledger
/// aggregate instead of N. See the call site in `run_tick` for why the
/// ordering is safe and why the flag is tick-scoped rather than per page.
///
/// # Returns
///
/// `None` when the rebuild succeeded (or there was nothing to rebuild);
/// `Some([TickRebuild::Restored])` when it failed and the anchor was put back;
/// `Some([TickRebuild::RestoreFailed])` when it failed and the anchor could
/// not be put back.
///
/// Extracted from the inline loop so the failure contract is reachable from a
/// unit test: the rebuild is an aggregate over the local ledger, and the only
/// thing that makes it fail is a broken local schema.
///
/// On failure the durable pull anchor is RESTORED to `since`/`cursor` — the
/// values this tick captured — because each page already committed its ledger
/// rows and advanced the anchor inside its own transaction, leaving the anchor
/// as the only mechanism that can force a retry. A restore failure is
/// reported, never swallowed: `RestoreFailed` still reaches `last_error`.
async fn rebuild_tick_summary(
    db: &DbConnection,
    since: Option<&str>,
    cursor: Option<&str>,
) -> Option<TickRebuild> {
    let db_clone = db.clone();
    let rebuilt = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Store::new(&conn).rebuild_stock_summary()
    })
    .await;
    match rebuilt {
        Ok(Ok(_)) => return None,
        Ok(Err(e)) => {
            tracing::error!(
                error = %e,
                "failed to rebuild stock summary after pg sync pull"
            );
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                "stock summary rebuild panicked after pg sync pull"
            );
        }
    }

    // Best effort: if even this write fails the next tick's read phase still
    // reports the ledger drift, so nothing is hidden — only the automatic
    // retry is lost, and THAT is what gets reported.
    let db_clone = db.clone();
    let since_owned = since.map(str::to_owned);
    let cursor_owned = cursor.map(str::to_owned);
    let restored = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Store::new(&conn).set_sync_pull_state(since_owned.as_deref(), cursor_owned.as_deref())
    })
    .await;
    match restored {
        Ok(Ok(())) => Some(TickRebuild::Restored),
        Ok(Err(e)) => Some(TickRebuild::RestoreFailed(e.to_string())),
        Err(e) => Some(TickRebuild::RestoreFailed(format!("restore panicked: {e}"))),
    }
}

/// Import a PostgreSQL snapshot, then move the durable pull anchor to the
/// server's oldest retained boundary.
///
/// The anchor is changed only after [`import_snapshot`] succeeds. A failed
/// import therefore leaves the stale anchor intact so the next cycle can
/// retry recovery rather than claiming that the gap was repaired.
fn recover_pg_snapshot(
    store: &Store<'_>,
    snapshot: &crate::transport::SyncSnapshotResponse,
    oldest_available: Option<&str>,
) -> SyncResult<usize> {
    let imported = import_snapshot(store, snapshot)?;
    store.set_sync_pull_state(
        crate::queue::recovery_anchor(oldest_available).as_deref(),
        None,
    )?;
    Ok(imported)
}

/// Apply one page of pulled remote items atomically (SYNC-01 parity with the
/// SQLite daemon).
///
/// Each item is applied via [`SyncQueue::apply_remote_atomic`] — the domain
/// mutation and its idempotency receipt commit in one transaction, and a
/// poison item is dead-lettered after its retry budget. Returns the next
/// durable pull anchor to persist: `Some(max(prev_since, newest created_at))`
/// when the whole page applied (dead-lettered items count as applied), or
/// `None` when a retryable failure requires retaining the current anchor so
/// the next cycle re-pulls the same page. A replayed page never re-applies a
/// mutation (the ledger skips it), so a crash mid-pull is safe.
///
/// The anchor is the page's newest `created_at` — the composite cursor's
/// first key — never `synced_at`, which the remote may leave NULL forever
/// (rows pushed as `pending` are only stamped later). Anchoring on
/// `created_at` means a queue whose rows are never stamped still advances
/// and is never re-pulled in full.
///
/// ADR #6 (O-H18): an applied page REPORTS whether it carried a
/// `stock.movement` item through the second half of its return value. Those
/// items write ONLY the raw delta ledger — the apply path never touches
/// `stock_summary` — so the caller must rebuild the materialized summary
/// from the ledger. This function deliberately does NOT rebuild: it is the
/// per-PAGE seam, and a rebuild here was O(pages × all movements) for one
/// tick's backlog, because every page paid for a whole-ledger aggregate. The
/// pull loop instead OR-folds the flag across every page it applies and does
/// exactly one rebuild per tick, after the loop.
///
/// SYNC-10 parity: a pulled `settings.update`/`settings.change` re-emits
/// `SettingsUpdated` through `settings_sink` after its transaction commits
/// (the same contract as the SQLite daemon), so the app can refetch a
/// setting changed on a remote PostgreSQL terminal.
/// Apply per-item push outcomes to the local offline queue (PG daemon).
///
/// The fourth push-outcome applier in the workspace, alongside
/// `kasirmu_core::sync_client::apply_sync_outcomes` (the immediate path),
/// `daemon::apply_push_results` (the SQLite daemon) and
/// `apply_push_outcomes` in `lib.rs` (the `SyncEngine`). All of them MUST
/// classify outcomes identically: a rejection rule applied by some and not
/// others is the divergent-twin failure this shape has already produced
/// twice (C45 on `lib.rs`, and this one).
///
/// Extracted from the inline loop in `run_cycle` so the classification is
/// reachable from a unit test: `PgTransport` is a concrete struct, so an
/// inline loop could only be exercised by standing up a live PostgreSQL.
///
/// # Duplicate-id replays are not rejections
///
/// A `Rejected` reason carrying the
/// [`kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX`] marker means
/// the server already holds this item id, so the mutation landed on an
/// earlier push and only the local mark was lost (the canonical case: a
/// crash between the server insert and `mark_offline_synced`, then a
/// re-push). Item ids are client-generated UUIDv7 values assigned once at
/// enqueue (`OfflineQueueItem::new`), so a duplicate id can only ever be
/// THIS item. The correct local state is `synced`.
///
/// Routing it to `mark_failed` is silently terminal: push-side
/// `failed` rows have no requeue path (`list_pending_offline` selects
/// `status = 'pending'` only), so the item would be stranded locally forever
/// while sitting durably on the server. Same predicate, same reasoning and
/// same call as `daemon.rs` — one definition, not a second copy.
///
/// # Errors
///
/// Per-item queue failures are logged and the batch continues — one
/// unwritable row must not abort the remaining items — but the first
/// failure is returned, not swallowed. Mirrors
/// `daemon::apply_push_results` exactly.
/// Apply push outcomes locally. Returns the first apply failure, if
/// any: a mark/conflict write that fails leaves the local row
/// pending behind a server-accepted push, and the caller surfaces it
/// as the cycle error rather than reporting a clean tick.
fn apply_push_outcomes(
    queue: &SyncQueue,
    store: &Store<'_>,
    pending: &[OfflineQueueItem],
    results: &[crate::transport::PushOutcome],
) -> Option<String> {
    let mut first_error: Option<String> = None;
    let mut note_error = |msg: String| {
        if first_error.is_none() {
            first_error = Some(msg);
        }
    };
    for (item, outcome) in pending.iter().zip(results.iter()) {
        match outcome {
            crate::transport::PushOutcome::Accepted => {
                if let Err(e) = queue.mark_synced(store, &item.id) {
                    tracing::error!(
                        item_id = %item.id,
                        error = %e,
                        "pg sync daemon: failed to mark item synced"
                    );
                    note_error(format!(
                        "failed to mark pushed item {} synced: {e}",
                        item.id
                    ));
                }
            }
            crate::transport::PushOutcome::Rejected { reason }
                if kasirmu_core::sync_client::is_duplicate_id_rejection(reason) =>
            {
                // Idempotent replay: the server already holds this exact item,
                // so the mutation landed. Mark synced, never failed.
                tracing::info!(
                    item_id = %item.id,
                    "pg sync daemon: duplicate-id replay, item already on server, marking synced"
                );
                if let Err(e) = queue.mark_synced(store, &item.id) {
                    tracing::error!(
                        item_id = %item.id,
                        error = %e,
                        "pg sync daemon: failed to mark duplicate-replay item synced"
                    );
                    note_error(format!(
                        "failed to mark pushed item {} synced: {e}",
                        item.id
                    ));
                }
            }
            crate::transport::PushOutcome::Rejected { reason } => {
                if let Err(e) = queue.mark_failed(store, &item.id, reason) {
                    tracing::error!(
                        item_id = %item.id,
                        error = %e,
                        "pg sync daemon: failed to mark item failed"
                    );
                    note_error(format!("failed to mark push outcome for {}: {e}", item.id));
                }
            }
            crate::transport::PushOutcome::Conflict(server_item) => {
                // SYNC-02 parity: route the conflict through the shared
                // ADR #21 service (version LWW / sale status DAG / stock
                // CRDT merge) instead of blanket mark-synced + re-enqueue,
                // which could resurrect stale remote state.
                if let Err(e) = queue.apply_push_conflict(store, item, server_item) {
                    tracing::error!(
                        item_id = %item.id,
                        action = %item.action,
                        error = %e,
                        "pg sync daemon: conflict resolution failed"
                    );
                    note_error(format!(
                        "failed to apply conflict resolution for {}: {e}",
                        item.id
                    ));
                }
            }
        }
    }

    // Parity with `daemon::apply_push_results` and `lib.rs apply_push_outcomes`:
    // a short results vector leaves the trailing items queued (correct — they
    // must never inherit a neighbour's verdict) but must not pass unremarked,
    // or the cycle reports success over an unacknowledged tail.
    if results.len() != pending.len() {
        tracing::warn!(
            outcomes = results.len(),
            items = pending.len(),
            "pg sync daemon: outcome count mismatch — trailing items stay queued"
        );
        note_error(format!(
            "push returned {} outcome(s) for {} item(s): {} item(s) left unacknowledged",
            results.len(),
            pending.len(),
            pending.len().saturating_sub(results.len()),
        ));
    }
    first_error
}

/// # Returns
///
/// `Some((next_anchor, carried_movement))` — the anchor to persist, plus
/// whether this page applied at least one `stock.movement` and therefore
/// left the derived `stock_summary` stale. `None` means the anchor must be
/// retained (retryable item failure); the caller stops paginating and leaves
/// the rebuild to the next tick.
///
/// The flag is page-scoped, NOT tick-scoped: see the O-H18 note above. It is
/// set unconditionally by ANY `stock.movement` item in the page, even if
/// that item dead-letters or its ledger row turns out to be a replay — over-
/// rebuilding is idempotent (the ledger is authoritative), whereas
/// under-reporting would leave a stale on-hand cache behind an advanced
/// anchor, which is the data bug the rebuild exists to prevent.
fn apply_pulled_page(
    store: &Store<'_>,
    page: &[OfflineQueueItem],
    prev_since: Option<&str>,
    expected_tenant: Option<&str>,
    settings_sink: &SettingsChangedSink,
) -> Option<(String, bool)> {
    let queue = SyncQueue::new();
    let mut page_all_applied = true;
    let mut has_stock_movements = false;

    for remote_item in page {
        // SYNC-APPLY-IGNORES-ITEM-TENANT-01: the pull is scoped to `expected_tenant`,
        // so an item naming a DIFFERENT tenant means the page is not what this terminal
        // asked for — a server-side scoping bug or a tampered page. It must not reach the
        // applier: that path resolves products by bare SKU and writes with the LOCAL
        // tenant, so a foreign `stock.adjusted` would move another tenant's stock in this
        // terminal's catalog. Quarantined on the first attempt with the mismatch named,
        // because retrying cannot change what the row claims. `None` is the UNPAIRED
        // INSTALL — no tenant was requested, so there is nothing to compare against.
        if let Some(expected) = expected_tenant
            && remote_item.tenant_id != expected
        {
            let error = format!(
                "tenant mismatch: the page is scoped to {expected:?} but this item claims {:?}",
                remote_item.tenant_id
            );
            if let Err(e) = store.record_remote_failure(
                &remote_item.id,
                &remote_item.action,
                &remote_item.payload,
                &error,
                1,
            ) {
                page_all_applied = false;
                tracing::error!(item_id = %remote_item.id, error = %e, "could not record a tenant-mismatched remote item");
            } else {
                tracing::error!(
                    item_id = %remote_item.id,
                    action = %remote_item.action,
                    claimed_tenant = %remote_item.tenant_id,
                    expected_tenant = %expected,
                    "refused a remote item from another tenant; quarantined, page anchor advancing"
                );
            }
            continue;
        }
        if remote_item.action == "stock.movement" {
            has_stock_movements = true;
        }
        match queue.apply_remote_atomic_full(store, remote_item) {
            Ok(outcome) => {
                // SYNC-10 parity: a settings change applied from a remote
                // PostgreSQL terminal is re-emitted as `SettingsUpdated` so
                // the UI refetches. The tx committed inside
                // apply_remote_atomic_full before this runs.
                if let Some((key, terminal_id)) = outcome.settings_change {
                    let event = SettingsUpdated {
                        changed_keys: vec![key],
                        terminal_id,
                    };
                    settings_sink(&event);
                }
                if !outcome.applied
                    && store
                        .is_remote_failure_dead_lettered(&remote_item.id)
                        .unwrap_or(false)
                {
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        "remote item remains quarantined; advancing page anchor"
                    );
                }
            }
            Err(e) => {
                let dead_lettered = store
                    .is_remote_failure_dead_lettered(&remote_item.id)
                    .unwrap_or(false);
                if dead_lettered {
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        error = %e,
                        "remote item quarantined after repeated failures; advancing page anchor"
                    );
                } else {
                    page_all_applied = false;
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        error = %e,
                        "failed to atomically apply remote item; retaining pull anchor for retry"
                    );
                }
            }
        }
    }

    if !page_all_applied {
        return None;
    }

    // ADR #6 / O-H18: the rebuild itself is NOT here. Report the page's
    // contribution and let the pull loop rebuild once for the whole tick;
    // see the doc comment above and the loop's post-pull rebuild.

    // Monotonic anchor: take the later of the current anchor and the page's
    // newest `created_at` watermark — the composite cursor's first key, so
    // the durable anchor tracks exactly what the next pull filters on. The
    // remote may never stamp `synced_at` (rows pushed as `pending` stay
    // NULL), so anchoring on `synced_at` could stall the anchor forever and
    // re-pull the whole queue every cycle. `.or()` alone could regress the
    // anchor when the remote returns rows older than `since` (clock skew /
    // late delivery), which would re-fetch history on every cycle. ISO-8601
    // timestamps are fixed-format, so lexicographic ordering equals
    // chronological ordering here.
    crate::daemon::daemon_tick::monotonic_anchor(prev_since, page)
        .map(|anchor| (anchor, has_stock_movements))
}

#[cfg(test)]
#[path = "pg_daemon_tests.rs"]
mod tests;

/// Whether the durable pull anchor moved away from the pair a page was fetched
/// with — an operator rewind (`requeue_remote_failure` nulls `since`) or any
/// concurrent writer landing mid-page. Full-state comparison of both halves, so
/// a moved anchor in either direction is detected.
pub(crate) fn anchor_moved(
    durable_since: Option<&str>,
    durable_cursor: Option<&str>,
    fetched_since: Option<&str>,
    fetched_cursor: Option<&str>,
) -> bool {
    durable_since != fetched_since || durable_cursor != fetched_cursor
}

/// What the tick-end rebuild failure must restore the anchor to.
///
/// Normally the tick's captured (since, cursor): the pages committed ledger
/// rows and advanced the anchor in their own transactions, so putting the anchor
/// back forces the next tick to retry both the failed pages and the rebuild.
///
/// BUT when an operator rewind was detected mid-pull, the tick's in-memory
/// anchor is ahead of the durable one and writing it back would CLOBBER the
/// rewind — the requeued dead-lettered item would never be re-fetched, the exact
/// SYNC-09 harm the mid-pull guard exists to prevent. In that case restore NULL
/// (the operator's own value): the next tick is a full re-pull, which retries
/// the rebuild too, and the idempotency ledger absorbs the replay.
pub(crate) fn rebuild_failure_restore(
    rewound_mid_pull: bool,
    since: Option<&str>,
    cursor: Option<&str>,
) -> (Option<String>, Option<String>) {
    if rewound_mid_pull {
        (None, None)
    } else {
        (since.map(str::to_owned), cursor.map(str::to_owned))
    }
}

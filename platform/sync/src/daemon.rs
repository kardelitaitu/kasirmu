//! Sync Daemon — background task that periodically pushes pending offline
//! mutations to the remote sync server and pulls remote updates.
/*
last audited 25-07-26 by RSA-Agent (platform-sync slice E: daemon deep read)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: exemplary — SYNC-01 durable pull anchor advanced only after the whole page plus the ADR #6 stock_summary rebuild succeed; SYNC-09 mid-pull operator-rewind detection (full-state comparison under the same blocking_lock hold, never clobbers a rewind); exponential backoff capped 60s with random 60-120s jitter rhythm; RUST-05 fail-closed transport for both phases; P1/P4 refresh-once for push (in-tick retry) and pull (documented next-cycle recovery, avoids duplicating apply logic); ADR #11 migration redirects update the local URL on push, pull, and snapshot paths; AnchorExpired triggers snapshot recovery with anchor advance; per-phase join-panic capture into daemon status; prune task archives movements 90d+ and breaks on panic; token refresh keeps the stored key on failure
next: none | perf: blocking DB phases in spawn_blocking
*/
//!
//! The daemon splits each sync cycle into three phases to avoid holding
//! the `Store` (which is `!Send`) across `.await` points:
//!
//! 1. **Read** — lock the DB (via `spawn_blocking`), read config + pending items
//! 2. **Send** — push items to the remote server (async, no DB needed)
//! 3. **Apply** — lock the DB again, mark items synced/failed

use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use rand::RngExt;
use serde::Serialize;
use tokio::sync::{Mutex, Notify, RwLock, watch};

use kasirmu_core::db::Store;
use kasirmu_core::events::SettingsUpdated;
use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::SyncConfig;

use crate::queue::SyncQueue;
use crate::transport::PushOutcome;

#[path = "daemon_tick.rs"]
pub(crate) mod daemon_tick;

/// Base interval; actual per-cycle sleep is randomized 60–120s.
const DEFAULT_SYNC_INTERVAL: Duration = Duration::from_secs(30);

/// Maximum backoff cap in milliseconds (60 s).
const MAX_BACKOFF_MS: u64 = 60_000;

/// Debounce window applied after a [`SyncDaemon::nudge`] wakeup (SYNC-EW).
///
/// After the notifier fires we sleep this long before running a tick.  This
/// coalesces a burst of rapid sale-completion signals (e.g. batch scan) into
/// a single sync cycle instead of hammering the remote endpoint.
const WAKEUP_DEBOUNCE: Duration = Duration::from_millis(1_500);

/// Grace period [`SyncDaemon::stop`] allows the run loop to finish an
/// in-flight sync cycle before giving up and reporting a timeout. A tick
/// performs real HTTP round trips (each bounded by the transport's 30s
/// request ceiling), so a grace shorter than one request cycle — the old
/// fixed 100ms sleep — could never cover an in-flight cycle.
const DAEMON_STOP_GRACE: Duration = Duration::from_secs(30);

/// Highest level on the memory-pressure scale: Android
/// `TRIM_MEMORY_COMPLETE` (80). Reports above it are clamped to it —
/// a garbled or hostile value must not gate sync longer than the
/// real maximum warrants.
pub const MEMORY_PRESSURE_MAX_LEVEL: u8 = 80;

/// Level at or above which the daemon skips its tick: Android
/// `TRIM_MEMORY_BACKGROUND` (40), the point where the process has
/// left the foreground working set and the OS is reclaiming memory
/// from background work. Below it (`TRIM_MEMORY_RUNNING_MODERATE`
/// 5, `RUNNING_LOW` 10, `RUNNING_CRITICAL` 15, `UI_HIDDEN` 20) sync
/// still runs: the cashier is active and the queue should drain.
pub const MEMORY_PRESSURE_THRESHOLD: u8 = 40;

/// How often a reported memory-pressure level halves when no newer
/// report arrives. See [`decayed_memory_pressure_level`].
pub const MEMORY_PRESSURE_DECAY_INTERVAL: Duration = Duration::from_secs(60);

/// The effective memory-pressure level `elapsed` after `level` was
/// reported: clamped to the Android 0..=80 scale, then halved once
/// per whole [`MEMORY_PRESSURE_DECAY_INTERVAL`] elapsed.
///
/// # Why decay at all
///
/// Android's `onTrimMemory` is a one-way signal: it reports rising
/// pressure but does not guarantee a later callback when pressure
/// eases. A gate that trusted the last report forever would let one
/// trim event — or one stale value replayed by a native bridge at
/// startup — wedge background sync for the life of the process.
/// Decaying by elapsed time bounds every report: a threshold report
/// (40) stops gating after 60 s, `TRIM_MEMORY_MODERATE` (60) after
/// 60 s, and even `TRIM_MEMORY_COMPLETE` (80) is down to 40 at 60 s
/// and clear at 120 s. A device still under real pressure keeps
/// receiving trim callbacks, and each fresh report resets both the
/// level and the clock, so sustained pressure still gates.
pub fn decayed_memory_pressure_level(level: u8, elapsed: Duration) -> u8 {
    let clamped = level.min(MEMORY_PRESSURE_MAX_LEVEL);
    let halvings = elapsed.as_secs() / MEMORY_PRESSURE_DECAY_INTERVAL.as_secs();
    if halvings >= 8 {
        0
    } else {
        clamped >> halvings
    }
}

/// The last reported level and when it was reported.
#[derive(Debug)]
struct MemoryPressureState {
    level: u8,
    reported_at: Instant,
}

/// Shared memory-pressure signal gating the daemon's ticks.
///
/// A cheap handle (`Clone`, one `Arc` inside): hand a clone to the
/// native/JNI trim-memory callback and keep the original in the
/// daemon (see [`SyncDaemon::with_memory_pressure_gate`]), or report
/// through [`SyncDaemon::report_memory_pressure`]. Every clone reads
/// and writes the same signal.
///
/// [`MemoryPressureGate::report`] and
/// [`MemoryPressureGate::effective_level`] are safe to call from any
/// thread, including a JNI callback thread: the lock is a plain
/// `std` mutex held only for a field read/write, never across an
/// `.await` or a database lock. Levels follow Android's
/// `onTrimMemory` scale (0 = no pressure, 80 =
/// `TRIM_MEMORY_COMPLETE`); values above 80 are clamped. While the
/// decayed level is at or above [`MEMORY_PRESSURE_THRESHOLD`] both
/// run-loop arms (periodic and nudge) skip their tick — a skip is
/// not a failure and does not feed backoff.
#[derive(Clone, Debug)]
pub struct MemoryPressureGate {
    state: Arc<StdMutex<MemoryPressureState>>,
}

impl MemoryPressureGate {
    /// A fresh gate reporting no pressure. This is the daemon's
    /// default, so existing construction sites are unaffected until
    /// something reports a level.
    pub fn new() -> Self {
        Self {
            state: Arc::new(StdMutex::new(MemoryPressureState {
                level: 0,
                reported_at: Instant::now(),
            })),
        }
    }

    /// Record a pressure report, replacing any previous one and
    /// restarting its decay clock. Reporting a lower level (for
    /// example 0 when the OS says pressure eased) takes effect
    /// immediately rather than waiting out the old report's decay.
    pub fn report(&self, level: u8) {
        let mut state = self.lock();
        state.level = level.min(MEMORY_PRESSURE_MAX_LEVEL);
        state.reported_at = Instant::now();
    }

    /// The current level after elapsed-time decay (see
    /// [`decayed_memory_pressure_level`]).
    pub fn effective_level(&self) -> u8 {
        let state = self.lock();
        decayed_memory_pressure_level(state.level, state.reported_at.elapsed())
    }

    /// Whether ticks are currently gated: the decayed level is at or
    /// above [`MEMORY_PRESSURE_THRESHOLD`].
    pub fn is_pressured(&self) -> bool {
        self.effective_level() >= MEMORY_PRESSURE_THRESHOLD
    }

    /// Lock the state, recovering from poisoning: the guarded value
    /// is two plain fields with no invariant a panicking writer
    /// could break, and a JNI callback must never panic on a poisoned
    /// lock left by some other thread.
    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryPressureState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Default for MemoryPressureGate {
    fn default() -> Self {
        Self::new()
    }
}

/// Compute exponential backoff with full jitter (P-1 spec §Backoff).
///
/// Formula: `rand(0, min(MAX_BACKOFF_MS, 2_000 * 2^failures))` ms.
/// Reset to 0 after a successful sync cycle.
fn compute_backoff(consecutive_failures: u32) -> Duration {
    let base = 2_000u64.saturating_mul(2u64.saturating_pow(consecutive_failures));
    let backoff_ms = std::cmp::min(MAX_BACKOFF_MS, base);
    let jittered = rand::rng().random_range(0..=backoff_ms);
    Duration::from_millis(jittered)
}

/// A daemon-status type whose `running` flag the run loop must clear on
/// EVERY exit path, including a panic (C23).
///
/// Implemented for both status types because the two daemons keep separate
/// structs (`DaemonStatus` here, `crate::pg_daemon::PgDaemonStatus` there) but
/// share this one rule. The accessor exists so `RunningFlagGuard` can be
/// written once instead of duplicated per daemon.
pub trait HasRunningFlag {
    /// Mutable access to the flag the run loop owns while it is alive.
    fn running_mut(&mut self) -> &mut bool;
}

/// Clears a daemon's `running` flag when the run-loop task ends — by return,
/// by early exit, or by panic.
///
/// # Why this is a guard and not a statement after the loop
///
/// Both run loops used to clear `running` with a plain `if` **after** their
/// `loop`, which covers only the normal exit. A panic inside a tick unwinds
/// the spawned task straight past that code, so the flag stayed `true`
/// forever and `start` refused with "already running" for the life of the
/// process — a wedged daemon that no user action could recover. The guard's
/// `Drop` runs during unwinding as well, so the flag can no longer
/// outlive the task that owns it.
///
/// # Ownership rule
///
/// The flag is cleared only when this run **still owns the shutdown slot**.
/// `stop()` consumes the sender before awaiting exit, so a slot that is
/// `Some` again means a newer run has already taken over and this stale
/// task must not clobber the new run's status. That rule is preserved
/// verbatim from the code it replaces.
pub(crate) struct RunningFlagGuard<T: HasRunningFlag + Send + Sync + 'static> {
    status: Arc<RwLock<T>>,
    shutdown_slot: Arc<Mutex<Option<watch::Sender<bool>>>>,
    /// This run's own shutdown sender, used to decide whether the slot still
    /// belongs to us. Compared by channel identity, never by presence.
    own_shutdown: watch::Sender<bool>,
    armed: bool,
}

impl<T: HasRunningFlag + Send + Sync + 'static> RunningFlagGuard<T> {
    /// Arm the guard for a run whose status has just been set to running.
    ///
    /// `own_shutdown` must be the sender this run installed into `shutdown_slot`;
    /// it is what makes supersession detectable. Identity is the only reliable
    /// signal here: the run holds its OWN sender in the slot for its whole
    /// life, so "the slot is `Some`" is true of a healthy run and says
    /// nothing about whether a newer one has taken over.
    pub(crate) fn arm(
        status: Arc<RwLock<T>>,
        shutdown_slot: Arc<Mutex<Option<watch::Sender<bool>>>>,
        own_shutdown: watch::Sender<bool>,
    ) -> Self {
        Self {
            status,
            shutdown_slot,
            own_shutdown,
            armed: true,
        }
    }

    /// Whether this run may still write the status.
    ///
    /// `false` means a newer run installed ITS OWN sender and owns the
    /// status now, so this run must leave it alone. Note the two cases that
    /// must both clear, and why presence alone cannot separate them:
    ///
    /// * `Some(sender)` where the sender IS ours — a healthy run that is
    ///   still looping, or one unwinding from a panic. Clears.
    /// * `None` — `stop()` has already taken our sender, which is the
    ///   normal shutdown. Clears.
    ///
    /// Only `Some(OTHER)` is supersession. An earlier revision tested for
    /// identity alone, which read `None` as "not ours" and left the flag set
    /// after every `stop()` — caught by the lifecycle suite, not by review.
    fn still_owns_slot(slot: &Option<watch::Sender<bool>>, own: &watch::Sender<bool>) -> bool {
        match slot {
            Some(s) => s.same_channel(own),
            None => true,
        }
    }

    /// Clear the flag now, consuming the guard.
    ///
    /// The orderly path calls this explicitly so `stop()`, which awaits the
    /// run-loop task, observes the flag already cleared rather than racing
    /// the guard's drop.
    pub(crate) async fn clear(mut self) {
        self.clear_inner().await;
        self.armed = false;
    }

    /// The shared clear rule, run exactly once.
    async fn clear_inner(&self) {
        {
            let slot: tokio::sync::MutexGuard<'_, Option<watch::Sender<bool>>> =
                self.shutdown_slot.lock().await;
            if !Self::still_owns_slot(&slot, &self.own_shutdown) {
                return;
            }
        }
        let mut s = self.status.write().await;
        *s.running_mut() = false;
    }
}

impl<T: HasRunningFlag + Send + Sync + 'static> Drop for RunningFlagGuard<T> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // Reached only on the paths that skip `clear`: an unwinding panic
        // inside a tick, or cancellation of the run-loop task. This is the
        // path the pre-C23 code could not serve at all.
        //
        // `Drop` cannot await, so both locks are taken non-blockingly. Both
        // are diagnostics locks held only for field writes, so contention is
        // transient; rather than dropping the update, a contended lock is
        // retried on a blocking thread, which cannot itself be abandoned by
        // the runtime tearing down.
        let owns = match self.shutdown_slot.try_lock() {
            Ok(slot) => Self::still_owns_slot(&slot, &self.own_shutdown),
            // Slot contended: treat as owned, since the only writer is a
            // newer run's start, and a wrong "owned" here merely clears a flag
            // the next start sets again.
            Err(_) => true,
        };
        if !owns {
            return;
        }

        if let Ok(mut s) = self.status.try_write() {
            *s.running_mut() = false;
            return;
        }

        // Status write contended: finish the clear on a blocking thread so a
        // panic path cannot silently leave `running` stuck true. The thread
        // WAITS for the lock (`blocking_write`): a one-shot `try_write` here
        // races the current holder and, on losing, drops the clear entirely
        // -- the same wedged flag this guard exists to prevent.
        let status = Arc::clone(&self.status);
        let _ = std::thread::Builder::new()
            .name("running-flag-clear".into())
            .spawn(move || {
                let mut s = status.blocking_write();
                *s.running_mut() = false;
            });
    }
}

/// Sentinel [`DaemonStatus::pending_count`] (and [`crate::pg_daemon::
/// PgDaemonStatus::pending_count`]) reports when the offline queue depth could
/// not be read — kept distinct from `0`, which is a real measurement of an
/// empty queue. Matches `SyncStore::PENDING_COUNT_UNKNOWN` and
/// `HealthResponse::sync_queue_depth` on the cloud server.
pub const PENDING_COUNT_UNKNOWN: i64 = -1;

/// Why a daemon tick deliberately attempted no transport at all.
///
/// The third state beside a clean drained cycle (`last_error: None`,
/// `idle_reason: None`) and a failed/misconfigured cycle
/// (`last_error: Some(..)`, `idle_reason: None`): sync being switched
/// OFF is an operator choice, not a success and not a failure, and a
/// status that cannot say so reads exactly like a drained queue.
/// Enabled-but-incomplete configuration is deliberately NOT an idle
/// reason on either daemon — the operator asked for sync and it
/// cannot run, which is an error naming the missing setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SyncIdleReason {
    /// HTTP sync is disabled (`sync_enabled` is not set).
    SyncDisabled,
    /// PostgreSQL sync is disabled (`pg_sync.enabled` is not set).
    PgSyncDisabled,
}

/// Snapshot of the daemon's current state, observable via [`SyncDaemon::status`].
#[derive(Debug, Clone, Default)]
pub struct DaemonStatus {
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
    /// Number of consecutive failed sync cycles (drives backoff).
    pub consecutive_failures: u32,
    /// Backoff delay applied before the current cycle, if any.
    pub backoff_ms: Option<u64>,
    /// Number of items currently pending in the offline queue, or
    /// [`PENDING_COUNT_UNKNOWN`] when the count could not be read.
    ///
    /// `0` means only a real measurement of an empty queue; it must not also
    /// mean "the read failed", or a terminal reading `sync_status` concludes a
    /// broken daemon's backlog has drained and stops retrying.
    pub pending_count: i64,
}

impl HasRunningFlag for DaemonStatus {
    fn running_mut(&mut self) -> &mut bool {
        &mut self.running
    }
}

/// A reference to a shared DB connection, used by the daemon to create
/// temporary [`Store`] instances inside `spawn_blocking` closures.
pub type DbConnection = Arc<Mutex<rusqlite::Connection>>;

/// Callback invoked after the daemon applies a remote `settings.update`
/// (SYNC-10) so the app can re-emit `SettingsUpdated` for UI reactivity.
///
/// The desktop client wires this to emit the `settings_updated` Tauri event
/// (the same wire shape the frontend `SettingsContext` listens for).
///
/// **Contract — the two daemons fire this differently; a sink wired
/// to both must satisfy the stricter one:**
///
/// - The HTTP [`SyncDaemon`] collects settings events during its
///   blocking apply phase and fires the sink AFTER the database
///   connection lock has dropped (O-M38), inline on the run-loop
///   task. Acquiring the DB lock there cannot deadlock against the
///   daemon, but it would stall the run loop, so keep it brief.
/// - The PostgreSQL daemon fires the sink from its pulled-page apply
///   inside `spawn_blocking` WHILE the database connection lock is
///   still held (the item's transaction has already committed). A
///   sink that acquires the database lock there deadlocks against
///   the mutex the apply phase owns.
///
/// The only contract safe for both is side effects without DB
/// access — a Tauri emit, a bus publish, a channel send — kept brief
/// and non-blocking.
pub type SettingsChangedSink = Arc<dyn Fn(&SettingsUpdated) + Send + Sync>;

/// A background task that periodically syncs the local offline queue with a
/// remote server.
///
/// The daemon reads `SyncConfig` from the database settings on every tick,
/// so configuration changes take effect on the next cycle without restarting.
pub struct SyncDaemon {
    interval: Duration,
    status: Arc<RwLock<DaemonStatus>>,
    shutdown_tx: Arc<Mutex<Option<watch::Sender<bool>>>>,
    /// Join handle of the spawned run-loop task. [`SyncDaemon::stop`]
    /// awaits it (bounded by [`DAEMON_STOP_GRACE`]) so a stop observes
    /// the actual loop exit — and the `running` flag being cleared —
    /// instead of guessing with a sleep.
    worker: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    settings_sink: SettingsChangedSink,
    /// Notifier for event-triggered wakeups (SYNC-EW). Call
    /// [`SyncDaemon::nudge`] to wake the run loop early. The loop
    /// debounces rapid taps with a short `WAKEUP_DEBOUNCE` pause before
    /// running a tick.
    wakeup: Arc<Notify>,
    /// Memory-pressure signal gating both run-loop arms. Fresh
    /// (unpressured) by default; see [`MemoryPressureGate`].
    memory_pressure: MemoryPressureGate,
    /// Whether ticks run the pull phase. `true` by default; a
    /// push-only terminal sets it `false` (see
    /// [`SyncDaemon::with_pull_enabled`]).
    pull_enabled: bool,
}

/// Read sync configuration and pending offline items from a database
/// connection. Extracted from the daemon's tick so the read phase is
/// independently testable. (Named in prose rather than linked: `run_tick` is
/// `pub(super)` in the private `daemon_tick` module, so an intra-doc link cannot
/// resolve it and the deny-warnings doc build fails.)
///
/// Returns `Ok((config, pending, idle_reason))`. Exactly one of the
/// three tick states is described: `config` is `Some` and the tick
/// runs; or sync is DISABLED, `config` is `None` and `idle_reason`
/// says so; or `Err(msg)` — the queue could not be read, a setting
/// could not be read, or sync is enabled with no `sync_server_url`.
/// The queue read is NOT collapsed into an empty vector: an empty
/// push list is indistinguishable from a healthy idle terminal, so a failed
/// read reported as `[]` would tell the operator the backlog drained when it
/// was in fact unreadable. The error propagates to the daemon's `read_error`,
/// which surfaces on `last_error` rather than looking like a clean cycle.
/// Enabled-but-unconfigured gets the same refusal the PG lane makes
/// for an incomplete target: the operator asked for sync, so a clean
/// idle-looking cycle would hide a backlog that can never drain.
/// Only the deliberate OFF state idles, and it names itself.
/// Maximum items pushed in a single daemon cycle to prevent OOM/timeouts on low-RAM devices (Section 18 Sync Policy).
pub const DEFAULT_MAX_OUTBOX_BATCH_ITEMS: usize = 100;

/// What one daemon cycle reads before it pushes: the resolved sync config (or
/// the deliberate OFF state), the batch of pending outbox items, and the reason
/// the cycle is idling when there is one. Named rather than written inline in
/// the signature so the `Result` stays readable at every call site.
pub(crate) type SyncCycleInputs = (
    Option<SyncConfig>,
    Vec<kasirmu_core::offline::OfflineQueueItem>,
    Option<SyncIdleReason>,
);

pub(crate) fn read_config_and_pending(
    conn: &rusqlite::Connection,
) -> Result<SyncCycleInputs, String> {
    let store = Store::new(conn);
    // Classify BEFORE collapsing to `Option<SyncConfig>`:
    // `from_settings` answers `None` for disabled, for enabled with
    // no URL, and (via `.ok()`) for an unreadable setting alike, and
    // those three must not share one clean-looking status.
    let enabled =
        Settings::is_sync_enabled(conn).map_err(|e| format!("could not read sync_enabled: {e}"))?;
    let (config, idle_reason) = if !enabled {
        (None, Some(SyncIdleReason::SyncDisabled))
    } else {
        let server_url = Settings::get_sync_server_url(conn)
            .map_err(|e| format!("could not read sync_server_url: {e}"))?;
        // Whitespace-only is the empty value one spelling over: it
        // must report as the missing setting, not build a config
        // aimed at a blank target (the PG lane trims its target
        // fields the same way). A padded valid URL still means the
        // target it names — `validated_base_url` trims at transport
        // construction.
        if server_url
            .as_deref()
            .is_none_or(|url| url.trim().is_empty())
        {
            return Err(
                "sync is enabled but sync_server_url is not configured; refusing to report a clean idle cycle"
                    .into(),
            );
        }
        // Enabled with a URL: a `None` or `Err` here is a config read
        // failure (e.g. the stored API key does not decrypt), which
        // is an error state, never an idle one.
        let config = SyncConfig::from_settings(&store)
            .map_err(|e| format!("could not read sync configuration: {e}"))?
            .ok_or_else(|| {
                "sync is enabled but its configuration could not be read; refusing to report a clean idle cycle"
                    .to_string()
            })?;
        (Some(config), None)
    };
    let pending = store
        .list_pending_offline_for_push_bounded(DEFAULT_MAX_OUTBOX_BATCH_ITEMS)
        .map_err(|e| {
            format!("could not read the offline queue; refusing to report an empty push list: {e}")
        })?;
    Ok((config, pending, idle_reason))
}

/// ADR sync-auth-hardening P1: request a fresh token and persist it as the
/// API key. Returns `true` when a new key was stored. Callers invoke this
/// once after an `AuthExpired` and never loop on it.
async fn refresh_persisted_api_key(db: &DbConnection, server_url: &str) -> bool {
    // ADR sync-auth-hardening P3: prefer terminal client credentials when
    // the device is paired; fall back to the admin key / open mint.
    let (terminal_id, terminal_secret, demoted) = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            // A decrypt failure is NOT "unpaired". `get_sync_terminal_secret`
            // fails closed on a value with ciphertext shape that decrypts
            // under no derivation; collapsing that into `None` silently
            // demotes this call to the admin-key fallback below, which is a
            // WEAKER auth path chosen by an integrity failure rather than by
            // configuration. Logged at error so the operator can tell the two
            // apart; the `None` still routes to the fallback deliberately.
            let (terminal_id, id_demoted) = match Settings::get_sync_terminal_id(store.conn()) {
                Ok(v) => (v, false),
                Err(e) => {
                    tracing::error!(
                        error = %e,
                        "sync terminal id could not be decrypted; falling back to admin-key auth"
                    );
                    (None, true)
                }
            };
            let (terminal_secret, secret_demoted) = match Settings::get_sync_terminal_secret(store.conn()) {
                Ok(v) => (v, false),
                Err(e) => {
                    tracing::error!(
                        error = %e,
                        "sync terminal secret could not be decrypted; falling back to admin-key auth"
                    );
                    (None, true)
                }
            };
            // Demoted = paired credential undecryptable or half-present.
            // Such a fallback must not present the legacy full_access
            // opt-in: an integrity failure must not widen privilege.
            let demoted = id_demoted
                || secret_demoted
                || terminal_id.is_some() != terminal_secret.is_some();
            (terminal_id, terminal_secret, demoted)
        })
        .await
        .unwrap_or((None, None, true))
    };
    let token = match (terminal_id, terminal_secret) {
        (Some(id), Some(secret)) => {
            kasirmu_core::sync_client::request_token_client_credentials(server_url, &id, &secret)
                .await
        }
        _ if demoted => {
            kasirmu_core::sync_client::request_token_demoted_fallback(
                server_url,
                kasirmu_core::sync_client::admin_key_from_env().as_deref(),
            )
            .await
        }
        _ => {
            kasirmu_core::sync_client::request_token(
                server_url,
                kasirmu_core::sync_client::admin_key_from_env().as_deref(),
            )
            .await
        }
    };
    // A 200 mint carrying a garbled token value (blank, or
    // whitespace/control-bearing) has not minted a usable
    // credential: the transport construction gate refuses every
    // such shape, so persisting it would overwrite the stored key
    // with a value no later cycle can present — and a blank value
    // would let the retry push ride unauthenticated. Fail closed
    // exactly like a refused mint; the stored key stays untouched.
    // The value itself is never logged.
    let Some(key) = token
        .token
        .filter(|_| token.ok)
        .filter(|key| !key.is_empty() && !key.chars().any(|c| c.is_whitespace() || c.is_control()))
    else {
        tracing::warn!(
            status = %token.status,
            "sync token refresh failed — sync stays on the stored key"
        );
        return false;
    };
    let db_clone = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        match Settings::set_sync_api_key(store.conn(), &key) {
            Ok(()) => true,
            Err(e) => {
                tracing::error!(error = %e, "persisting refreshed sync API key failed");
                false
            }
        }
    })
    .await
    .unwrap_or(false)
}

/// Apply push outcomes to the local queue (blocking DB work, spawned off the
/// async runtime). Returns an error message when the apply phase itself
/// failed (spawn panic); per-item failures are logged, mirroring the original
/// inline apply block exactly.
async fn apply_push_results(
    db: &DbConnection,
    pending: Vec<kasirmu_core::offline::OfflineQueueItem>,
    results: Vec<PushOutcome>,
) -> Option<String> {
    let db_clone = db.clone();
    // Captured before `pending`/`results` move into the closure.
    let pending_len = pending.len();
    let results_len = results.len();
    let outcome = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        let mut synced_ids = Vec::new();
        // The first apply failure, returned to the caller: a mark or
        // conflict write that fails leaves the local row pending
        // behind a server-accepted push, and reporting a clean cycle
        // hides a broken local DB from the operator (the count
        // mismatch below already surfaces for the same reason).
        let mut first_error: Option<String> = None;

        for (local, outcome) in pending.iter().zip(results.iter()) {
            match outcome {
                PushOutcome::Accepted => {
                    synced_ids.push(local.id.clone());
                }
                PushOutcome::Rejected { reason }
                    if kasirmu_core::sync_client::is_duplicate_id_rejection(reason) =>
                {
                    // Idempotent replay — the server already holds this exact
                    // item (same client-generated id), so the mutation landed.
                    // Mark synced, not failed: push-side failed items are
                    // terminal (no requeue), so a crash-then-repush would
                    // otherwise strand a successfully-synced item forever.
                    // Shares the DUPLICATE_ID_REJECTION_PREFIX predicate with
                    // the immediate apply_sync_outcomes path.
                    tracing::info!(
                        item_id = %local.id,
                        "sync push duplicate-id replay: item already on server, marking synced"
                    );
                    synced_ids.push(local.id.clone());
                }
                PushOutcome::Rejected { reason } => {
                    if let Err(e) = store.mark_offline_failed(&local.id, reason) {
                        tracing::error!(
                            item_id = %local.id,
                            error = %e,
                            "sync daemon: failed to mark item failed"
                        );
                        if first_error.is_none() {
                            first_error =
                                Some(format!("failed to mark push outcome for {}: {e}", local.id));
                        }
                    }
                }
                PushOutcome::Conflict(server_item) => {
                    if let Err(e) = queue.apply_push_conflict(&store, local, server_item) {
                        tracing::error!(
                            item_id = %local.id,
                            error = %e,
                            "sync daemon: failed to apply conflict resolution"
                        );
                        if first_error.is_none() {
                            first_error = Some(format!(
                                "failed to apply conflict resolution for {}: {e}",
                                local.id
                            ));
                        }
                    }
                }
            }
        }

        if !synced_ids.is_empty()
            && let Err(e) = store.mark_offline_synced_batch(&synced_ids)
        {
            tracing::error!(
                count = synced_ids.len(),
                error = %e,
                "sync daemon: failed to mark batch synced"
            );
            if first_error.is_none() {
                first_error = Some(format!(
                    "failed to mark {} pushed item(s) synced: {e}",
                    synced_ids.len()
                ));
            }
        }
        first_error
    })
    .await;

    // See `lib.rs apply_push_outcomes`: a short results vector leaves the
    // trailing items queued (correct) but must be reported rather than
    // absorbed into a successful cycle.
    if results_len != pending_len {
        tracing::warn!(
            outcomes = results_len,
            items = pending_len,
            "sync daemon: outcome count mismatch — trailing items stay queued"
        );
        return Some(format!(
            "push returned {results_len} outcome(s) for {pending_len} item(s): {} item(s) left unacknowledged",
            pending_len.saturating_sub(results_len),
        ));
    }

    match outcome {
        Ok(first_error) => first_error,
        Err(e) => Some(format!("apply push phase: {e}")),
    }
}

/// Outcome of one prune cycle: how many item groups archived, a
/// ledger failure the loop logs and survives, or a blocking-task
/// panic that ends the loop (the DB handle itself is suspect).
#[derive(Debug, PartialEq, Eq)]
enum PruneOutcome {
    Archived(usize),
    Failed(String),
    Panicked(String),
}

/// One prune cycle: archive stock movements past the 90-day
/// retention window, at most 50 item groups per cycle (ADR #6 Q4 /
/// P-1). Extracted from [`SyncDaemon::start_prune_task`]'s loop so
/// the retention contract is testable without waiting out the
/// 60-120s jitter; the loop owns only cadence and logging.
async fn prune_once(db: &DbConnection) -> PruneOutcome {
    let db = db.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        let store = Store::new(&conn);
        store.archive_stock_movements(90, 50)
    })
    .await;

    match result {
        Ok(Ok(count)) => PruneOutcome::Archived(count),
        Ok(Err(e)) => PruneOutcome::Failed(e.to_string()),
        Err(join_err) => PruneOutcome::Panicked(join_err.to_string()),
    }
}

/// Run one tick unless memory pressure gates it — the single seam
/// both run-loop arms (periodic and nudge) go through, so the gate
/// cannot apply to one arm and not the other.
///
/// Returns `Some(had_error)` when the tick ran, for the caller's
/// consecutive-failure/backoff accounting, and `None` when the tick
/// was skipped. A skip logs once, touches no status field, and is
/// neither a success nor a failure: the caller leaves its failure
/// count exactly as it was, so backoff does not grow, because the
/// device being short of memory says nothing about the server.
async fn tick_unless_pressured(
    db: &DbConnection,
    daemon_status: &Arc<RwLock<DaemonStatus>>,
    settings_sink: &SettingsChangedSink,
    gate: &MemoryPressureGate,
    options: daemon_tick::TickOptions,
) -> Option<bool> {
    let level = gate.effective_level();
    if level >= MEMORY_PRESSURE_THRESHOLD {
        tracing::warn!(
            level,
            threshold = MEMORY_PRESSURE_THRESHOLD,
            "sync daemon tick skipped: memory pressure at or above threshold"
        );
        return None;
    }
    daemon_tick::run_tick(db, daemon_status, settings_sink, options).await;
    Some(daemon_status.read().await.last_error.is_some())
}

impl SyncDaemon {
    /// Create a new sync daemon.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a new sync daemon with a custom interval.
    pub fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            ..Self::default()
        }
    }

    /// Share a memory-pressure gate with the native/JNI trim-memory
    /// callback: reports through any clone of `gate` gate this
    /// daemon's ticks (see [`MemoryPressureGate`]). Without this the
    /// daemon owns a fresh gate reachable through
    /// [`SyncDaemon::memory_pressure_gate`] and
    /// [`SyncDaemon::report_memory_pressure`]. Swapping the gate
    /// takes effect on the next [`SyncDaemon::start`]; reports
    /// through clones of the gate a running loop already holds take
    /// effect immediately.
    pub fn with_memory_pressure_gate(mut self, gate: MemoryPressureGate) -> Self {
        self.memory_pressure = gate;
        self
    }

    /// Enable or disable the pull phase of every tick. Enabled by
    /// default. A push-only terminal (`false`) still pushes its
    /// offline queue on the normal cadence, but never pulls: the
    /// durable pull anchor is untouched, `last_pulled` reports 0,
    /// and no pull error can fail the cycle. The licence ride-along
    /// still runs — it is independent of data sync by design, and a
    /// revocation notice must reach a push-only till too. Takes
    /// effect on the next [`SyncDaemon::start`].
    pub fn with_pull_enabled(mut self, pull_enabled: bool) -> Self {
        self.pull_enabled = pull_enabled;
        self
    }

    /// Start the background sync daemon.
    ///
    /// Spawns a `tokio` task that periodically:
    /// 1. Reads `SyncConfig` + pending items from the DB (blocking)
    /// 2. Pushes pending items to the remote server (async)
    /// 3. Updates item statuses in the DB (blocking)
    ///
    /// Config is read from the DB every tick, so setting changes take
    /// effect on the next cycle without restarting.
    ///
    /// Returns `true` when a new daemon task was spawned, `false` when the
    /// daemon was already running. The boolean is an explicit report — the
    /// historical silent no-op made an already-running start
    /// indistinguishable from a fresh one at the IPC boundary.
    pub async fn start(&self, db: DbConnection) -> bool {
        self.start_inner(db, self.settings_sink.clone()).await
    }

    /// Start the background sync daemon with a custom settings-change sink
    /// (SYNC-10).
    ///
    /// The sink is invoked after each remote `settings.update` the pull
    /// phase applies, carrying the changed key and its originating terminal
    /// — the desktop client uses this to emit the `settings_updated` Tauri
    /// event so the UI refetches a setting changed on another terminal.
    /// Returns `true` when a new daemon task was spawned, `false` when one
    /// was already running (same contract as [`SyncDaemon::start`]).
    pub async fn start_with_sink(
        &self,
        db: DbConnection,
        settings_sink: SettingsChangedSink,
    ) -> bool {
        self.start_inner(db, settings_sink).await
    }

    /// Shared start path used by [`SyncDaemon::start`] and
    /// [`SyncDaemon::start_with_sink`]. Returns `true` when a new daemon
    /// task was spawned, `false` when one was already running.
    async fn start_inner(&self, db: DbConnection, settings_sink: SettingsChangedSink) -> bool {
        if self.is_running().await {
            tracing::warn!("sync daemon is already running");
            return false;
        }

        let (tx, rx) = watch::channel(false);
        let shutdown_slot = Arc::clone(&self.shutdown_tx);
        // A clone for the guard: it must be able to tell "the slot still
        // holds MY sender" from "a newer run replaced it", and only a
        // same-channel comparison answers that. Cloning a watch::Sender
        // shares one channel, so identity survives the move into the slot.
        let own_shutdown = tx.clone();
        *shutdown_slot.lock().await = Some(tx);

        let interval = self.interval;
        let daemon_status = Arc::clone(&self.status);
        let wakeup_clone = Arc::clone(&self.wakeup);
        let memory_pressure = self.memory_pressure.clone();
        let tick_options = daemon_tick::TickOptions {
            pull_enabled: self.pull_enabled,
        };

        {
            let mut s = daemon_status.write().await;
            s.running = true;
            s.last_error = None;
            s.idle_reason = None;
        }

        let worker = tokio::spawn(async move {
            // C23: own the `running` flag for the whole life of this task, so a
            // panic inside a tick clears it during unwinding. The previous
            // code cleared it only after the loop, which a panic skips
            // entirely — leaving `running = true` and `start` refusing with
            // "already running" until the process restarted.
            let _running_guard = RunningFlagGuard::arm(
                Arc::clone(&daemon_status),
                Arc::clone(&shutdown_slot),
                own_shutdown,
            );

            // Re-shadow `rx` as `mut` so the `async move` block can borrow
            // it mutably through the `select!` macro below.
            let mut rx = rx;
            let mut consecutive_failures: u32 = 0;

            if interval == DEFAULT_SYNC_INTERVAL {
                tracing::info!("sync daemon started interval_range_secs=60..=120");
            } else {
                tracing::info!(interval_ms = interval.as_millis(), "sync daemon started");
            }

            loop {
                // Compute sleep duration: backoff for failures, normal
                // random interval for the standard daemon rhythm, or a
                // fixed custom interval (e.g. for tests — backoff is
                // bypassed to avoid stalling fast test loops).
                let sleep_dur = if consecutive_failures > 0 && interval == DEFAULT_SYNC_INTERVAL {
                    let backoff = compute_backoff(consecutive_failures);
                    {
                        let mut s = daemon_status.write().await;
                        s.backoff_ms = Some(backoff.as_millis() as u64);
                    }
                    tracing::warn!(
                        failures = consecutive_failures,
                        backoff_ms = backoff.as_millis(),
                        "backing off after sync failure"
                    );
                    backoff
                } else if interval == DEFAULT_SYNC_INTERVAL {
                    {
                        let mut s = daemon_status.write().await;
                        s.backoff_ms = None;
                    }
                    Duration::from_secs(rand::rng().random_range(60..=120))
                } else {
                    {
                        let mut s = daemon_status.write().await;
                        s.backoff_ms = None;
                    }
                    interval
                };

                tokio::select! {
                    _ = tokio::time::sleep(sleep_dur) => {
                        // Track consecutive failures for backoff on the
                        // next cycle. Reset to 0 on success. A
                        // memory-pressure skip (`None`) is neither:
                        // the failure count stays untouched.
                        if let Some(had_error) = tick_unless_pressured(
                            &db,
                            &daemon_status,
                            &settings_sink,
                            &memory_pressure,
                            tick_options,
                        )
                        .await
                        {
                            if had_error {
                                consecutive_failures += 1;
                            } else {
                                consecutive_failures = 0;
                            }
                            let mut s = daemon_status.write().await;
                            s.consecutive_failures = consecutive_failures;
                        }
                    }
                    res = rx.changed() => {
                        if res.is_err() || *rx.borrow() {
                            tracing::info!("sync daemon shutting down");
                            break;
                        }
                    }
                    // SYNC-EW: event-triggered wakeup path.
                    //
                    // A call to `nudge()` (e.g. after a cashier completes a
                    // sale) fires this arm instead of waiting for the next
                    // periodic tick. We sleep WAKEUP_DEBOUNCE first to
                    // coalesce rapid bursts (batch scans, multi-tap) into a
                    // single network round-trip, then run a normal tick.
                    // Consecutive-failure tracking and backoff are updated
                    // identically to the periodic arm so the two paths are
                    // interchangeable from a reliability standpoint.
                    _ = wakeup_clone.notified() => {
                        tracing::debug!(
                            debounce_ms = WAKEUP_DEBOUNCE.as_millis(),
                            "sync daemon woken by nudge — debouncing"
                        );
                        tokio::time::sleep(WAKEUP_DEBOUNCE).await;
                        // Same memory-pressure gate and failure
                        // accounting as the periodic arm (checked
                        // after the debounce, so pressure reported
                        // during it still gates this tick).
                        if let Some(had_error) = tick_unless_pressured(
                            &db,
                            &daemon_status,
                            &settings_sink,
                            &memory_pressure,
                            tick_options,
                        )
                        .await
                        {
                            if had_error {
                                consecutive_failures += 1;
                            } else {
                                consecutive_failures = 0;
                            }
                            let mut s = daemon_status.write().await;
                            s.consecutive_failures = consecutive_failures;
                        }
                    }
                }
            }

            // Clear `running` on the orderly path, before the guard's Drop
            // would do it: `stop()` awaits this task so it observes the flag
            // already cleared, and clearing here keeps that ordering explicit
            // rather than dependent on drop timing. A panic never reaches
            // this line — the guard covers that case.
            _running_guard.clear().await;
        });

        *self.worker.lock().await = Some(worker);
        true
    }

    /// Start a background pruning task that calls [`Store::archive_stock_movements`]
    /// on the local database (ADR #6 Q4 / P-1 Ledger Retention).
    ///
    /// Runs independently of the sync daemon with a random sleep interval of
    /// 60-120 seconds, matching the daemon's rhythm. The task is fire-and-
    /// forget — it runs until the process exits.
    pub fn start_prune_task(db: DbConnection) {
        tokio::spawn(async move {
            tracing::info!("prune daemon started interval_range_secs=60..=120");

            loop {
                let sleep_dur = Duration::from_secs(rand::rng().random_range(60..=120));
                tokio::time::sleep(sleep_dur).await;

                match prune_once(&db).await {
                    PruneOutcome::Archived(count) => {
                        if count > 0 {
                            tracing::info!(count, "prune cycle: archived stock movements");
                        }
                    }
                    PruneOutcome::Failed(e) => {
                        tracing::error!(error = %e, "prune cycle failed");
                    }
                    PruneOutcome::Panicked(join_err) => {
                        tracing::error!(error = %join_err, "prune spawn_blocking panicked");
                        break;
                    }
                }
            }
        });
    }

    /// Gracefully stop the background sync daemon.
    ///
    /// Signals the run loop and then WAITS for it to exit — including an
    /// in-flight sync cycle — for up to [`DAEMON_STOP_GRACE`]. Returns
    /// `true` when the loop exit was observed (so `running` is cleared and
    /// an immediate [`SyncDaemon::start`] can take over); `false` means
    /// the grace expired with the loop still running — the timeout is
    /// reported to the caller and logged, never pretended away. The loop
    /// keeps exiting in the background and clears `running` when done.
    pub async fn stop(&self) -> bool {
        if let Some(tx) = self.shutdown_tx.lock().await.take() {
            let _ = tx.send(true);
        }
        let Some(worker) = self.worker.lock().await.take() else {
            return true;
        };
        match tokio::time::timeout(DAEMON_STOP_GRACE, worker).await {
            Ok(_) => true,
            Err(_) => {
                tracing::error!(
                    grace_ms = DAEMON_STOP_GRACE.as_millis() as u64,
                    "sync daemon stop timed out — the run loop is still finishing its cycle in the background"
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
    pub async fn status(&self) -> DaemonStatus {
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

    /// Signal the run loop to wake up and run a sync tick immediately
    /// (SYNC-EW — event-triggered wakeup).
    ///
    /// Safe to call from any thread/task while the daemon is running or
    /// stopped: if the daemon is not running the notification is stored and
    /// consumed on the next [`SyncDaemon::start`]. Calling `nudge` multiple
    /// times before the debounce window expires coalesces into a single tick
    /// because [`tokio::sync::Notify`] does not queue — it sets at most one
    /// pending notification.
    pub fn nudge(&self) {
        self.wakeup.notify_one();
    }

    /// A clone of this daemon's memory-pressure gate, for handing
    /// to a native/JNI trim-memory callback. Every clone shares the
    /// one signal the run loop reads (see [`MemoryPressureGate`]).
    pub fn memory_pressure_gate(&self) -> MemoryPressureGate {
        self.memory_pressure.clone()
    }

    /// Report a memory-pressure level (Android `onTrimMemory`
    /// scale, 0..=80, clamped) to this daemon's gate. Convenience
    /// for callers that hold the daemon rather than a gate clone;
    /// safe from any thread.
    pub fn report_memory_pressure(&self, level: u8) {
        self.memory_pressure.report(level);
    }

    /// Whether ticks run the pull phase (see
    /// [`SyncDaemon::with_pull_enabled`]).
    pub fn pull_enabled(&self) -> bool {
        self.pull_enabled
    }

    /// Return a clone of the underlying wakeup [`Arc<Notify>`], for
    /// native/JNI code that cannot hold the daemon itself.
    ///
    /// Call `notify_one()` on the handle to wake the run loop —
    /// exactly what [`SyncDaemon::nudge`] does. It is safe from any
    /// thread. Notifications coalesce: `Notify` stores at most one
    /// pending permit, so a burst of `notify_one()` calls before the
    /// loop next waits produces one debounced tick, never a queue of
    /// them. A notification sent while the daemon is not running is
    /// stored and consumed by the next [`SyncDaemon::start`], which
    /// then ticks after the usual debounce. Holding the handle does
    /// not keep the daemon alive and does not start it.
    pub fn wakeup_handle(&self) -> Arc<Notify> {
        Arc::clone(&self.wakeup)
    }
}

impl Default for SyncDaemon {
    fn default() -> Self {
        Self {
            interval: DEFAULT_SYNC_INTERVAL,
            status: Arc::new(RwLock::new(DaemonStatus::default())),
            shutdown_tx: Arc::new(Mutex::new(None)),
            worker: Arc::new(Mutex::new(None)),
            settings_sink: Arc::new(|_: &SettingsUpdated| {}),
            wakeup: Arc::new(Notify::new()),
            memory_pressure: MemoryPressureGate::new(),
            pull_enabled: true,
        }
    }
}

#[cfg(test)]
#[path = "daemon_tests.rs"]
mod tests;

/*
findings: DB connection with foreign_keys ON + WAL (documented); kernel Drop with bounded lock-retry; test-only in-memory mock constructor. Prior findings preserved: unsafe env::set_var removed (C-2), terminal_id typed field, M-4 logging, M-5 plugin task handle. 0 production unwrap/expect (the in-memory Connection::open_in_memory().unwrap() at state.rs is test-constructor scope).
next: none | perf: Arc-clones on checkout hot path (carried)
SQLCipher: RETIRED 2026-10-04, not pending work. The plan is
docs/archived/sqlcipher-migration-plan.md ('Status: NEVER ADOPTED -
superseded'); its checklist is deliberately left unchecked, and
docs/decisions/2026-07-10-workspace-type-instance-design.md already
records the correction (2026-09-12: no file-level encryption exists; the
HMAC binding is a detection layer, not prevention). At-rest protection
landed at the SETTINGS layer instead: secret values are encrypted (enc:v1)
and non-exportable keys are filtered from every portable-package lane
(.kasirpkg; the legacy .ozpkg name is still accepted for compatibility) via
Settings::load_exportable -> IngestPolicy::PortablePackage, which resolves
through is_non_exportable_setting_key
(platform/core/src/settings/keys.rs:577) plus is_manager_owned_key. The
residual exposure the plan named is real and must not be read as pending:
an unfiltered .db / .backup.db snapshot (Store::backup,
crates/kasirmu-core/src/db/mod.rs:308) is PLAINTEXT and carries everything,
so it must never be handed to anyone.
*/

//! `AppState` — the long-lived state managed by Tauri and reached via
//! `State<'_, AppState>` in every command.
//!
//! Holds:
//! - A `rusqlite::Connection` (behind a `tokio::sync::Mutex`) for DB access.
//! - A `DriverRegistry` from `kasirmu_hal` for hardware access.
//! - The Tauri `AppHandle` for emitting events back to the front-end.
//!
//! `AppState::new` opens the local SQLite database, runs migrations, and
//! creates an empty `DriverRegistry`. `AppState::new` does not populate it:
//! the registry is filled after `manage()` by the hardware bootstrap daemon
//! in `lib.rs`, which reads the saved `TerminalProfile` through
//! `platform_startup::hardware`. The field starts empty so a failure to read
//! the profile cannot prevent the app from starting, and the front end never
//! assumes a particular device is present.
//!
//! # Connection pooling
//!
//! The `Mutex<Connection>` here is a single-connection placeholder. A
//! real deployment will switch to `r2d2_sqlite` or `deadpool-sqlite`
//! so that Tauri commands can issue concurrent reads (the `rust-backend`
//! skill prescribes this; switching is mechanical).
//!
//! # Sync primitive convention (M-1)
//!
//! | Primitive | Where | Why |
//! |-----------|-------|-----|
//! | `tokio::sync::Mutex` | Every async-accessible field (`db`, `kernel`, `plugins`, `scanner_cancel`, `terminal_id`) | `.lock().await` is required in Tauri command handlers; calling `.lock()` on `std::sync::Mutex` from async code blocks the tokio worker thread. |
//! | `std::sync::RwLock` | `session_store`, `kds_queue_cache` (both behind `Arc`) | Accessed from both sync (`resolve_session`, `create_session`) and async (`session cleanup daemon`) code. `tokio::sync::RwLock::read()` would panic if called from sync context without a blocking wrapper. Keep `std::sync::RwLock` and wrap async access with `tokio::task::spawn_blocking` when necessary. `kds_queue_cache` is the same shape for a sharper reason: its reader is the LAN `KdsQueueProvider`, a plain `Fn()` running synchronously inside the per-peer accept task — no await is possible there. |
//! | `std::sync::mpsc` | `inventory_pubsub_shutdown` only | Used from `Drop` which is sync-only. Tokio channels don't implement `Sync` and would require an async `Drop` bound. |
//! | `Arc<AtomicU64>` | Plugin change-refusal counter | Lock-free counter set by the `notify` callback (sync) and read by the UI (async). Correct by design — no `.lock()` at all. |
//!
//! **Rule of thumb:** When adding a new field to `AppState`, default to
//! `tokio::sync::Mutex` unless the field is accessed exclusively from
//! sync code (e.g. `Drop`, `notify` callbacks). If you must use
//! `std::sync::Mutex`, document why in the field's doc comment.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use kasirmu_security::mask::mask_token;

use kasirmu_core::cache::Cache;
use kasirmu_plugin::PluginManager;
use notify::Watcher as _;

use rusqlite::Connection;
use rusqlite::OptionalExtension;
use tauri::AppHandle;
use tauri::Manager;
use tokio::sync::{Mutex, oneshot};

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_hal::DriverRegistry;
use platform_core::StoreDatabaseManager;
use platform_kernel::Kernel;
use platform_sync::daemon::SyncDaemon;
use platform_sync::pg_daemon::PgSyncDaemon;

use crate::error::AppError;

/// Store-database opening and its stale-`-shm` recovery (C28 size reduction).
mod db_open;
pub(crate) use db_open::open_store_connection;
// Re-exported for `state_tests.rs`, which reaches these through `use super::*`.
#[cfg(test)]
pub(crate) use db_open::{shm_path_for, sqlite_header_uses_wal};

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const COMPUTERNAME_ENV: &str = "COMPUTERNAME";
const HOSTNAME_ENV: &str = "HOSTNAME";

/// Device id the multi-terminal startup lookup names this machine by:
/// `COMPUTERNAME` when it names one, else `HOSTNAME`, else none.
///
/// Pure decision inner for [`AppState::new`], split from the env reads
/// so the precedence is testable without mutating process env. Each
/// candidate goes through the foundation identity seam's
/// strict-control classifier -- the same one the bridge boot/health
/// doors use -- so a blank or control-carrying value is no id at all
/// and must not shadow the next name (an environment exporting
/// `COMPUTERNAME=` would otherwise leave a bound terminal unpinned at
/// startup: `terminal_id` stays `None`, so inventory pub/sub and sale
/// attribution lose the terminal the `HOSTNAME` row names), and a
/// padded value looks up the trimmed terminal it names instead of
/// missing the exact-match row.
fn startup_device_id(computername: Option<String>, hostname: Option<String>) -> Option<String> {
    foundation::identity::trimmed_identity_strict_control(computername)
        .or_else(|| foundation::identity::trimmed_identity_strict_control(hostname))
}

/// Default session TTL when `session.ttl_seconds` is missing,
/// unparseable, or non-positive: 24 hours. No setting value means
/// "never expires": a 0/negative (typo, bad sync payload, or a
/// leftover dev-mode row) falls back here instead of silently
/// making every session immortal.
const DEFAULT_SESSION_TTL_SECONDS: i64 = 86_400;

/// Ceiling for an operator-set session TTL (366 days). The mint path
/// stamps `expires_at = now + ttl`; an unbounded setting near
/// `i64::MAX` overflows that addition (panic in debug, wrap to a
/// born-expired session in release). Clamping fails closed: the
/// session expires sooner than the absurd value asked for, never later.
const MAX_SESSION_TTL_SECONDS: i64 = 366 * 86_400;

/// Parse the `session.ttl_seconds` setting into the effective TTL.
///
/// Pure decision inner for [`AppState::new`]: missing/unparseable/
/// non-positive falls back to [`DEFAULT_SESSION_TTL_SECONDS`], and
/// anything above [`MAX_SESSION_TTL_SECONDS`] is clamped (see that
/// const). There is no no-expiry value.
fn parse_session_ttl_seconds(raw: Option<&str>) -> i64 {
    raw.and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|ttl| *ttl > 0)
        .unwrap_or(DEFAULT_SESSION_TTL_SECONDS)
        .min(MAX_SESSION_TTL_SECONDS)
}

/// Directory the store-scoped databases live in: the global
/// database's own directory, and only when that is absolute.
///
/// `StoreDatabaseManager` creates `store-<id>.sqlite` files under
/// this directory lazily, with no absoluteness check of its own. A
/// relative parent — a bare `kasir.db` whose parent is `""`,
/// `./kasir.db`, or the old `"."` fallback for a parentless path —
/// would create and read those store databases relative to whatever
/// directory the process was launched from: a planted
/// `store-<id>.sqlite` there would be opened as that store's data,
/// and a different launch directory would silently split the store
/// across two files. The database path is built from the app data
/// dir, so a non-absolute parent means resolution already went
/// wrong; refusing to boot beats guessing a directory. Checked
/// before anything is created or opened, so the global database
/// itself is never opened relative to the launch directory either.
fn store_db_dir(db_path: &std::path::Path) -> Result<PathBuf, AppError> {
    match db_path.parent() {
        Some(parent) if parent.is_absolute() => Ok(parent.to_path_buf()),
        _ => Err(AppError::Internal(format!(
            "database path {db_path:?} has no absolute directory; \
             refusing to place store databases relative to the launch directory"
        ))),
    }
}

/// Native image picker used by the branding logo door.
///
/// Production wires the Tauri dialog plugin in [`AppState::new`]; a test wires
/// a fake. The picker is a boxed closure returning a boxed future because the
/// real dialog answers from a main-thread callback, and because a concrete
/// `AppHandle` cannot be constructed under `MockRuntime` — carrying the picker
/// on the state is what makes the door drivable there at all.
pub type LogoPicker = Arc<
    dyn Fn() -> Pin<Box<dyn std::future::Future<Output = Result<Option<String>, String>> + Send>>
        + Send
        + Sync,
>;

/// Resolve the terminal this process runs on for multi-terminal installs.
///
/// Split out of [`AppState::new`] so the decision is a function of the
/// connection and the two host names the environment carries, not of a live
/// `AppHandle`: the feature gate, the device id and the registered-terminal
/// lookup are all facts a test can name. `None` means the install is either
/// single-terminal, has no device id, has never registered this device as
/// a terminal, or registered it and an admin later deactivated it — every
/// one of those is the same answer to the caller. A deactivated row must
/// not pin: the pinned id drives LAN discovery, table leases, the
/// hardware profile and inventory pub/sub attribution, so resolving it
/// would keep a withdrawn identity acting (the bridge stock-transfer
/// door already refuses inactive terminals the same way).
fn resolve_startup_terminal_id(
    conn: &rusqlite::Connection,
    computer_name: Option<String>,
    hostname: Option<String>,
) -> Option<String> {
    let reg = kasirmu_core::Settings::load_features(conn).unwrap_or_default();
    if !reg.is_enabled(kasirmu_core::Feature::MultiTerminal) {
        return None;
    }
    let device_id = startup_device_id(computer_name, hostname)?;
    let store = kasirmu_core::db::Store::new(conn);
    match store.get_terminal_by_device_id(&device_id) {
        Ok(Some(terminal)) if terminal.is_active => {
            tracing::info!(
                terminal_id = %terminal.id,
                device_id = %device_id,
                "terminal_id set at startup for multi-terminal"
            );
            Some(terminal.id)
        }
        Ok(Some(terminal)) => {
            tracing::warn!(
                terminal_id = %terminal.id,
                device_id = %device_id,
                "registered terminal is deactivated; not pinning terminal_id at startup"
            );
            None
        }
        _ => None,
    }
}
/// Shared application state.
pub struct AppState {
    /// SQLite connection for the local store. Wrapped in `Arc<Mutex<..>>` so
    /// the background sync daemon can hold a reference.
    pub db: Arc<Mutex<Connection>>,

    /// HAL driver registry. Use `state.registry.scanner(id)` etc.
    pub registry: Arc<DriverRegistry>,

    /// Tauri app handle, used for emitting events to the front-end.
    /// `None` in test or headless contexts where no UI is attached.
    pub app: Option<AppHandle>,

    /// Media cache root resolved from the app handle at startup, and only
    /// when it is absolute (see `resolve_media_cache_dir`). Carried as a plain
    /// field so `bridge_ctx` can inject it without calling back into Tauri, and
    /// so a test can hand the shell a real root the way startup does. `None`
    /// means no media root: product-image and avatar doors refuse rather than
    /// read or write relative to the launch CWD.
    pub media_cache_dir: Option<PathBuf>,

    /// Log directory resolved from the app handle at startup, and only when it
    /// is absolute (see `resolve_log_dir`). Carried as a plain field so the
    /// diagnostics doors do not need a concrete `AppHandle` parameter: a test
    /// can inject a real directory the same way startup does, and `None` keeps
    /// the bridge's "no log directory" path (crash telemetry is dropped, the
    /// archive packs no log entries) instead of resolving against the launch
    /// CWD.
    pub log_dir: Option<PathBuf>,

    /// Native image picker for the branding logo door, or `None` in a runtime
    /// with no dialog plugin (tests, headless). The door refuses rather than
    /// guessing a path when it is absent.
    pub logo_picker: Option<LogoPicker>,

    /// Image directory the local REST API may serve and write
    /// (`app_cache_dir()/images`), or the refusal reason when that resolution
    /// was relative or failed. Resolved once at startup so the four Settings
    /// toggle wrappers do not each need a concrete `AppHandle`; the refusal is
    /// carried as data so the command can surface it verbatim.
    pub local_api_image_dir: Result<PathBuf, String>,

    /// Path to the SQLite database file (for diagnostics + `kasirmu-cli` reuse).
    pub db_path: PathBuf,

    /// Cancel-sender for the active barcode scanner background task.
    /// When `Some`, the scanner polling loop is running; dropping
    /// or signalling it stops the loop gracefully.
    pub scanner_cancel: Mutex<Option<oneshot::Sender<()>>>,

    /// Module system kernel. Manages module lifecycle (load → start → stop).
    /// Modules are registered in `lib.rs::run()` during setup.
    pub kernel: Mutex<Kernel>,

    /// Optional plugin manager for custom Lua business rules.
    /// `None` when no `plugins/` directory exists or loading failed.
    /// Wrapped in an `Arc<Mutex>` to share with background hot-reload task.
    pub plugins: Arc<Mutex<Option<PluginManager>>>,

    /// Plugin file watcher (kept alive to prevent dropping).
    ///
    /// It no longer reloads anything: it only sets [`Self::plugin_change_refused`]
    /// so the shell can surface that an unverified on-disk change was ignored (C2).
    pub plugin_watcher: Option<notify::RecommendedWatcher>,

    /// Set by the plugin watcher when a plugin file changes on disk.
    ///
    /// The change is NEVER applied to the live manager — a running process that
    /// can write a `.lua` file into the plugins directory must not obtain
    /// in-process execution. The flag makes the refusal visible instead of
    /// silent; the pending set is picked up on the next restart.
    pub plugin_change_refused: Arc<AtomicU64>,

    /// True when the plugin watcher was attempted (the plugins
    /// root resolved) but failed to start.
    ///
    /// Without this, a dead watcher is indistinguishable from a
    /// healthy one with no refusals and from having no plugins
    /// directory at all: plugin_watcher is None and the refusal
    /// counter is 0 in all three cases, yet only the failed case
    /// means a plugin change can go entirely unobserved. Set once
    /// synchronously during setup, before this state exists, so a
    /// plain bool is enough — unlike the refusal counter, no
    /// callback ever writes it.
    pub plugin_watcher_failed: bool,

    /// Background sync daemon. Started during app setup via
    /// `SyncDaemon::start` (platform_sync::daemon::SyncDaemon).
    pub sync_daemon: SyncDaemon,

    /// Background PostgreSQL sync daemon (the optional PG transport).
    /// Started during app setup alongside the HTTP daemon; its tick loop
    /// no-ops while `pg_sync.enabled` is off. The `pg_sync_*` commands
    /// start/stop it and read its status.
    pub pg_sync_daemon: PgSyncDaemon,

    /// Caching layer (Redis-backed when configured, no-op otherwise).
    /// Shared across all `Store` instances via `Arc`.
    pub cache: Arc<dyn Cache>,

    /// Store-scoped database manager (ADR #4 Phase 2).
    ///
    /// Manages per-store SQLite files created when additional stores
    /// are added. The global database (locations, users, terminals)
    /// is accessed via `db_manager.global()`.
    pub db_manager: StoreDatabaseManager,

    /// Shutdown sender for the inventory pub/sub background listener.
    /// Dropped on app shutdown to stop the listener thread gracefully.
    pub inventory_pubsub_shutdown: Option<std::sync::mpsc::Sender<()>>,

    /// Kernel shutdown signal. Send `()` in [`Drop`] before attempting the
    /// kernel lock retry loop (M-2). Long-running kernel operations can
    /// listen on the corresponding receiver to abort early on shutdown.
    pub kernel_shutdown: Option<tokio::sync::oneshot::Sender<()>>,

    /// In-memory session store mapping opaque session tokens to resolved
    /// [`SessionContext`] values. ADR #4 / ADR #7.
    ///
    /// Tokens are randomly-generated UUIDs created during login/session
    /// resolution. Commands look up their context via [`AppState::resolve_session`].
    pub session_store: Arc<RwLock<HashMap<String, SessionContext>>>, // skipcq -- RwLock<HashMap> deliberate: session mint prunes expired entries (retain) and LRU-evicts by scanning created_at under one write lock; a sharded map cannot do whole-map prune/evict atomically

    /// Session TTL in seconds. Read from `session.ttl_seconds` setting
    /// at startup; missing/unparseable/non-positive defaults to 86400
    /// (24 hours) — no value disables expiry; values above a year clamp.
    ///
    /// Used by `create_session` to stamp `expires_at` on new sessions,
    /// and by `resolve_session` / `prune_expired_sessions` to reject
    /// stale tokens.
    pub session_ttl_seconds: i64,

    /// Terminal identifier for multi-terminal deployments.
    ///
    /// Set once at startup from the registered terminal matching this
    /// device's hostname. Commands that auto-register a terminal via
    /// `set_feature(MultiTerminal, true)` update this field directly
    /// instead of mutating the process env (which is UB from async
    /// tokio workers). Consumers (Redis pub/sub subscriber, inventory
    /// change publisher) read this field.
    pub terminal_id: Arc<Mutex<Option<String>>>,

    /// Per-process secret for the pre-session picker ticket HMAC.
    ///
    /// Generated once at startup (audit-open-findings residual). Tickets are
    /// short-lived (5 min) and die with the process, so the secret is
    /// never persisted — there is nothing to leak from the OS keyring
    /// and a restart simply invalidates outstanding tickets.
    pub picker_ticket_secret: Vec<u8>,

    /// Serializes topology Applies within this process. The topology diff
    /// spans the global and store databases, so concurrent Applies cannot
    /// safely compare revisions or recover partial work independently.
    pub topology_apply_lock: Mutex<()>,

    /// Handle to the loopback local REST API server (`local_api` module)
    /// when it is running. `None` = stopped (the default; enabled via
    /// Settings → Local API). Stopped in [`Drop`] so the listener socket
    /// dies with the process.
    pub local_api: Mutex<Option<crate::local_api::LocalApiHandle>>,

    /// Handle to the LAN local API listener (ADR-88) when running.
    /// Separate slot beside loopback rather than `LocalApiServers`:
    /// the loopback slot is manipulated directly by
    /// `commands::local_api`, and LAN lifecycle is owned by
    /// `commands::local_api_lan`. Same `local_api_op` serialisation
    /// discipline as loopback; stopped first in [`Drop`] because it
    /// is the network-facing surface.
    pub local_api_lan: Mutex<Option<crate::local_api::lan::LanApiHandle>>,

    /// Last LAN start failure this process saw (boot or toggle),
    /// surfaced by the LAN status door until a start succeeds.
    pub local_api_lan_last_error: Mutex<Option<String>>,

    /// Serializes every local-API lifecycle transition (enable, disable,
    /// port change, boot auto-start). The check-then-act sequences span
    /// awaits (bind, persist), so without this lock a Settings toggle
    /// racing the boot daemon could leave a server listening while the
    /// persisted setting says off. Always acquired BEFORE `local_api`
    /// and the db lock; nothing takes it while holding either.
    pub local_api_op: Mutex<()>,

    /// In-memory KDS active-queue snapshot served to reconnecting LAN KDS
    /// peers (kds-sync).
    ///
    /// Refreshed by the command shims in `commands/kds.rs` after every
    /// kitchen transition (create / status change / line-item bump), and
    /// read **synchronously** by the
    /// [`KdsQueueProvider`](crate::lan_server::KdsQueueProvider) closure attached to
    /// the LAN forwarder in `lib.rs` — that provider runs inside the per-peer accept
    /// task and must never touch the async DB mutex, so the queue is materialised
    /// here instead of queried on demand.
    ///
    /// `std::sync::RwLock` (M-1 exception, sync reader): the provider is
    /// a plain `Fn()`; write guards are taken only for the duration of a
    /// pointer swap, never across an await. Starts as the empty default;
    /// first populated when this terminal executes a KDS transition.
    ///
    /// In-memory active table leases tracker for distributed locking across LAN peers.
    pub table_lease_tracker: Arc<RwLock<kasirmu_lan::TableLeaseTracker>>,
    /// In-memory KDS active-queue snapshot served to reconnecting LAN KDS peers.
    pub kds_queue_cache: Arc<RwLock<kasirmu_lan::KdsQueueSnapshot>>,

    /// Owning guard for the directory `db_manager` writes `store-<id>.sqlite`
    /// files into — **test builds only**.
    ///
    /// `AppState::new` leaves it `None`: the production manager points at the
    /// app data directory, which nothing here owns. `AppState::for_test` fills
    /// it with a `kasirmu_test_support::ScratchDir` so each test state gets a
    /// private, self-deleting root under the gitignored `target/` tree instead
    /// of the shared `std::env::temp_dir()`. Dropping the state drops this
    /// guard, which deletes the root after the manager is gone.
    // Never read by name: the field is a pure lifetime guard, dropped only
    // when the state is, and its `Drop` side effect (deleting the scratch
    // root) is the entire point. Deleting it would drop the guard early.
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) test_scratch: Option<TestScratch>,
}

/// The three settings AppState::new reads out of the freshly opened
/// database before it hands the connection to the rest of the app.
///
/// Split out as a value-taking seam: reading them needs nothing but the
/// connection, while AppState::new itself needs a live AppHandle and
/// therefore cannot be driven from a test. Each field carries the same
/// fallback the inline code used, so this is a move rather than a
/// redesign.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RuntimeSettings {
    /// Redis URL for the cache layer; localhost when unreadable.
    pub redis_url: String,
    /// Cache entry TTL in seconds; 300 when unreadable.
    pub cache_ttl: u64,
    /// Session lifetime in seconds (see parse_session_ttl_seconds).
    pub session_ttl_seconds: i64,
}

/// Manual: `redis_url` may embed credentials (`redis://user:pass@host`)
/// from a stored setting -- it must not reach a log line through a
/// stray `{:?}`. The TTLs stay visible for boot diagnostics.
impl std::fmt::Debug for RuntimeSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeSettings")
            .field("redis_url", &"<redacted>")
            .field("cache_ttl", &self.cache_ttl)
            .field("session_ttl_seconds", &self.session_ttl_seconds)
            .finish()
    }
}

/// Read RuntimeSettings from an open database.
///
/// Every read falls back rather than failing the boot: a cache layer
/// pointing at localhost is a degraded install, not a broken one, and
/// the session TTL has its own clamp.
pub(crate) fn resolve_runtime_settings(conn: &rusqlite::Connection) -> RuntimeSettings {
    let redis_url = kasirmu_core::Settings::get_redis_url(conn).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "failed to read redis_url setting, falling back to localhost");
        "redis://127.0.0.1/".into()
    });
    let cache_ttl = kasirmu_core::Settings::get_redis_cache_ttl(conn).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "failed to read cache_ttl setting, falling back to 300s");
        300u64
    });
    let session_ttl_seconds = parse_session_ttl_seconds(
        kasirmu_core::Settings::get(conn, "session.ttl_seconds")
            .ok()
            .flatten()
            .as_deref(),
    );
    RuntimeSettings {
        redis_url,
        cache_ttl,
        session_ttl_seconds,
    }
}

impl AppState {
    /// True when the running local API server serves `store_id`.
    /// Keyed on the serving store recorded on the handle, never the
    /// persisted selection, which may have diverged from it.
    pub async fn local_api_serves(&self, store_id: &str) -> bool {
        self.local_api
            .lock()
            .await
            .as_ref()
            .is_some_and(|h| h.serves(store_id))
    }

    /// The store the local API serves: the running handle's store,
    /// else the persisted selection the next enable/boot will serve
    /// (the same projection the status door reports). Credential
    /// doors gate on this, not the session store: a minted token is
    /// a credential for the served store, whichever branch the
    /// caller's session sits in.
    pub async fn local_api_served_store_id(&self) -> String {
        let serving = self
            .local_api
            .lock()
            .await
            .as_ref()
            .and_then(|h| h.store_id.clone());
        match serving {
            Some(store_id) => store_id,
            None => {
                let db = self.db.lock().await;
                crate::local_api::resolve_store_id(&db)
            }
        }
    }

    /// Open the DB at `<app_data_dir>/kasir.db`, run migrations, and
    /// create the empty driver registry.
    pub fn new(app: &AppHandle) -> Result<Self, AppError> {
        let db_path = resolve_db_path(app)?;
        let db_dir = store_db_dir(&db_path)?;
        let conn = open_prepared_db(&db_path)?;

        // ── Cache layer and session TTL (read BEFORE moving conn) ──
        // One seam for all three settings; resolve_runtime_settings
        // documents the fallback each field carries.
        let runtime = resolve_runtime_settings(&conn);
        let cache = platform_startup::init_cache(&runtime.redis_url, runtime.cache_ttl);
        let session_ttl_seconds = runtime.session_ttl_seconds;

        // ── OZ_TERMINAL_ID for multi-terminal support ───────────────
        // On subsequent launches where MultiTerminal is already enabled,
        // look up the registered terminal by hostname. The terminal_id is
        // stored in AppState (typed field) instead of the process env var.
        // The Redis pub/sub subscriber and inventory change publisher read
        // it from this field — they no longer call std::env::var().
        let terminal_id: Arc<Mutex<Option<String>>> =
            Arc::new(Mutex::new(resolve_startup_terminal_id(
                &conn,
                std::env::var(COMPUTERNAME_ENV).ok(),
                std::env::var(HOSTNAME_ENV).ok(),
            )));

        // ── Start inventory pub/sub listener (Redis only) ────────────
        let pubsub_terminal_id = terminal_id.blocking_lock().clone();
        let inventory_pubsub_shutdown =
            cache.start_inventory_pubsub(cache.clone(), pubsub_terminal_id);
        if inventory_pubsub_shutdown.is_some() {
            tracing::info!("inventory pub/sub listener started");
        }

        let db = Arc::new(Mutex::new(conn));

        // ── Store-scoped database manager (ADR #4 Phase 2) ────────
        let db_manager = StoreDatabaseManager::new(db_dir, kasirmu_core::migrations::ALL);

        let registry = Arc::new(DriverRegistry::default());

        // Load plugins from <app_data_dir>/plugins/. A non-absolute
        // resolution loads NO plugins: plugin code must never come
        // from a directory relative to the launch CWD. A refused
        // root (or a failed load) still installs a degraded
        // manager, never None: None means "no plugins", bridge
        // checkout/preview doors skip validate_order entirely when
        // the manager is absent, and mapping a refusal to it let
        // checkout proceed unvalidated. The degraded manager fails
        // validate_order closed and keeps the error visible.
        let (plugins_dir, plugin_manager) = resolve_plugin_manager(app.path().app_data_dir());
        let plugins: Arc<Mutex<Option<PluginManager>>> = Arc::new(Mutex::new(Some(plugin_manager)));

        // Start the plugin change watcher (C2). It refuses rather than reloads:
        // a changed plugin set is never swapped into the live runtime.
        let plugin_change_refused = Arc::new(AtomicU64::new(0));
        let (plugin_watcher, plugin_watcher_failed) =
            start_plugin_watcher_at_boot(plugin_change_refused.clone(), plugins_dir.as_deref());

        // ── Kernel shutdown channel (M-2) ────────────────────────────
        // The receiver is dropped here — the infrastructure is in place for
        // future long-running kernel operations to listen for shutdown.
        let (kernel_shutdown_tx, _kernel_shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        tracing::info!(
            cache_healthy = cache.is_healthy(),
            ?db_path,
            plugins_loaded = plugins.try_lock().is_ok_and(|g| g.is_some()),
            plugin_watcher_failed,
            "AppState initialised"
        );

        // Resolved once, here, so every later `bridge_ctx` borrow is a clone
        // and no command path has to reach back into the handle.
        let media_cache_dir = resolve_media_cache_dir(Some(app.path().app_cache_dir()));
        let log_dir = resolve_log_dir(app.path().app_log_dir()).ok();
        let logo_picker = Some(tauri_logo_picker(app));
        let local_api_image_dir =
            crate::setup_local_api::resolve_local_api_image_dir(app.path().app_cache_dir());

        Ok(Self {
            db,
            db_manager,
            registry,
            app: Some(app.clone()),
            media_cache_dir,
            log_dir,
            logo_picker,
            local_api_image_dir,
            db_path,
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            plugins,
            plugin_watcher,
            plugin_change_refused,
            plugin_watcher_failed,
            sync_daemon: SyncDaemon::new(),
            pg_sync_daemon: PgSyncDaemon::new(),
            cache,
            inventory_pubsub_shutdown,
            kernel_shutdown: Some(kernel_shutdown_tx),
            session_store: Arc::new(RwLock::new(HashMap::new())),
            session_ttl_seconds,
            terminal_id,
            picker_ticket_secret: uuid::Uuid::new_v4().as_bytes().to_vec(),
            topology_apply_lock: Mutex::new(()),
            local_api: Mutex::new(None),
            local_api_lan: Mutex::new(None),
            local_api_lan_last_error: Mutex::new(None),
            local_api_op: Mutex::new(()),
            table_lease_tracker: Arc::new(RwLock::new(kasirmu_lan::TableLeaseTracker::new())),
            kds_queue_cache: Arc::new(RwLock::new(kasirmu_lan::KdsQueueSnapshot::default())),
            // Production owns its data directory; only test states carry a
            // scratch guard (see the field's doc comment).
            #[cfg(test)]
            test_scratch: None,
        })
    }
}

/// Open the boot database and bring it to the state the shell expects.
///
/// Everything here used to sit inline in AppState::new, behind a
/// tauri::AppHandle that a unit test cannot build -- measured
/// 2026-12-30 at roughly a hundred instrumented lines, all of them
/// unreachable from the mock runtime. The sequence is unchanged: create
/// the parent directory, open with the stale-shm recovery, run the
/// migrations, reconcile the two boot-time subscription rows, refuse a
/// foreign-tenant file, seed the primary store, and run the popularity
/// full pass. Only the handle-dependent work (resolve_db_path, the
/// media/log/picker resolution) remains in the caller.
///
/// db_path is the file the shell will use; callers pass
/// resolve_db_path(app). A second call on the same file is a no-op:
/// every step is idempotent, which is what lets a test call it twice.
pub(crate) fn open_prepared_db(
    db_path: &std::path::Path,
) -> Result<rusqlite::Connection, AppError> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::Internal(format!("creating db dir {parent:?}: {e}")))?;
    }

    // ── Open, with stale-`-shm` recovery ─────────────────────────────
    // `scripts/dev/start-desktop.bat` stops a previous dev instance with
    // `taskkill /F /T`, and `cargo tauri dev` restarts the binary after
    // every Rust edit. Windows releases a memory-mapped `-shm` sidecar
    // LAZILY, measurably later than the owning process exits, so the
    // successor finds the file still mapped and the first statement that
    // touches the database fails with SQLITE_CANTOPEN — "unable to open
    // database file" (observed 2026-09-28, setup hook panicked).
    //
    // Every step that can raise that code lives inside
    // `open_store_connection`, which re-deletes the stale `-shm` and
    // retries. Coverage of the *whole* open sequence, not only the
    // journal-mode transition, is the point: on a database whose header
    // already says WAL the transition is skipped, so a retry wrapped
    // around the transition alone would never run — and the plain
    // `Connection::open` above is lazy, meaning the failure surfaces on
    // whichever pragma happens to touch the file first.
    // The `-wal` file is left intact so WAL recovery can commit its
    // frames on the next open.
    let mut conn = open_store_connection(&db_path)?;

    // The writability gate (`BEGIN IMMEDIATE; ROLLBACK;`) runs inside
    // `open_store_connection`, not here. See that function for why it has
    // to be part of the retried sequence rather than a probe out here.

    migrations::run(&mut conn)
        .map_err(|e| AppError::Internal(format!("running migrations: {e}")))?;

    // ── Bootstrap-subscription reconcile (ADR #56 §2.6 option C) ──
    // §2.6 removed the schema's BOOTSTRAP_FREE seed and assigned that row to
    // `provision_device`'s transaction, which never wrote it. A `local`
    // terminal therefore reaches the capabilities read with no entitlement
    // row, that read fails closed, and the shell renders an unlicensed
    // install. Restore the row once, here, for installs provisioned before
    // that write existed.
    //
    // Non-fatal on purpose: a failed repair leaves the install exactly as it
    // was, and refusing to boot over a repair step is the worse failure.
    match migrations::ensure_bootstrap_subscription(&conn) {
        Ok(true) => tracing::info!(
            "restored the missing bootstrap Free subscription row for this local terminal"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!(
            error = %e,
            "bootstrap-subscription reconcile failed; a local terminal with no \
             subscription row stays locked"
        ),
    }

    // If a terminal has a tenant_subscription row under a server-assigned ID but
    // is missing the 'default' key expected by client quota readers, copy it.
    // Non-fatal like the bootstrap reconcile above, but no longer silent:
    // a failed copy leaves quota readers locked, so it must be visible.
    match reconcile_default_tenant_subscription(&conn) {
        Ok(true) => {
            tracing::info!("reconciled 'default' tenant_subscription from existing tenant row")
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(
            error = %e,
            "tenant_subscription reconcile failed; quota readers may stay locked"
        ),
    }

    // ── Tenant-integrity gate (fail loud) ────────────────────────
    // Desktop store DBs are scoped by construction to the `default`
    // tenant. A foreign-tenant row here means a sync/restore mishap
    // planted another store's data into this file; refuse to boot so
    // the operator reconciles it instead of silently mixing tenants.
    // Two indexed COUNTs (`idx_products_tenant` / `idx_users_tenant`)
    // — cheap enough to run at every startup.
    kasirmu_core::db::Store::new(&conn)
        .check_tenant_integrity()
        .map_err(|e| AppError::Internal(format!("tenant integrity check: {e}")))?;

    // Seed the primary store profile if none exists.
    seed_primary_store(&mut conn)
        .map_err(|e| AppError::Internal(format!("seeding primary store: {e}")))?;

    // ── Popularity full pass (ADR #37) ────────────────────────────
    // Materialize popularity scores right after migrations so the retail
    // grid's default popularity sort is meaningful from the first launch:
    // sales are read from sale_lines, edit events were seeded by
    // migration 134, and search events accumulate from launch. The pass
    // is local-only analytics — a failure must not block startup.
    if let Err(e) = kasirmu_core::db::Store::new(&conn).recompute_all_popularity() {
        tracing::warn!(
            error = %e,
            "popularity full pass failed; retail popularity sort falls back"
        );
    }

    Ok(conn)
}

/// Copy the newest `tenant_subscription` row to the `'default'` key
/// when that key is missing. Returns `true` when a row was written.
/// Extracted from [`AppState::new`] so the decision is testable without
/// a Tauri handle. Errors propagate: the caller logs them (the repair
/// is non-fatal at boot, but a silent failure leaves quota readers
/// locked with nothing in the log to explain why). When `'default'`
/// already exists — or no row exists at all — this is a no-op and the
/// existing row is never overwritten. The legacy cleartext `api_key`
/// is not copied: the live key lives sealed in settings only.
fn reconcile_default_tenant_subscription(conn: &Connection) -> Result<bool, rusqlite::Error> {
    let has_default: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tenant_subscription WHERE tenant_id = 'default')",
        [],
        |row| row.get(0),
    )?;
    if has_default {
        return Ok(false);
    }
    let written = conn.execute(
        "INSERT OR IGNORE INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key)
         SELECT 'default', tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, ''
         FROM tenant_subscription
         ORDER BY updated_at DESC
         LIMIT 1",
        [],
    )?;
    Ok(written > 0)
}

/// Seed the default primary store profile if the table is empty.
///
/// Called once on first startup after migrations run. Subsequent
/// launches find the existing row and skip the insert.
///
/// Migration 025 seeds a `'default'` row with `is_primary = 0` (so tests can
/// create their own primary stores). If that row already exists we must
/// promote it to primary with an explicit `UPDATE`, because an
/// `INSERT OR IGNORE` cannot change the existing `is_primary` value — leaving
/// `get_primary_location()` (which queries `is_primary = 1`) returning `None`
/// and breaking boot on a fresh install. The same guarantee covers the
/// zero-primary state with no `'default'` row at all: exactly one existing
/// location is promoted (see the repair ordering inline) rather than
/// booting primary-less.
fn seed_primary_store(conn: &mut Connection) -> Result<(), rusqlite::Error> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM locations", [], |r| r.get(0))?;
    if count == 0 {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        tx.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('default', 'Main Store', '', '', 'USD', 'UTC', 1, ?1, ?1)",
            rusqlite::params![now],
        )?;
        tracing::info!("seeded default primary store profile");
    } else {
        // Locations exist: leave exactly one primary. The unique partial
        // index on is_primary = 1 allows at most one, so an existing
        // primary is never displaced. With zero primaries the old code
        // promoted only the 'default' row and silently booted with NO
        // primary when that row was absent (deleted while secondary, a
        // restored/cloud copy with every flag forced to 0) --
        // get_primary_location() then returns None for the life of the
        // process. Repair instead, with the 20261214 repair migration's
        // ordering: a merchant location beats the untouched install
        // placeholder (promoting that boots into an empty store owning
        // no workspaces), then the canonical 'default', then the
        // location owning the most workspaces, oldest first.
        let promoted: Option<String> = tx
            .query_row(
                "UPDATE locations SET is_primary = 1
                 WHERE id = (
                   SELECT l.id FROM locations l
                   ORDER BY
                     CASE WHEN l.id = 'default'
                            AND l.name IN ('Main Store', 'Default Store')
                            AND EXISTS (SELECT 1 FROM locations o WHERE o.id != 'default')
                          THEN 1 ELSE 0 END,
                     CASE WHEN l.id = 'default' THEN 0 ELSE 1 END,
                     (SELECT COUNT(*) FROM workspace_instances wi
                       WHERE wi.location_id = l.id) DESC,
                     l.created_at ASC,
                     l.id ASC
                   LIMIT 1
                 )
                   AND NOT EXISTS (SELECT 1 FROM locations WHERE is_primary = 1)
                 RETURNING id",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = promoted {
            tracing::info!(location_id = %id, "promoted store profile to primary");
        }
    }
    tx.commit()?;
    Ok(())
}

/// Decide a session lookup under the write lock (the slow path of
/// [`AppState::resolve_session`]).
///
/// Three outcomes, re-checked against the map as it is NOW, not as the
/// read-lock fast path saw it: a live entry is returned (another thread
/// may have refreshed/replaced the token between the two locks — the
/// old code rejected that now-valid session anyway), an expired entry
/// is removed and rejected, and a missing entry is rejected. Extracted
/// so the refresh race is testable deterministically.
fn resolve_session_locked(
    store: &mut HashMap<String, SessionContext>,
    token: &str,
) -> Result<SessionContext, AppError> {
    match store.get(token) {
        Some(ctx) if !ctx.is_expired() => Ok(ctx.clone()),
        Some(_) => {
            store.remove(token);
            // Masked, not raw: this fires on ordinary use of a stale token,
            // and a session token is a bearer credential — anyone who reads
            // it off a console or a support capture can act as that session
            // without knowing the PIN.
            tracing::info!(token = %mask_token(token), "session expired — removed from store");
            Err(AppError::InvalidSession)
        }
        None => Err(AppError::InvalidSession),
    }
}

impl AppState {
    /// Resolve an opaque session token to its [`SessionContext`].
    ///
    /// ADR #4 / ADR #7: Commands call this to look up the caller's
    /// resolved scope (store, instance, type, user, role, terminal).
    /// Returns `AppError::InvalidSession` if the token is unknown
    /// OR if the session has expired (TTL check).
    ///
    /// Expired sessions are atomically removed from the store during
    /// resolution, so subsequent lookups also get `InvalidSession`.
    ///
    /// Uses a double-check lock pattern: the fast path (valid session)
    /// only acquires a shared read lock. The exclusive write lock is
    /// only acquired when a session is actually expired, which is rare.
    pub fn resolve_session(&self, token: &str) -> Result<SessionContext, AppError> {
        // Fast path: read-only check.
        {
            let store = self
                .session_store
                .read()
                .map_err(|e| AppError::Internal(format!("session store lock poisoned: {e}")))?;

            match store.get(token) {
                Some(ctx) if !ctx.is_expired() => return Ok(ctx.clone()),
                Some(_) => {} // expired — fall through to write-lock path
                None => return Err(AppError::InvalidSession),
            }
        }

        // Slow path: expired session — acquire write lock to remove it.
        let mut store = self
            .session_store
            .write()
            .map_err(|e| AppError::Internal(format!("session store lock poisoned: {e}")))?;

        resolve_session_locked(&mut store, token)
    }

    /// Write guard for session REMOVAL paths, recovering from lock poison.
    ///
    /// Removal cannot grant access, so it must not fail open: the previous
    /// shape returned `0`/`false` on poison, which left old-PIN sessions
    /// live after a PIN rotation and broke org-switch's
    /// invalidate-then-mint ordering, silently. Recovering the guard and
    /// proceeding is strictly safer — the map is a plain `HashMap`, and a
    /// panic mid-`retain`/`remove` leaves it structurally valid.
    ///
    /// Resolution deliberately does NOT recover: `resolve_session` keeps
    /// failing closed with `Internal` on a poisoned store, so after a
    /// panic every token is refused while removals still drain the store.
    fn session_store_write_for_removal(
        &self,
    ) -> std::sync::RwLockWriteGuard<'_, HashMap<String, SessionContext>> {
        match self.session_store.write() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::warn!("session store lock poisoned; recovering guard to remove sessions");
                poisoned.into_inner()
            }
        }
    }

    /// Remove every session bound to `user_id` except the token in
    /// `keep_token` (STAFF-03 PIN rotation).
    ///
    /// The caller's own session is preserved — they authenticated moments
    /// ago and the UI follows up with a reload using the same token — while
    /// stale terminal sessions issued under the old PIN are invalidated.
    pub fn invalidate_user_sessions_except(&self, user_id: &str, keep_token: &str) -> usize {
        let mut store = self.session_store_write_for_removal();
        let before = store.len();
        store.retain(|token, ctx| {
            ctx.user_id != user_id || (!keep_token.is_empty() && token == keep_token)
        });
        let removed = before - store.len();
        if removed > 0 {
            tracing::info!(
                user_id = %user_id,
                removed = %removed,
                keep_token = %mask_token(keep_token),
                "sessions invalidated after PIN rotation"
            );
        }
        removed
    }

    /// Remove all expired sessions from the store in a single sweep.
    ///
    /// Called periodically by the background session-cleanup daemon
    /// (every 5 minutes). Also called lazily during `create_session`
    /// when the store is approaching capacity.
    pub fn prune_expired_sessions(&self) -> usize {
        let mut store = self.session_store_write_for_removal();
        let before = store.len();
        store.retain(|token, ctx| {
            if ctx.is_expired() {
                tracing::trace!(token = %mask_token(token), "pruning expired session");
                false
            } else {
                true
            }
        });
        let pruned = before - store.len();
        if pruned > 0 {
            tracing::info!(
                "pruned {pruned} expired session(s), {remaining} remain",
                remaining = store.len()
            );
        }
        pruned
    }

    /// Resolve a session token and open the store-scoped database.
    ///
    /// ADR #7: Convenience method combining `resolve_session` +
    /// `db_manager.open_store` in one call. Most domain commands
    /// should use this instead of the global `db` field.
    ///
    /// Returns the resolved [`SessionContext`] and an [`Arc`]`<Mutex<Connection>>`
    /// for the store-scoped SQLite database. The caller must call `.lock()` on
    /// the returned connection before querying.
    ///
    /// # Multi-KDS scoping (plan_multi_kds_one_location)
    ///
    /// | `restaurant_pos_id` | Effective store |
    /// |---|---|
    /// | `None` (default) | `session.store_id` — identical to today |
    /// | `Some(id)` | Terminal binding's `bound_store_id` for `id` |
    ///
    /// When `restaurant_pos_id` is `Some`, we look up the terminal's
    /// binding in the global `terminals` table to find which store it
    /// is bound to. The global DB lock is acquired via `blocking_lock()`
    /// for the brief duration of a single SELECT — acceptable because:
    ///
    /// - The lock is held for microseconds (one indexed query).
    /// - `blocking_lock()` is already used in other sync contexts
    ///   (setup hooks, state tests, plugin watchers).
    /// - The alternative (making this async) would require updating
    ///   90+ callers across both desktop-tauri and mobile-tauri.
    ///
    /// If the terminal is not found or has no binding, we fall back to
    /// `session.store_id` — a safe default.
    pub fn resolve_scope(
        &self,
        token: &str,
    ) -> Result<(SessionContext, Arc<std::sync::Mutex<Connection>>), AppError> {
        let session = self.resolve_session(token)?;
        let effective_store_id = match session.restaurant_pos_id.as_deref() {
            Some(resto_id) => {
                // Multi-KDS mode: resolve the Restaurant POS terminal's
                // binding to find its store database. The terminals table
                // maps terminal_id → bound_store_id.
                self.resolve_restaurant_pos_store(resto_id)
                    .unwrap_or_else(|e| {
                        tracing::warn!(
                            restaurant_pos_id = %resto_id,
                            error = %e,
                            "failed to resolve restaurant POS store binding, \
                             falling back to session.store_id"
                        );
                        session.store_id.clone()
                    })
            }
            None => session.store_id.clone(),
        };
        let conn = self
            .db_manager
            .open_store(&effective_store_id)
            .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
        Ok((session, conn))
    }

    /// Look up the store ID bound to a Restaurant POS terminal.
    ///
    /// Queries the global `terminals` table for the terminal's
    /// `bound_store_id`. Used by [`Self::resolve_scope`] when a session
    /// carries a `restaurant_pos_id`.
    ///
    /// # Why this uses `try_lock`, not `blocking_lock`
    ///
    /// This is a sync `fn` reached from async command bodies via
    /// [`Self::resolve_scope`], so the calling thread is driving async tasks. In
    /// tokio 1.49 `blocking_lock` is `future::block_on(self.lock())`, whose
    /// first act is `try_enter_blocking_region().expect(..)` — there is no
    /// uncontended fast path, so this was a guaranteed panic on first use,
    /// not a parked worker. The critical-section duration is irrelevant;
    /// the panic fires on entry.
    ///
    /// `try_lock` cannot panic. A busy global DB yields `AppError::Invalid`,
    /// which [`Self::resolve_scope`] already handles by logging and falling back
    /// to `session.store_id`.
    ///
    /// Returns `AppError::Invalid` if the terminal is not found, has no
    /// binding, or the global DB is momentarily busy.
    fn resolve_restaurant_pos_store(&self, restaurant_pos_id: &str) -> Result<String, AppError> {
        let db = match self.db.try_lock() {
            Ok(db) => db,
            Err(e) => {
                return Err(AppError::Invalid(format!(
                    "global DB busy while resolving restaurant POS \
                     '{restaurant_pos_id}' binding: {e}"
                )));
            }
        };
        // `Option<Option<String>>`: outer = row exists, inner = column
        // non-NULL. Reading the column as plain `String` turned a NULL
        // binding into a type error (misreported as Internal), and a
        // blank legacy binding reached `open_store("")` as a hard
        // failure. NULL, blank, and missing row are all "no binding":
        // the caller falls back to `session.store_id` for each. The
        // same holds for a corrupt binding that can never name a store
        // database (`../evil`, separators, embedded spaces): it must
        // degrade to the fallback here, not surface `open_store`'s
        // safe-id refusal as a hard Internal error on every scoped
        // command. A merely padded binding names its store with stray
        // whitespace, so it is trimmed and routed, not refused.
        let binding: Option<Option<String>> = db
            .query_row(
                "SELECT bound_location_id FROM terminals WHERE id = ?1",
                rusqlite::params![restaurant_pos_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| AppError::Internal(format!("querying terminal binding: {e}")))?;
        binding
            .flatten()
            .map(|id| id.trim().to_string())
            .filter(|id| StoreDatabaseManager::is_safe_store_id(id))
            .ok_or_else(|| {
                AppError::Invalid(format!(
                    "restaurant POS '{restaurant_pos_id}' not found or has no store binding"
                ))
            })
    }

    /// Resolve a session token and return only the store-scoped database
    /// connection. Convenience wrapper for commands that don't need the
    /// [`SessionContext`] (e.g., `adjust_stock_scoped`).
    pub fn resolve_store(
        &self,
        token: &str,
    ) -> Result<Arc<std::sync::Mutex<Connection>>, AppError> {
        self.resolve_scope(token).map(|(_, conn)| conn)
    }
}

/// Record one plugin-watcher delivery in `refused`.
///
/// Split from the `notify` closure so the counting rule is testable
/// without a live watcher: only a delivery that says the plugin set
/// may have changed counts as a refused change.
fn record_plugin_watch_event(
    refused: &AtomicU64,
    watched: &Path,
    res: Result<notify::Event, notify::Error>,
) {
    match res {
        // Non-mutating access (open/read/close) changes no plugin
        // bytes; counting it would report a refused change that
        // never happened on platforms that deliver access events.
        Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => {
            tracing::debug!(?event, dir = %watched.display(), "plugin access ignored");
        }
        Ok(event) => {
            let count = refused.fetch_add(1, Ordering::SeqCst) + 1;
            tracing::error!(
                ?event,
                dir = %watched.display(),
                refusals = count,
                "plugin change REFUSED: the plugin host does not hot-swap an unverified \
                 plugin set. The running plugins are unchanged; restart the app to load \
                 the new set."
            );
        }
        // A watcher error is not a refused change: the delivery
        // failed, so a change may have gone unobserved entirely.
        // Counting it would claim the change was seen and held back.
        Err(e) => tracing::error!(
            error = %e,
            dir = %watched.display(),
            "plugin watcher error: a plugin change may have gone unobserved; \
             the running plugins are unchanged"
        ),
    }
}

/// Decide the boot-time plugin watcher for the resolved plugins dir.
///
/// `None` is a refused root: nothing is watched and nothing failed,
/// because the degraded manager already carries that refusal. A
/// resolved dir that does not exist yet is the fresh-install case.
fn start_plugin_watcher_at_boot(
    refused: Arc<AtomicU64>,
    plugins_dir: Option<&Path>,
) -> (Option<notify::RecommendedWatcher>, bool) {
    let Some(dir) = plugins_dir else {
        return (None, false);
    };
    // Create the directory before watching it. Watching only a
    // directory that already exists left the fresh-install case
    // unwatched for the whole session: a plugin dropped into a
    // plugins/ created after boot was never counted as refused,
    // so the operator got no signal that a restart is what loads
    // it — the one install shape with no visibility at all. An
    // empty directory on a fresh install is not a false alarm:
    // the watcher starts healthy and the counter stays at zero
    // until something actually changes. A creation failure (a
    // regular file in its place, a read-only data dir) means
    // changes there can never be observed, so it surfaces as a
    // failed watcher rather than the healthy no-plugins state.
    if let Err(e) = std::fs::create_dir_all(dir) {
        tracing::error!(
            error = %e,
            dir = %dir.display(),
            "plugin watcher FAILED to start: the plugins directory could not be \
             created, so plugin changes will go unobserved; the running plugins \
             are unchanged"
        );
        return (None, true);
    }
    start_plugin_watcher(refused, dir.to_path_buf())
}

/// Watch `plugins_dir` for changes and REFUSE to apply them (C2).
///
/// This function used to hot-reload: a `.lua` file appearing in the plugins
/// directory was compiled and run in-process within about a second, with no
/// verification of the bytes at all. Any process running as the same user could
/// therefore reach in-process execution by writing one file.
///
/// It now records the change in `refused` and stops. The live
/// [`PluginManager`] is never touched, so a plugin already running keeps
/// serving the exact set it was loaded with — the content hash recorded at load
/// time still describes it. The change takes effect on the next restart, which
/// is an explicit operator action; there is no silent swap and no new IPC
/// surface to invent, because the shell exposes no plugin command at all.
///
/// `refused` counts observed change events so the shell can surface a loud,
/// visible refusal rather than ignoring the edit silently.
/// The bool is true when the watcher failed to start: the caller
/// records it on AppState so a dead watcher never reads as a
/// healthy watcher with zero refusals. A failed start is not a
/// refused change, so it does not touch the counter.
fn start_plugin_watcher(
    refused: Arc<AtomicU64>,
    plugins_dir: PathBuf,
) -> (Option<notify::RecommendedWatcher>, bool) {
    // The closure owns a copy: `plugins_dir` is still needed for the watch call
    // below and the log line, and it is a small path, not a hot loop.
    let watched = plugins_dir.clone();
    let mut watcher = match notify::RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            record_plugin_watch_event(&refused, &watched, res);
        },
        notify::Config::default(),
    ) {
        Ok(w) => w,
        Err(e) => {
            tracing::error!(
                error = %e,
                dir = %plugins_dir.display(),
                "plugin watcher FAILED to start: plugin changes will go unobserved; the running plugins are unchanged"
            );
            return (None, true);
        }
    };

    if let Err(e) = watcher.watch(&plugins_dir, notify::RecursiveMode::Recursive) {
        tracing::error!(
            error = %e,
            dir = %plugins_dir.display(),
            "plugin watcher FAILED to start: plugin changes will go unobserved; the running plugins are unchanged"
        );
        return (None, true);
    }

    tracing::info!(
        dir = %plugins_dir.display(),
        "plugin watcher started — changes are refused, not hot-reloaded"
    );
    (Some(watcher), false)
}

/// Resolve the live database path, running the one-time data-dir migration.
///
/// `pub(crate)` because the setup closure calls this BEFORE `AppState::new` to
/// check for a pending restore request; `AppState::new` itself resolves the same
/// path through here, so both agree on one location.
pub(crate) fn resolve_db_path(app: &AppHandle) -> Result<PathBuf, AppError> {
    let dir = resolve_app_data_dir(app.path().app_data_dir()).map_err(AppError::Internal)?;
    prepare_db_path(&dir)
}

/// Prepare the data directory the live database lives in and answer its path.
///
/// Split out of [`resolve_db_path`] so the one-time legacy migration and the
/// owner-only hardening can be driven from a value (a plain directory) instead
/// of a live `AppHandle`: both decisions are about the filesystem, and a test
/// that cannot name them cannot prove that an upgrading install keeps its data
/// or that the copy is refused when it cannot be written.
///
/// Order matters. The legacy copy is migrated FIRST, because
/// `migrate_legacy_db` is what verifies the copy and then secure-deletes the
/// unprotected original; hardening second, so a directory this boot created is
/// repaired by the same pass. A failed migration is reported with both paths --
/// an operator needs to know which file was refused and where it was going.
pub(crate) fn prepare_db_path(dir: &Path) -> Result<PathBuf, AppError> {
    // A non-directory where the data directory belongs (a stray file, a
    // broken symlink) can never hold kasir.db. Refuse it here, by name:
    // answering Ok would defer the failure to the database open, after
    // harden_dir had already chmodded the stray file. A symlink TO a
    // directory is fine -- metadata follows it -- and a missing
    // directory is fine: the open creates it.
    if std::fs::symlink_metadata(dir).is_ok()
        && !std::fs::metadata(dir).is_ok_and(|meta| meta.is_dir())
    {
        return Err(AppError::Internal(format!(
            "app data path {dir:?} exists and is not a directory; \
             refusing to place the database under it"
        )));
    }
    // The canonical database path itself must be a regular file when
    // anything sits there. A directory answered Ok and deferred the
    // failure to the database open, a FIFO would wedge that open
    // outright, and a broken symlink reads as absent to exists(), so
    // the legacy migration below copied through the link and created
    // its target outside the hardened data directory. Metadata
    // follows symlinks, so a link to a regular database stays
    // legitimate; a missing path is the fresh install.
    let new_db = dir.join("kasir.db");
    if std::fs::symlink_metadata(&new_db).is_ok()
        && !std::fs::metadata(&new_db).is_ok_and(|meta| meta.is_file())
    {
        return Err(AppError::Internal(format!(
            "canonical database path {new_db:?} exists and is not a regular file;              refusing to open or migrate onto it"
        )));
    }
    if let Some(base) = dir.parent() {
        let old_db = base.join("com.ozpos.app").join("oz-pos.db");
        // A legacy path that is not a regular file must be refused
        // BEFORE the copy, not discovered after it: migrate_legacy_db
        // copies through a symlink and only then finds secure-delete
        // refusing the link, so boot failed with the canonical copy
        // already landed (and a FIFO would block the copy outright).
        // Only when the canonical database is absent -- when it exists
        // the legacy file is untouched whatever it is.
        if !new_db.exists()
            && let Ok(meta) = std::fs::symlink_metadata(&old_db)
            && !meta.is_file()
        {
            return Err(AppError::Internal(format!(
                "migrating db from {old_db:?} to {new_db:?}: legacy database \
                 is not a regular file; refusing to copy through a link or \
                 special file"
            )));
        }
        platform_core::file_hardening::migrate_legacy_db(&old_db, &new_db).map_err(|e| {
            AppError::Internal(format!("migrating db from {old_db:?} to {new_db:?}: {e}"))
        })?;
    }
    if dir.exists()
        && let Err(e) = platform_core::file_hardening::harden_dir(dir)
    {
        tracing::warn!(path = %dir.display(), error = %e, "could not harden app data dir");
    }
    Ok(dir.join("kasir.db"))
}

/// Bounded `try_lock` retry for [`Drop`]: poll `attempt` up to
/// `retries` times, sleeping `interval` between failures, and return
/// its first success. `blocking_lock` is not an option in `Drop` (the
/// holder may be waiting on runtime shutdown), and a single
/// `try_lock` silently skips shutdown work whenever a command is
/// mid-flight — the bounded poll is the middle ground. Extracted so
/// the bound itself is testable without a contended real lock.
fn retry_bounded<T>(
    retries: usize,
    interval: std::time::Duration,
    mut attempt: impl FnMut() -> Option<T>,
) -> Option<T> {
    for i in 0..retries {
        if let Some(value) = attempt() {
            return Some(value);
        }
        if i + 1 < retries {
            std::thread::sleep(interval);
        }
    }
    None
}

impl Drop for AppState {
    fn drop(&mut self) {
        // Stop the local API server first: its handlers share `db`, so
        // closing the listener before the kernel drain avoids serving
        // requests against a half-stopped backend. Same bounded retry
        // as the kernel below: a single try_lock silently left the
        // listener running whenever a lifecycle transition held the
        // lock at drop time.
        // Outer Option = lock acquired; inner = a handle was present.
        // Conflating them would burn the full retry window on every
        // drop of a state that never started the server.
        // LAN first: it is the network-facing listener (ADR-88),
        // so it closes before loopback and the kernel drain.
        let lan_acquired = retry_bounded(200, std::time::Duration::from_millis(10), || {
            self.local_api_lan.try_lock().ok().map(|mut g| g.take())
        });
        match lan_acquired {
            Some(Some(handle)) => handle.stop(),
            Some(None) => {}
            None => {
                tracing::warn!(
                    "LAN local API lock contended at drop; listener may not have stopped"
                );
            }
        }
        let acquired = retry_bounded(200, std::time::Duration::from_millis(10), || {
            self.local_api.try_lock().ok().map(|mut g| g.take())
        });
        match acquired {
            Some(Some(handle)) => handle.stop(),
            Some(None) => {}
            None => {
                tracing::warn!("local API lock contended at drop; listener may not have stopped");
            }
        }

        // Signal kernel shutdown (M-2). This tells any kernel command
        // holding the lock to abort early, reducing contention during the
        // retry loop below. The receiver is a no-op for now — infrastructure
        // for future long-running kernel operations.
        if let Some(tx) = self.kernel_shutdown.take() {
            let _ = tx.send(());
            tracing::info!("kernel shutdown signal sent");
        }

        tracing::info!("stopping kernel modules");
        // Retry the lock for up to 2000ms (200 × 10ms) before giving up. This addresses
        // a Windows window-lifecycle bottleneck where `try_lock()` would
        // silently skip `stop_all()` if a Tauri command was mid-execution.
        // A single `try_lock()` is too aggressive during shutdown because
        // commands may still be draining. But `blocking_lock()` risks a
        // deadlock if a command holding the lock is waiting for the runtime
        // to shut down (circular dependency). The bounded retry loop
        // gives commands time to finish while guaranteeing the Drop
        // doesn't hang indefinitely. Increased from 50→200 for a more
        // generous shutdown window (M-2).
        const DROP_LOCK_RETRIES: usize = 200;
        let stopped = retry_bounded(
            DROP_LOCK_RETRIES,
            std::time::Duration::from_millis(10),
            || {
                self.kernel.try_lock().ok().map(|mut kernel| {
                    let _ = kernel.stop_all();
                })
            },
        )
        .is_some();
        if !stopped {
            tracing::warn!(
                "kernel lock contended after {}ms, skipping stop_all — \
                 modules may not have been stopped cleanly",
                DROP_LOCK_RETRIES * 10,
            );
        }
    }
}

/// `ScratchDir` bound in [`AppState::for_test`] and carried by the state for
/// its whole lifetime, so the per-test `store-<id>.sqlite` root it owns cannot
/// be deleted while the manager still uses it.
///
/// Dropping it IS the cleanup: `ScratchDir::drop` removes the directory. That
/// is why it must travel with the state rather than be stored as a bare path
/// from a helper — a helper that builds the guard and returns only
/// `.path().to_path_buf()` deletes the directory at its own closing brace, and
/// every later store open then fails with SQLite `CannotOpen` (os error 14).
/// Gated like the field that uses it: a dev-dependency is not linked in a
/// non-test build, so an ungated alias leaves `cargo check -p kasirmu-app`
/// (no --all-targets) unable to resolve the crate.
#[cfg(test)]
type TestScratch = kasirmu_test_support::ScratchDir;

#[cfg(test)]
impl AppState {
    /// Construct an `AppState` suitable for unit tests.
    /// Creates a lightweight Tauri app handle via `tauri::test::mock_builder`.
    pub fn for_test() -> Self {
        let db = Arc::new(Mutex::new(Connection::open_in_memory().unwrap()));
        // A private, self-deleting root for this state's store databases.
        // The guard is MOVED into the struct below (not dropped here), so it
        // lives exactly as long as the state does: the manager opens store
        // files lazily, after this constructor has returned, and dropping the
        // guard would delete the root before the first `open_store`.
        let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-desktop-store");
        let store_dir = scratch.path().to_path_buf();
        Self {
            db,
            db_manager: StoreDatabaseManager::new(store_dir, kasirmu_core::migrations::ALL),
            registry: Arc::new(DriverRegistry::default()),
            app: None,
            media_cache_dir: None,
            log_dir: None,
            logo_picker: None,
            local_api_image_dir: Err("no app cache dir in this test runtime".to_string()),
            db_path: ":memory:".into(),
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            plugins: Arc::new(Mutex::new(None)),
            plugin_watcher: None,
            plugin_change_refused: Arc::new(AtomicU64::new(0)),
            plugin_watcher_failed: false,
            sync_daemon: SyncDaemon::new(),
            pg_sync_daemon: PgSyncDaemon::new(),
            cache: kasirmu_core::cache::create_cache("redis://127.0.0.1/", 300),
            inventory_pubsub_shutdown: None,
            kernel_shutdown: None,
            session_store: Arc::new(RwLock::new(HashMap::new())),
            session_ttl_seconds: 86400,
            terminal_id: Arc::new(Mutex::new(None)),
            picker_ticket_secret: b"test-picker-ticket-secret".to_vec(),
            topology_apply_lock: Mutex::new(()),
            local_api: Mutex::new(None),
            local_api_lan: Mutex::new(None),
            local_api_lan_last_error: Mutex::new(None),
            local_api_op: Mutex::new(()),
            kds_queue_cache: Arc::new(RwLock::new(kasirmu_lan::KdsQueueSnapshot::default())),
            table_lease_tracker: Arc::new(RwLock::new(kasirmu_lan::TableLeaseTracker::new())),
            test_scratch: Some(scratch),
        }
    }

    /// Construct a test state with a caller-provided global database connection.
    ///
    /// This keeps authorization tests independent from the production app
    /// bootstrap while preserving the same global-identity lookup path.
    pub fn for_test_with_conn(conn: Connection) -> Self {
        let mut state = Self::for_test();
        state.db = Arc::new(Mutex::new(conn));
        state
    }

    /// Construct a test state with an isolated store database directory.
    ///
    /// The production state owns this manager, so injecting it here lets
    /// scope tests prove that a session cannot observe another store's file.
    pub fn for_test_with_db_manager(db_manager: StoreDatabaseManager) -> Self {
        let mut state = Self::for_test();
        state.db_manager = db_manager;
        state
    }
}

/// Decide which app data directory the shell may use. A relative,
/// empty or "." resolution is refused: every consumer (the live
/// database and its legacy migration copy, the plugins directory)
/// would otherwise read, write and execute under the launch CWD
/// instead of the per-user app data directory. Split from the
/// `AppHandle` lookup so the refusal paths are testable without
/// mocking Tauri; mirrors `resolve_media_cache_dir`.
pub(crate) fn resolve_app_data_dir<E: std::fmt::Display>(
    resolved: Result<PathBuf, E>,
) -> Result<PathBuf, String> {
    match resolved {
        Ok(dir) if dir.is_absolute() => Ok(dir),
        Ok(dir) => Err(format!(
            "app data dir {dir:?} is not absolute; refusing to use a directory relative to the launch CWD"
        )),
        Err(e) => Err(format!("resolving app data dir: {e}")),
    }
}

/// Decide which log directory the shell may use. A relative,
/// empty or "." resolution is refused: the rolling file log and
/// the crash-telemetry append would write under the launch CWD,
/// and the diagnostics export would read whatever log-shaped
/// files sit there into the support bundle. Callers degrade to
/// stdout/stderr-only logging on `Err`, exactly as they already
/// did for a failed resolution. Split from the `AppHandle`
/// lookup so the refusal paths are testable without mocking
/// Tauri; mirrors `resolve_app_data_dir`.
/// Build the production logo picker: the Tauri dialog plugin, filtered to
/// image files, awaited through a oneshot the plugin's main-thread callback
/// completes. Split out of the branding door so the queueing detail lives once,
/// next to the field it fills.
fn tauri_logo_picker(app: &AppHandle) -> LogoPicker {
    use tauri_plugin_dialog::DialogExt as _;

    let app = app.clone();
    Arc::new(move || {
        let app = app.clone();
        Box::pin(async move {
            let (tx, rx) = tokio::sync::oneshot::channel();
            app.dialog()
                .file()
                .add_filter("Images", &["png", "jpg", "jpeg", "gif", "svg", "webp"])
                .pick_file(move |file| {
                    let _ = tx.send(file);
                });
            // `rx.await` ERRORS only when the sender is dropped without sending,
            // which means the picker callback never ran: the plugin dispatches it
            // with `let _ = handle.run_on_main_thread(...)`
            // (tauri-plugin-dialog-2.7.1/src/desktop.rs:148), discarding the Result,
            // so a failed dispatch drops the callback silently and the user sees a
            // cancelled dialog. The two are different events, so the failure is
            // named rather than folded into a `None` the UI renders as a no-op.
            let file = rx.await.map_err(|_| {
                "the file picker callback never ran (main-thread dispatch did not complete)"
                    .to_string()
            })?;
            Ok(file.map(|f| f.to_string()))
        })
    })
}

pub(crate) fn resolve_log_dir<E: std::fmt::Display>(
    resolved: Result<PathBuf, E>,
) -> Result<PathBuf, String> {
    match resolved {
        Ok(dir) if dir.is_absolute() => Ok(dir),
        Ok(dir) => Err(format!(
            "app log dir {dir:?} is not absolute; refusing to use a directory relative to the launch CWD"
        )),
        Err(e) => Err(format!("resolving app log dir: {e}")),
    }
}

/// Decide which plugins directory may load executable plugin code.
/// `Err` means no plugins are loaded and none are watched; the
/// caller turns it into a degraded manager so the refusal cannot
/// be mistaken for a healthy no-plugin install downstream.
fn resolve_plugins_dir<E: std::fmt::Display>(
    resolved: Result<PathBuf, E>,
) -> Result<PathBuf, String> {
    resolve_app_data_dir(resolved).map(|dir| dir.join("plugins"))
}

/// Build the startup plugin manager and the directory to watch.
/// An accepted root loads (or degrades on a broken set); a refused
/// root degrades with the refusal as the reason and watches
/// nothing. Either way a manager is installed: an absent manager
/// is the healthy no-plugin state the bridge doors treat as
/// "no merchant rules to enforce", which a refusal must never
/// impersonate.
fn resolve_plugin_manager<E: std::fmt::Display>(
    resolved: Result<PathBuf, E>,
) -> (Option<PathBuf>, PluginManager) {
    match resolve_plugins_dir(resolved) {
        Ok(dir) => {
            let manager = PluginManager::load_or_degraded(&dir);
            (Some(dir), manager)
        }
        Err(e) => {
            tracing::warn!("{e}; no plugins loaded, checkout validation will refuse");
            (None, PluginManager::degraded(e))
        }
    }
}

/// Decide which media cache directory `bridge_ctx` may inject.
/// `None` means no media root: bridge product-image/avatar doors then
/// refuse instead of reading, writing and evicting files under a
/// directory relative to the launch CWD. Split from the `AppHandle`
/// lookup so the refusal paths are testable without mocking Tauri;
/// mirrors the mobile shell and `resolve_image_push_cache_dir`.
/// A missing handle stays silent — headless/test is its normal state
/// and `bridge_ctx` is built per command.
pub(crate) fn resolve_media_cache_dir<E: std::fmt::Display>(
    resolved: Option<Result<PathBuf, E>>,
) -> Option<PathBuf> {
    match resolved {
        Some(Ok(dir)) if dir.is_absolute() => Some(dir),
        Some(Ok(dir)) => {
            tracing::warn!(
                cache_dir = %dir.display(),
                "app cache dir is not absolute; no media root"
            );
            None
        }
        Some(Err(e)) => {
            tracing::warn!("resolving app cache dir: {e}");
            None
        }
        None => None,
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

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
use std::path::PathBuf;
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
    /// at startup; defaults to 86400 (24 hours). Set to 0 to disable
    /// session expiry (development mode).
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

impl AppState {
    /// Open the DB at `<app_data_dir>/kasir.db`, run migrations, and
    /// create the empty driver registry.
    pub fn new(app: &AppHandle) -> Result<Self, AppError> {
        let db_path = resolve_db_path(app)?;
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
        let has_default: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tenant_subscription WHERE tenant_id = 'default')",
                [],
                |row| row.get(0),
            )
            .unwrap_or(false);
        if !has_default
            && let Ok(written) = conn.execute(
                "INSERT OR IGNORE INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key)
                 SELECT 'default', tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key
                 FROM tenant_subscription
                 ORDER BY updated_at DESC
                 LIMIT 1",
                [],
            )
                && written > 0 {
                    tracing::info!("reconciled 'default' tenant_subscription from existing tenant row");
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

        // ── Cache layer initialisation (read settings BEFORE moving conn) ──
        let redis_url = kasirmu_core::Settings::get_redis_url(&conn).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "failed to read redis_url setting, falling back to localhost");
            "redis://127.0.0.1/".into()
        });
        let cache_ttl = kasirmu_core::Settings::get_redis_cache_ttl(&conn).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "failed to read cache_ttl setting, falling back to 300s");
            300u64
        });
        let cache = platform_startup::init_cache(&redis_url, cache_ttl);

        // ── Session TTL ──────────────────────────────────────────────
        // Read from settings; default 24h. 0 or missing = no expiry.
        // MUST be read before `conn` is moved into `Arc::new(Mutex::new(conn))`.
        let session_ttl_seconds: i64 = kasirmu_core::Settings::get(&conn, "session.ttl_seconds")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(86400);

        // ── OZ_TERMINAL_ID for multi-terminal support ───────────────
        // On subsequent launches where MultiTerminal is already enabled,
        // look up the registered terminal by hostname. The terminal_id is
        // stored in AppState (typed field) instead of the process env var.
        // The Redis pub/sub subscriber and inventory change publisher read
        // it from this field — they no longer call std::env::var().
        let terminal_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let reg = kasirmu_core::Settings::load_features(&conn).unwrap_or_default();
        if reg.is_enabled(kasirmu_core::Feature::MultiTerminal) {
            let device_id = std::env::var(COMPUTERNAME_ENV)
                .or_else(|_| std::env::var(HOSTNAME_ENV))
                .unwrap_or_default();
            if !device_id.is_empty() {
                let store = kasirmu_core::db::Store::new(&conn);
                if let Ok(Some(terminal)) = store.get_terminal_by_device_id(&device_id) {
                    *terminal_id.blocking_lock() = Some(terminal.id.clone());
                    tracing::info!(
                        terminal_id = %terminal.id,
                        device_id = %device_id,
                        "terminal_id set at startup for multi-terminal"
                    );
                }
            }
        }

        // ── Start inventory pub/sub listener (Redis only) ────────────
        let pubsub_terminal_id = terminal_id.blocking_lock().clone();
        let inventory_pubsub_shutdown =
            cache.start_inventory_pubsub(cache.clone(), pubsub_terminal_id);
        if inventory_pubsub_shutdown.is_some() {
            tracing::info!("inventory pub/sub listener started");
        }

        let db = Arc::new(Mutex::new(conn));

        // ── Store-scoped database manager (ADR #4 Phase 2) ────────
        let db_dir = db_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let db_manager = StoreDatabaseManager::new(db_dir, kasirmu_core::migrations::ALL);

        let registry = Arc::new(DriverRegistry::default());

        // Load plugins from <app_data_dir>/plugins/.
        let plugins_dir = app.path().app_data_dir().ok().map(|d| d.join("plugins"));
        // A failed plugin load yields a degraded manager, not None:
        // None means "no plugins", and mapping a broken set to it let
        // checkout proceed unvalidated. The degraded manager fails
        // validate_order closed and keeps the error visible.
        let plugins: Arc<Mutex<Option<PluginManager>>> = Arc::new(Mutex::new(
            plugins_dir
                .as_ref()
                .map(|dir| PluginManager::load_or_degraded(dir)),
        ));

        // Start the plugin change watcher (C2). It refuses rather than reloads:
        // a changed plugin set is never swapped into the live runtime.
        let plugin_change_refused = Arc::new(AtomicU64::new(0));
        let plugin_watcher = match plugins_dir.as_ref() {
            Some(dir) if dir.exists() => {
                start_plugin_watcher(plugin_change_refused.clone(), dir.clone())
            }
            _ => None,
        };

        // ── Kernel shutdown channel (M-2) ────────────────────────────
        // The receiver is dropped here — the infrastructure is in place for
        // future long-running kernel operations to listen for shutdown.
        let (kernel_shutdown_tx, _kernel_shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        tracing::info!(
            cache_healthy = cache.is_healthy(),
            ?db_path,
            plugins_loaded = plugins.try_lock().is_ok_and(|g| g.is_some()),
            "AppState initialised"
        );

        Ok(Self {
            db,
            db_manager,
            registry,
            app: Some(app.clone()),
            db_path,
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            plugins,
            plugin_watcher,
            plugin_change_refused,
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
/// and breaking boot on a fresh install.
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
        // Promote the canonical 'default' store to primary. The unique partial
        // index on is_primary = 1 allows at most one primary store, so only
        // promote when no other store is already primary (multi-store case).
        let affected = tx.execute(
            "UPDATE locations SET is_primary = 1
             WHERE id = 'default'
               AND NOT EXISTS (
                 SELECT 1 FROM locations WHERE is_primary = 1 AND id != 'default'
               )",
            [],
        )?;
        if affected > 0 {
            tracing::info!("promoted 'default' store profile to primary");
        }
    }
    tx.commit()?;
    Ok(())
}

impl AppState {
    /// Create a `Store` with the shared cache layer and terminal
    /// identity for pub/sub message tagging.
    ///
    /// Command handlers should use this instead of `Store::new(&conn)`
    /// to benefit from Redis caching (when configured) and to ensure
    /// inventory-change pub/sub messages are correctly tagged with the
    /// terminal's identity.
    /// Create a `Store` with the shared cache layer and a pre-acquired
    /// terminal identity for pub/sub message tagging.
    ///
    /// Callers should acquire the terminal_id via
    /// `state.terminal_id.lock().await.clone()` BEFORE locking the
    /// database, so the db guard never crosses an await point.
    ///
    /// Command handlers should use this instead of `Store::new(&conn)`
    /// to benefit from Redis caching (when configured) and to ensure
    /// inventory-change pub/sub messages are correctly tagged with the
    /// terminal's identity.
    pub fn store_with_tid<'a>(
        &self,
        conn: &'a Connection,
        tid: Option<String>,
    ) -> kasirmu_core::db::Store<'a> {
        kasirmu_core::db::Store::with_cache(conn, self.cache.clone()).with_terminal_id(tid)
    }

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

        // Double-check: another thread may have already removed or refreshed it.
        if let Some(ctx) = store.get(token)
            && ctx.is_expired()
        {
            store.remove(token);
            // Masked, not raw: this fires on ordinary use of a stale token,
            // and a session token is a bearer credential — anyone who reads
            // it off a console or a support capture can act as that session
            // without knowing the PIN.
            tracing::info!(token = %mask_token(token), "session expired — removed from store");
        }

        Err(AppError::InvalidSession)
    }

    /// Remove every session bound to `user_id` except the token in
    /// `keep_token` (STAFF-03 PIN rotation).
    ///
    /// The caller's own session is preserved — they authenticated moments
    /// ago and the UI follows up with a reload using the same token — while
    /// stale terminal sessions issued under the old PIN are invalidated.
    pub fn invalidate_user_sessions_except(&self, user_id: &str, keep_token: &str) -> usize {
        let mut store = match self.session_store.write() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("session store lock poisoned during invalidation: {e}");
                return 0;
            }
        };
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

    /// Remove a single session token from the store (SaaS-3 L194 org switch).
    ///
    /// Returns `true` if the token was present and removed. The caller —
    /// `switch_organization` — uses this to invalidate the *current* token
    /// BEFORE minting the new session, so the old token is dead before any
    /// new session exists. This is the load-bearing half of the
    /// invalidate-then-mint ordering that prevents both tokens being live at
    /// once; it is deliberately distinct from `invalidate_user_sessions_except`,
    /// which sweeps every token for a user.
    pub fn invalidate_session(&self, token: &str) -> bool {
        let mut store = match self.session_store.write() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("session store lock poisoned during single invalidation: {e}");
                return false;
            }
        };
        store.remove(token).is_some()
    }

    /// Remove all expired sessions from the store in a single sweep.
    ///
    /// Called periodically by the background session-cleanup daemon
    /// (every 5 minutes). Also called lazily during `create_session`
    /// when the store is approaching capacity.
    pub fn prune_expired_sessions(&self) -> usize {
        let mut store = match self.session_store.write() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("session store lock poisoned during prune: {e}");
                return 0;
            }
        };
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
        let binding: Option<String> = db
            .query_row(
                "SELECT bound_location_id FROM terminals WHERE id = ?1",
                rusqlite::params![restaurant_pos_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| AppError::Internal(format!("querying terminal binding: {e}")))?;
        binding.ok_or_else(|| {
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
fn start_plugin_watcher(
    refused: Arc<AtomicU64>,
    plugins_dir: PathBuf,
) -> Option<notify::RecommendedWatcher> {
    // The closure owns a copy: `plugins_dir` is still needed for the watch call
    // below and the log line, and it is a small path, not a hot loop.
    let watched = plugins_dir.clone();
    let mut watcher = match notify::RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            let count = refused.fetch_add(1, Ordering::SeqCst) + 1;
            match res {
                Ok(event) => tracing::error!(
                    ?event,
                    dir = %watched.display(),
                    refusals = count,
                    "plugin change REFUSED: the plugin host does not hot-swap an unverified \
                     plugin set. The running plugins are unchanged; restart the app to load \
                     the new set."
                ),
                Err(e) => tracing::error!(
                    error = %e,
                    dir = %watched.display(),
                    refusals = count,
                    "plugin watcher error"
                ),
            }
        },
        notify::Config::default(),
    ) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!(error = %e, "failed to create plugin file watcher");
            return None;
        }
    };

    if let Err(e) = watcher.watch(&plugins_dir, notify::RecursiveMode::Recursive) {
        tracing::warn!(error = %e, "failed to watch plugins directory");
        return None;
    }

    tracing::info!(
        dir = %plugins_dir.display(),
        "plugin watcher started — changes are refused, not hot-reloaded"
    );
    Some(watcher)
}

/// Resolve the live database path, running the one-time data-dir migration.
///
/// `pub(crate)` because the setup closure calls this BEFORE `AppState::new` to
/// check for a pending restore request; `AppState::new` itself resolves the same
/// path through here, so both agree on one location.
pub(crate) fn resolve_db_path(app: &AppHandle) -> Result<PathBuf, AppError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Internal(format!("resolving app data dir: {e}")))?;

    // ── Data-dir migration ─────────────────────────────────────────────
    // Before the bundle identifier change (com.ozpos.app → mu.kasir.app),
    // the DB lived at <base>/com.ozpos.app/oz-pos.db. After the change,
    // app_data_dir() returns the new path. Migrate the old DB so existing
    // installs keep their data; the copy is verified, hardened, and the
    // legacy plaintext copy secure-deleted (it used to survive forever
    // as a second unprotected copy of the whole database).
    if let Some(base) = dir.parent() {
        let old_db = base.join("com.ozpos.app").join("oz-pos.db");
        let new_db = dir.join("kasir.db");
        platform_core::file_hardening::migrate_legacy_db(&old_db, &new_db).map_err(|e| {
            AppError::Internal(format!("migrating db from {old_db:?} to {new_db:?}: {e}"))
        })?;
    }
    // Owner-only data dir, repaired every boot.
    if dir.exists()
        && let Err(e) = platform_core::file_hardening::harden_dir(&dir)
    {
        tracing::warn!(path = %dir.display(), error = %e, "could not harden app data dir");
    }

    Ok(dir.join("kasir.db"))
}

impl Drop for AppState {
    fn drop(&mut self) {
        // Stop the local API server first: its handlers share `db`, so
        // closing the listener before the kernel drain avoids serving
        // requests against a half-stopped backend.
        if let Some(handle) = self.local_api.try_lock().ok().and_then(|mut g| g.take()) {
            handle.stop();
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
        let mut stopped = false;
        for _ in 0..DROP_LOCK_RETRIES {
            if let Ok(mut kernel) = self.kernel.try_lock() {
                let _ = kernel.stop_all();
                stopped = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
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
            db_path: ":memory:".into(),
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            plugins: Arc::new(Mutex::new(None)),
            plugin_watcher: None,
            plugin_change_refused: Arc::new(AtomicU64::new(0)),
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

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

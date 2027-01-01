/*
last audited 25-07-26 by RSA-Agent (mobile-tauri slice A: verified)
crate: kasirmu-mobile | status: SAFE | lint: CLEAN
findings: clean — matches desktop-tauri guarded patterns. Coverage note: verified under the risk-ranked sampling protocol (global sweep clean), not line-by-line deep read
next: none | perf: N/A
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
//! creates an empty `DriverRegistry`. Hardware is registered at runtime
//! via the setup wizard (or a future `init_hardware` command); the front
//! end never assumes a particular device is plugged in at startup.
//!
//! # Connection pooling
//!
//! The `Mutex<Connection>` here is a single-connection placeholder. A
//! real deployment will switch to `r2d2_sqlite` or `deadpool-sqlite`
//! so that Tauri commands can issue concurrent reads (the `rust-backend`
//! skill prescribes this; switching is mechanical).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::RwLock;

/// A per-instance scratch directory for a TEST store database, inside the
/// gitignored `target/` tree.
///
/// Why not `std::env::temp_dir()`: that resolves `TEMP`/`TMP`, and on this
/// project's Windows machines the MACHINE-level value is `C:\WINDOWS\TEMP` — a
/// directory an ordinary user may create inside but cannot delete from. The two
/// `AppState` test constructors below are the shared fixture every mobile test
/// goes through, so a failure here took out **144 tests at once** with
/// `Access is denied (os error 5)` while the code under test was fine. Measured
/// 2026-10-21.
///
/// The root is `kasirmu_test_support::scratch_root()` — the workspace's ONE copy
/// of that walk-up (`target/` is gitignored at `.gitignore:2`, so nothing created
/// here can be committed), and the per-call UUID keeps parallel tests apart.
#[cfg(test)]
fn test_scratch_store_dir() -> PathBuf {
    kasirmu_test_support::scratch_root()
        .join(format!("kasirmu-test-store-{}", uuid::Uuid::now_v7()))
}

/// The shared `target/test-scratch` root, created if absent.
///
/// `pub(crate)` because the crate's test modules create fixtures that need a
/// plain path rather than a guard too. The lookup itself is
/// `kasirmu_test_support::scratch_root()` — one copy workspace-wide — so this
/// stays a delegate and owns no path arithmetic of its own.
#[cfg(test)]
pub(crate) fn test_scratch_root() -> PathBuf {
    kasirmu_test_support::scratch_root()
}

use kasirmu_security::mask::mask_token;
use rusqlite::Connection;
use tauri::AppHandle;
use tauri::Manager;
use tokio::sync::{Mutex, oneshot};

use kasirmu_core::cache::{Cache, create_cache};
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_hal::DriverRegistry;
use kasirmu_plugin::PluginManager;
use platform_core::StoreDatabaseManager;
use platform_kernel::Kernel;
use platform_sync::daemon::SyncDaemon;

use crate::error::AppError;

/// Shared application state.
pub struct AppState {
    /// SQLite connection for the local store. Wrapped in a `Mutex` so
    /// commands can borrow it across `.await` points safely.
    ///
    /// `Arc`-wrapped because `BridgeCtx::db` borrows
    /// `&Arc<Mutex<Connection>>`. The wrapper is invisible to call sites:
    /// `state.db.lock()` and `&state.db` keep compiling through `Arc`'s
    /// `Deref`, and every clone names the *same* connection — there is no
    /// second handle here to fall out of sync with.
    pub db: Arc<Mutex<Connection>>,

    /// HAL driver registry. Use `state.registry.scanner(id)` etc.
    pub registry: Arc<DriverRegistry>,

    /// Tauri app handle, used for emitting events to the front-end.
    /// `None` in test or headless contexts where no UI is attached.
    ///
    /// Also the source of the two legs `BridgeCtx` takes from the shell:
    /// `media_cache_dir` (resolved here, since no tauri type may enter
    /// `kasirmu-bridge`) and `emitter` (boxed `TauriEventSink`).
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

    /// In-memory session store mapping opaque session tokens to resolved
    /// [`SessionContext`] values. ADR #4 / ADR #7.
    pub session_store: Arc<RwLock<HashMap<String, SessionContext>>>, // skipcq -- RwLock<HashMap> deliberate: session mint prunes expired entries (retain) and LRU-evicts by scanning created_at under one write lock; a sharded map cannot do whole-map prune/evict atomically

    /// Session TTL in seconds. Read from `session.ttl_seconds` setting
    /// at startup; defaults to 86400 (24 hours). No value disables
    /// session expiry.
    pub session_ttl_seconds: i64,

    /// Terminal identifier for multi-terminal deployments.
    ///
    /// Set once at startup or via set_feature(MultiTerminal, true).
    /// Consumers (Redis pub/sub subscriber, inventory change publisher)
    /// read this field instead of calling std::env::var().
    ///
    /// `Arc`-wrapped for `BridgeCtx::terminal_id`, exactly as `db` above
    /// (see that field's note for why the wrapper costs no call site).
    pub terminal_id: Arc<tokio::sync::Mutex<Option<String>>>,

    /// Store-scoped database manager (ADR #4 Phase 2 / ADR #7).
    /// Each resolved store is opened in its own migrated SQLite database.
    pub db_manager: StoreDatabaseManager,

    /// Cache layer handed to bridge bodies that build `Store::with_cache`.
    ///
    /// **The tablet runs uncached.** `cache-redis` is not in `kasirmu-core`'s
    /// default feature set and this shell does not enable it, so
    /// `create_cache` always reaches its documented fallback: a `NoopCache`
    /// that "always misses" and reports `is_healthy() == false`
    /// (`crates/kasirmu-core/src/cache.rs`). The URL passed at construction is
    /// deliberately empty — this shell owns no Redis to point at. The field
    /// exists because `BridgeCtx` requires the leg, **not** because a
    /// working cache is wired: read "uncached" here, never "cached".
    pub cache: Arc<dyn Cache>,

    /// Plugin-manager slot, present to satisfy `BridgeCtx::plugins`
    /// (`&Mutex<Option<PluginManager>>`).
    ///
    /// Loaded at startup from `<data_dir>/plugins/` via
    /// `PluginManager::load_or_degraded`, like desktop: a missing or
    /// empty directory is a healthy no-plugin manager, while a broken
    /// plugin set yields a degraded manager that fails validation
    /// closed instead of silently disabling merchant rules. `None`
    /// remains only in test constructors.
    pub plugins: Mutex<Option<PluginManager>>,

    /// Serialises topology Applies within this process, to satisfy
    /// `BridgeCtx::topology_apply_lock`.
    ///
    /// Inert here for one checkable reason: this shell exposes **no
    /// topology surface at all** — `commands/authz.rs` records that the
    /// tablet `AppError` has no `TopologyValidation` variant — so nothing
    /// takes this lock and it never contends.
    /// **If a topology command is ever added to the tablet, this stops
    /// being a placeholder and becomes a real serialisation guarantee: the
    /// line must be revisited then** to confirm it guards the same
    /// cross-database diff the desktop lock guards (and that no second
    /// tablet-side lock has appeared beside it, which would guard nothing).
    pub topology_apply_lock: Mutex<()>,

    /// Per-process secret for the pre-session picker ticket HMAC.
    ///
    /// Parity with the desktop client (audit-open-findings residual). Generated
    /// once at startup. Tickets are short-lived (5 min) and die with
    /// the process, so the secret is never persisted — a restart
    /// simply invalidates outstanding tickets.
    pub picker_ticket_secret: Vec<u8>,

    /// Canonical background sync daemon (`platform-sync`), push-only
    /// on the tablet: pull stays disabled until its own decision/soak
    /// (first-pull replay into the global DB, scoped-vs-global
    /// settings split). Commands nudge it via
    /// [`SyncDaemon::nudge`] (SYNC-EW) and the Android trim-memory
    /// door reports through its shared memory-pressure gate, so the
    /// wakeup and pressure signals have exactly one owner.
    pub sync_daemon: SyncDaemon,
}

/// Directory plugins and the store-scoped databases live in: the
/// global database's own directory, and only when that is absolute.
///
/// `AppState::new` loads merchant-rule plugins from
/// `<data_dir>/plugins/` (Lua executed in-process) and hands the
/// same directory to `StoreDatabaseManager`, which creates
/// `store-<id>.sqlite` files under it lazily with no absoluteness
/// check of its own. A relative parent — a bare `kasir.db` whose
/// parent is `""`, `./kasir.db`, or the old `"."` fallback for a
/// parentless path — would load plugins and create/read those store
/// databases relative to whatever directory the process was
/// launched from: a planted plugin there would run, a planted
/// `store-<id>.sqlite` would be opened as that store's data, and a
/// different launch directory would silently split the store across
/// two files. The database path is built from the app data dir, so
/// a non-absolute parent means resolution already went wrong;
/// refusing to boot beats guessing a directory. Checked before
/// anything is created or opened, so the global database itself is
/// never opened relative to the launch directory either. Desktop
/// twin: `store_db_dir` (37a67b956); the hardware-profile twin
/// (`hardware_profile_base_dir`) fails closed to no profile instead,
/// because a missing printer profile must not brick the till.
fn data_dir(db_path: &std::path::Path) -> Result<PathBuf, AppError> {
    match db_path.parent() {
        Some(parent) if parent.is_absolute() => Ok(parent.to_path_buf()),
        _ => Err(AppError::Internal(format!(
            "database path {db_path:?} has no absolute directory; \
             refusing to load plugins or place store databases \
             relative to the launch directory"
        ))),
    }
}

/// Decide a session lookup under the write lock (the slow path of
/// [`AppState::resolve_session`]).
///
/// Three outcomes, re-checked against the map as it is NOW, not as the
/// read-lock fast path saw it: a live entry is returned (another thread
/// may have refreshed/replaced the token between the two locks), an
/// expired entry is removed and rejected, and a missing entry is
/// rejected. Extracted so the refresh race is testable deterministically.
/// Desktop twin: `resolve_session_locked` in desktop `state.rs`.
fn resolve_session_locked(
    store: &mut HashMap<String, SessionContext>,
    token: &str,
) -> Result<SessionContext, AppError> {
    match store.get(token) {
        Some(ctx) if !ctx.is_expired() => Ok(ctx.clone()),
        Some(_) => {
            store.remove(token);
            // On Android this reaches logcat, which is a broader audience
            // than a desktop console: any adb shell or a bug-report dump
            // picks it up.
            tracing::info!(token = %mask_token(token), "session expired — removed from store");
            Err(AppError::InvalidSession)
        }
        None => Err(AppError::InvalidSession),
    }
}

impl AppState {
    /// Open the DB at `<app_data_dir>/kasir.db`, run migrations, and
    /// create the empty driver registry.
    pub fn new(app: &AppHandle) -> Result<Self, AppError> {
        let db_path = resolve_db_path(app)?;
        // Refuse a non-absolute data dir before anything is opened:
        // it feeds plugin load and the store-database manager below.
        let data_dir = data_dir(&db_path)?;
        let conn = open_store_db(&db_path)?;
        // Read settings-backed fields before `conn` moves into the mutex.
        let session_ttl_seconds = read_session_ttl_seconds(&conn);
        let terminal_id = Arc::new(Mutex::new(read_terminal_id(&conn)));

        // Load plugins from <data_dir>/plugins/; a failed load is a
        // degraded manager (validation fails closed), never None.
        let plugins = Mutex::new(Some(PluginManager::load_or_degraded(
            &data_dir.join("plugins"),
        )));
        let db_manager = StoreDatabaseManager::new(data_dir, kasirmu_core::migrations::ALL);
        let registry = Arc::new(DriverRegistry::default());

        tracing::info!(?db_path, "AppState initialised");

        Ok(Self {
            db: Arc::new(Mutex::new(conn)),
            registry,
            app: Some(app.clone()),
            db_path,
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            session_store: Arc::new(RwLock::new(HashMap::new())),
            session_ttl_seconds,
            terminal_id,
            cache: create_cache("", 300),
            plugins,
            topology_apply_lock: Mutex::new(()),
            db_manager,
            picker_ticket_secret: new_picker_ticket_secret(),
            sync_daemon: Self::new_sync_daemon(),
        })
    }

    /// The tablet's daemon configuration, shared by the production
    /// and test constructors so a test state can never drift into a
    /// pull-enabled daemon the shell does not run.
    fn new_sync_daemon() -> SyncDaemon {
        SyncDaemon::new().with_pull_enabled(false)
    }

    /// Resolve an opaque session token to its [`SessionContext`].
    ///
    /// ADR #4 / ADR #7: Commands call this to look up the caller's
    /// resolved scope. Returns `AppError::InvalidSession` if the
    /// token is unknown OR if the session has expired (TTL check).
    ///
    /// Expired sessions are atomically removed during resolution.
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

    /// Resolve a session token and return its context and store-scoped database.
    ///
    /// ADR #7: The session determines the store; callers never supply a
    /// store identifier directly for scoped commands.
    pub fn resolve_scope(
        &self,
        token: &str,
    ) -> Result<(SessionContext, std::sync::Arc<std::sync::Mutex<Connection>>), AppError> {
        let session = self.resolve_session(token)?;
        let conn = self
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
        Ok((session, conn))
    }

    /// Resolve a session token and return only its store-scoped database.
    pub fn resolve_store(
        &self,
        token: &str,
    ) -> Result<std::sync::Arc<std::sync::Mutex<Connection>>, AppError> {
        self.resolve_scope(token).map(|(_, conn)| conn)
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

    /// Remove a single session token from the store (SaaS-3 L194 org switch).
    ///
    /// Returns true if the token was present and removed. switch_organization
    /// uses this to invalidate the current token BEFORE minting the new session,
    /// so the old token is dead before any new session exists. This is the
    /// load-bearing half of the invalidate-then-mint ordering; it is distinct
    /// from invalidate_user_sessions_except, which sweeps every token for a
    /// user.
    pub fn invalidate_session(&self, token: &str) -> bool {
        let mut store = self.session_store_write_for_removal();
        store.remove(token).is_some()
    }

    /// Remove all expired sessions from the store in a single sweep.
    /// Called periodically by the background session-cleanup daemon.
    pub fn prune_expired_sessions(&self) -> usize {
        let mut store = self.session_store_write_for_removal();
        let before = store.len();
        store.retain(|_, ctx| !ctx.is_expired());
        let pruned = before - store.len();
        if pruned > 0 {
            tracing::info!(
                "pruned {pruned} expired session(s), {remaining} remain",
                remaining = store.len()
            );
        }
        pruned
    }
}

/// Open (creating if needed) the store database at `db_path`, run
/// migrations and the boot reconciles, and return the live connection.
///
/// Split out of `AppState::new` so the whole boot sequence is testable
/// without an `AppHandle`: `new` only resolves the path, calls this, and
/// assembles the struct. Fail-closed where the original was: an
/// unwritable file, a failed migration, or foreign-tenant rows refuse
/// boot; the bootstrap-subscription and popularity repairs stay
/// non-fatal (a locked or unsorted terminal, not a broken one).
fn open_store_db(db_path: &std::path::Path) -> Result<Connection, AppError> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::Internal(format!("creating db dir {parent:?}: {e}")))?;
    }

    let mut conn = Connection::open(db_path)
        .map_err(|e| AppError::Internal(format!("opening {db_path:?}: {e}")))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| AppError::Internal(format!("enabling foreign_keys: {e}")))?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| AppError::Internal(format!("enabling WAL: {e}")))?;
    // 4GB Android memory budget: bound page cache to 16MB (-16384 KiB) and auto-checkpoint WAL every 1,000 pages (~4MB)
    conn.pragma_update(None, "cache_size", "-16384")
        .map_err(|e| AppError::Internal(format!("setting cache_size: {e}")))?;
    conn.pragma_update(None, "wal_autocheckpoint", "1000")
        .map_err(|e| AppError::Internal(format!("setting wal_autocheckpoint: {e}")))?;

    // ── Lock tolerance, then a writability gate ──────────────────
    // A tablet shares this file with the bridge, the sync daemon and any second
    // process a dev machine left running, so waiting is the correct default —
    // SQLite's own default is to fail the write instead. The desktop shell has
    // carried the same 5s since the 2026-09-28 concurrent-launch repair.
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| AppError::Internal(format!("setting busy_timeout: {e}")))?;

    // Then prove the store is writable NOW, so a held lock or a denied permission is
    // reported as itself instead of surfacing much later as "attempt to write a
    // readonly database" from whichever statement happens to write first.
    // `BEGIN IMMEDIATE` takes the write lock; `ROLLBACK` releases it without
    // touching a row.
    conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
        .map_err(|e| {
            AppError::Internal(format!(
                "the store database at {db_path:?} is not writable by this process ({e}). \
                 Either another kasir.mu process is already running (or a stale one still \
                 holds the file), or this process lacks write permission on the file and \
                 its directory."
            ))
        })?;

    // Repair owner-only permissions on the db, its -wal/-shm/-journal
    // sidecars, and the data dir, every boot — the desktop shell's
    // `open_store_connection` does the same. The tablet previously
    // hardened only the dir, and only when it already existed before
    // `create_dir_all`, so `kasir.db` itself (plaintext: SQLCipher is
    // retired) sat at umask defaults for the life of the install and a
    // first boot left even the dir loose until the second. Warn-only,
    // like desktop: a permission repair failure must not brick a till
    // whose database just proved writable.
    if let Err(e) = platform_core::file_hardening::harden_db_family(db_path) {
        tracing::warn!(path = %db_path.display(), error = %e, "could not harden db permissions");
    }

    migrations::run(&mut conn)
        .map_err(|e| AppError::Internal(format!("running migrations: {e}")))?;

    // ── Bootstrap-subscription reconcile (ADR #56 §2.6 option C) ──
    // §2.6 removed the schema's BOOTSTRAP_FREE seed and assigned that row to
    // `provision_device`'s transaction, which never wrote it. A `local`
    // terminal therefore reaches the capabilities read with no entitlement
    // row, that read fails closed, and the home screen renders every tool
    // locked behind "Subscription inactive". Restore the row once, here, for
    // installs provisioned before that write existed.
    //
    // Non-fatal on purpose: a failed repair leaves the terminal exactly as it
    // was — a locked terminal, not a broken one — and refusing to boot over a
    // repair step is the worse failure.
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
    // is missing the 'default' key expected by client quota readers, copy it --
    // minus the legacy cleartext api_key, which lives sealed in settings only.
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
             SELECT 'default', tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, ''
             FROM tenant_subscription
             ORDER BY updated_at DESC
             LIMIT 1",
            [],
        )
            && written > 0 {
                tracing::info!("reconciled 'default' tenant_subscription from existing tenant row");
            }

    // ── Tenant-integrity gate (fail loud) ────────────────────────
    // Tablet store DBs are scoped by construction to the `default`
    // tenant. A foreign-tenant row here means a sync/restore mishap
    // planted another store's data into this file; refuse to boot so
    // the operator reconciles it instead of silently mixing tenants.
    // Two indexed COUNTs (`idx_products_tenant` / `idx_users_tenant`)
    // — cheap enough to run at every startup.
    kasirmu_core::db::Store::new(&conn)
        .check_tenant_integrity()
        .map_err(|e| AppError::Internal(format!("tenant integrity check: {e}")))?;

    // ── Popularity full pass (ADR #37) ────────────────────────────
    // Materialize popularity scores right after migrations so product
    // lookups rank recently-managed items from the first launch (sales
    // come from sale_lines, edit events were seeded by migration 134,
    // search events accumulate from launch). Local-only analytics — a
    // failure must not block startup.
    if let Err(e) = kasirmu_core::db::Store::new(&conn).recompute_all_popularity() {
        tracing::warn!(
            error = %e,
            "popularity full pass failed; product popularity sort falls back"
        );
    }
    Ok(conn)
}

/// Session TTL from the `session.ttl_seconds` setting; default 24h when
/// missing, unparseable, or non-positive. No value disables session
/// expiry: a 0/negative (typo, bad sync payload, leftover dev-mode row)
/// falls back to the 24h default instead of silently making every
/// session immortal. An absurd positive value is clamped to 366
/// days, the desktop ceiling: the mint sites stamp `now + ttl`, and an
/// unbounded setting near `i64::MAX` overflows that addition (panic in
/// debug, wrap to a born-expired session in release). Clamping fails
/// closed: sooner than the absurd value asked for, never later.
/// Surrounding whitespace is trimmed before parsing, as on desktop:
/// the key is not typed, so the generic settings door (and sync
/// replication of it) can store an operator paste verbatim, and a
/// padded short TTL falling back to 24h would extend sessions past
/// what the operator asked for.
fn read_session_ttl_seconds(conn: &Connection) -> i64 {
    kasirmu_core::Settings::get(conn, "session.ttl_seconds")
        .ok()
        .flatten()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|ttl| *ttl > 0)
        .unwrap_or(86400)
        .min(366 * 86_400)
}

/// The one terminal-identity classifier: surrounding whitespace is
/// paste/legacy noise, a blank identity is an absent one (unpaired),
/// never a device id peers can share, and a control-carrying value is
/// garbled material refused outright — the same strict judgement the
/// health and stock doors apply, so boot seeding cannot present LAN
/// peers or table leases an identity those doors refuse (one tablet,
/// two bindings). Boot seeding (`read_terminal_id`) and the LAN daemon
/// both go through here, because the cached field is not only seeded
/// at boot — the health flow can adopt a legacy provisioning row into
/// the cache verbatim after boot, so a consumer that trusts the cache
/// verbatim can present a blank/padded/garbled identity that the next
/// boot would read back trimmed or absent.
pub(crate) fn normalize_terminal_id(id: Option<String>) -> Option<String> {
    foundation::identity::trimmed_identity_strict_control(id)
}

/// The persisted terminal identity (`device.terminal_id`, written by the
/// provisioning/health flow), or `None` when this tablet has not been
/// provisioned yet. Blank is `None`: an empty identity is worse than an
/// absent one, because consumers key replication and LAN presence on it.
///
/// `AppState::new` seeds the `terminal_id` field from here. Nothing else
/// on the tablet ever wrote that field, so it was `None` for the life of
/// every install despite its doc promising "set once at startup" —
/// products and the LAN client read an absent identity forever.
fn read_terminal_id(conn: &Connection) -> Option<String> {
    normalize_terminal_id(
        kasirmu_core::Settings::get(conn, "device.terminal_id")
            .ok()
            .flatten(),
    )
}

/// Per-process picker-ticket HMAC secret: 16 bytes (122 bits) from a
/// v4 UUID, minted fresh each boot and never persisted, so a restart
/// invalidates outstanding tickets.
fn new_picker_ticket_secret() -> Vec<u8> {
    uuid::Uuid::new_v4().as_bytes().to_vec()
}

/// Resolve the live database path, running the one-time data-dir migration.
///
/// `pub(crate)` because the setup closure calls this BEFORE `AppState::new` to
/// check for a pending restore request; `AppState::new` itself resolves the same
/// path through here, so both agree on one location. Mirrors the desktop shell's
/// promotion (`apps/desktop-tauri/src/state.rs`, C8 slice S4a).
pub(crate) fn resolve_db_path(app: &AppHandle) -> Result<PathBuf, AppError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Internal(format!("resolving app data dir: {e}")))?;
    resolve_db_path_in(&dir)
}

/// Decide the base directory the hardware-profile file fallback may
/// read from: the database's own directory, and only when that is
/// absolute. `None` means register no profile.
///
/// Lives here, not in `app_setup`, because `app_setup` is
/// `#[cfg(not(test))]` on mobile — a decision kept there is one no
/// test can reach (same extraction as `sync_origin`/`lan_identity`).
/// `load_profile` falls back to
/// `<base_dir>/terminal_profiles/<terminal_id>.json` when the database
/// has no row, and a profile names the printer receipts are sent to.
/// A relative base — a bare `kasir.db` whose parent is `""`, a
/// `./kasir.db`, or a `"."` fallback for a parentless path — would
/// read that file relative to whatever directory the process was
/// launched from, so a planted profile there could redirect
/// receipts. The database path is built from the app data dir, so a
/// non-absolute parent means resolution already went wrong; failing
/// closed (no profile, card terminals still register from the
/// database) beats guessing a directory. Desktop twin: d3e7b46fc.
pub(crate) fn hardware_profile_base_dir(db_path: &std::path::Path) -> Option<std::path::PathBuf> {
    match db_path.parent() {
        Some(parent) if parent.is_absolute() => Some(parent.to_path_buf()),
        _ => None,
    }
}

/// Decide which terminal identity the hardware-profile lookup keys by.
/// `None` from this fn means register no profile at all.
///
/// Lives here beside `hardware_profile_base_dir`, not in `app_setup`,
/// because `app_setup` is `#[cfg(not(test))]` on mobile — a decision
/// kept there is one no test can reach. Desktop twin: f8a00dfc5.
///
/// No bound terminal (`None` in) is the normal single-terminal
/// install, and it keys by the literal `"unknown"`: that is the
/// identity the bridge hardware doors save and read under for an
/// unregistered terminal, so the profile the operator configured is
/// the one bootstrap registers. Inventing a unique id here, or
/// refusing, would orphan that profile and leave the printer
/// unregistered; the `"unknown"` row/file lives in this install's own
/// database and app-data directory, so it is not shared with other
/// terminals.
///
/// A present id is used verbatim — padding included, matching the
/// spelling the settings doors keyed by — unless it names nothing or
/// is garbled (blank or control-carrying, per the foundation identity
/// seam's whitespace-allowing classifier) or is path-shaped:
/// `load_profile` interpolates the id into
/// `terminal_profiles/<id>.json` unsanitised, so a separator would
/// escape the profile directory. Those refuse rather than fall back
/// to `"unknown"`, which would register the unregistered profile's
/// printer on a terminal claiming an identity of its own. Minted
/// terminal ids are UUIDs, so a refused shape means a corrupt or
/// replicated row, never a legitimate registration.
pub(crate) fn hardware_profile_terminal_id(terminal_id: Option<String>) -> Option<String> {
    let Some(terminal_id) = terminal_id else {
        return Some("unknown".to_string());
    };
    if foundation::identity::classify_identity_allowing_whitespace(&terminal_id).is_err()
        || terminal_id.contains(['/', '\\'])
    {
        return None;
    }
    Some(terminal_id)
}

/// The path-resolution body, split from the `AppHandle` lookup so the
/// legacy migration and dir hardening are testable against scratch dirs.
fn resolve_db_path_in(dir: &std::path::Path) -> Result<PathBuf, AppError> {
    // Refuse a non-absolute app data dir before any side effect: the
    // migration below copies and secure-deletes, hardening chmods, and
    // the returned path feeds pending-restore consumption before
    // AppState::new -- all of which would otherwise act relative to
    // the launch CWD (empty dir yields a bare kasir.db there). The
    // data_dir guard in AppState::new runs after those, too late.
    // Mirrors resolve_media_cache_dir / resolve_updater_cache_dir.
    if !dir.is_absolute() {
        return Err(AppError::Internal(format!(
            "resolving app data dir: not absolute: {}",
            dir.display()
        )));
    }
    // The canonical database path itself must be a regular file when
    // anything sits there. A directory answered Ok and deferred the
    // failure to the database open, a FIFO would wedge that open
    // outright, and a broken symlink reads as absent to exists(), so
    // the legacy migration below copied through the link and created
    // its target outside the hardened data directory. Metadata
    // follows symlinks, so a link to a regular database stays
    // legitimate; a missing path is the fresh install. Desktop twin:
    // 8cfbf010d.
    let new_db = dir.join("kasir.db");
    if std::fs::symlink_metadata(&new_db).is_ok()
        && !std::fs::metadata(&new_db).is_ok_and(|meta| meta.is_file())
    {
        return Err(AppError::Internal(format!(
            "canonical database path {new_db:?} exists and is not a regular file; refusing to open or migrate onto it"
        )));
    }
    // ── Data-dir migration ─────────────────────────────────────────────
    // Before the bundle identifier change (com.ozpos.tablet → mu.kasir.mobile),
    // the DB lived at <base>/com.ozpos.tablet/oz-pos.db. After the change,
    // app_data_dir() returns the new path. Migrate the old DB so existing
    // installs keep their data; the copy is verified, hardened, and the
    // legacy plaintext copy secure-deleted (it used to survive forever
    // as a second unprotected copy of the whole database).
    if let Some(base) = dir.parent() {
        let old_db = base.join("com.ozpos.tablet").join("oz-pos.db");
        platform_core::file_hardening::migrate_legacy_db(&old_db, &new_db).map_err(|e| {
            AppError::Internal(format!("migrating db from {old_db:?} to {new_db:?}: {e}"))
        })?;
    }
    // Owner-only data dir, repaired every boot.
    if dir.exists()
        && let Err(e) = platform_core::file_hardening::harden_dir(dir)
    {
        tracing::warn!(path = %dir.display(), error = %e, "could not harden app data dir");
    }

    Ok(dir.join("kasir.db"))
}

// ---------------------------------------------------------------------------
// ADR #49 Slice 0 — the ctx seam.
//
// `bridge_ctx` is the single borrow point between the tablet shell's
// `AppState` and the tauri-free `kasirmu-bridge` crate: a shim builds one per
// call, runs the extracted command body, and maps `BridgeError` back to
// `AppError` at `commands/authz.rs` so the wire shape is untouched. The
// error seam already existed; this is the half that was missing.
// ---------------------------------------------------------------------------
/// Decide which media cache directory `bridge_ctx` may inject.
/// `None` means no media root: bridge product-image/avatar doors then
/// refuse instead of reading, writing and evicting files under a
/// directory relative to the launch CWD. Split from the `AppHandle`
/// lookup so the refusal paths are testable without mocking Tauri;
/// mirrors `resolve_image_download_cache_dir` (setup_lan image cycle).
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

impl AppState {
    /// Borrow a headless bridge context for command shims. Cheap: refs +
    /// one `PathBuf` clone + one secret clone. Locks nothing (never
    /// `blocking_lock` — it is called from inside async shims).
    ///
    /// Ten legs are real tablet services (`db`, `db_manager`, `sessions`
    /// ← `session_store`, `session_ttl_seconds`, `kernel`, `terminal_id`,
    /// `registry`, `scanner_cancel`, `picker_ticket_secret`, `plugins`)
    /// and two are derived from `app` (`media_cache_dir`, `emitter`). Two
    /// are tablet-private **placeholders with documented meaning** — a
    /// later slice must read them as "this shell does not have it", never
    /// as "wired, therefore working":
    ///
    /// - `cache`: the tablet runs **uncached** (`NoopCache`; see
    ///   `AppState::cache`),
    /// - `plugins`: loaded at startup like desktop (a broken set is a
    ///   degraded manager, never `None`); `None` appears only in test
    ///   constructors (see `AppState::plugins`),
    /// - `topology_apply_lock`: never contended, because this shell has no
    ///   topology surface; see `AppState::topology_apply_lock` for the
    ///   condition that turns it into a real guarantee.
    ///
    /// `emitter` is never `None` while `app` holds a handle — a live shell
    /// that swallowed its own UI events would be a silent-loss bug, not a
    /// headless default. It is `None` only where `app` is `None`
    /// (`for_test*`), matching the bridge's documented headless no-op.
    #[allow(dead_code)] // consumed by the Slice 1+ shims (audit.rs, sync.rs)
    pub(crate) fn bridge_ctx(&self) -> kasirmu_bridge::ctx::BridgeCtx<'_> {
        // The media root is a shell concern: `AppHandle`/`Manager` never
        // enter kasirmu-bridge, so `app_cache_dir()` is resolved here and
        // injected as a plain PathBuf. `None` when this shell holds no
        // handle; a failed or non-absolute resolution degrades the same
        // way (see `resolve_media_cache_dir`).
        let media_cache_dir =
            resolve_media_cache_dir(self.app.as_ref().map(|app| app.path().app_cache_dir()));

        kasirmu_bridge::ctx::BridgeCtx {
            db: &self.db,
            db_manager: &self.db_manager,
            sessions: &self.session_store,
            session_ttl_seconds: self.session_ttl_seconds,
            cache: &self.cache,
            kernel: &self.kernel,
            terminal_id: &self.terminal_id,
            media_cache_dir,
            picker_ticket_secret: self.picker_ticket_secret.clone(),
            registry: &self.registry,
            plugins: &self.plugins,
            emitter: self
                .app
                .as_ref()
                .map(|app| crate::commands::authz::event_sink(app)),
            scanner_cancel: &self.scanner_cancel,
            topology_apply_lock: &self.topology_apply_lock,
            debug_upgrade: false,
            // The tablet background sync daemon (setup_daemons.rs) drains
            // the GLOBAL queue on its canonical tick / wakeup nudge, so scoped
            // settings writes offer their replication items there (tenant
            // = the session's store id), like the desktop shell.
            settings_enqueue: kasirmu_bridge::ctx::SettingsEnqueueTarget::GlobalQueue,
            sync_conflict_credentials: kasirmu_bridge::ctx::SyncConflictCredentials::ScopedStore,
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        tracing::info!("stopping kernel modules");
        // Retry the lock for up to 500ms before giving up. This addresses
        // a Windows window-lifecycle bottleneck where `try_lock()` would
        // silently skip `stop_all()` if a Tauri command was mid-execution.
        // A single `try_lock()` is too aggressive during shutdown because
        // commands may still be draining. But `blocking_lock()` risks a
        // deadlock if a command holding the lock is waiting for the runtime
        // to shut down (circular dependency). The bounded retry loop
        // gives commands time to finish while guaranteeing the Drop
        // doesn't hang indefinitely.
        const DROP_LOCK_RETRIES: usize = 50;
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
                "kernel lock contended after 500ms, skipping stop_all — \
                 modules may not have been stopped cleanly"
            );
        }
    }
}

#[cfg(test)]
impl AppState {
    /// Construct an `AppState` suitable for unit tests.
    /// Creates a lightweight Tauri app handle via `tauri::test::mock_builder`.
    pub fn for_test() -> Self {
        Self::for_test_with_conn(Connection::open_in_memory().unwrap())
    }

    /// Construct an `AppState` with a pre-configured connection (migrations
    /// already run). Used by integration tests that need a seeded database.
    ///
    /// The store directory is PER-INSTANCE: store DBs are real files and
    /// therefore survive between runs, and a test that writes users into a
    /// store db (session-user replication) must not inherit identities from
    /// an earlier run.
    pub fn for_test_with_conn(conn: Connection) -> Self {
        Self {
            db: Arc::new(Mutex::new(conn)),
            registry: Arc::new(DriverRegistry::default()),
            app: None,
            db_path: ":memory:".into(),
            scanner_cancel: Mutex::new(None),
            kernel: Mutex::new(Kernel::new()),
            session_store: Arc::new(RwLock::new(HashMap::new())),
            session_ttl_seconds: 86400,
            terminal_id: Arc::new(Mutex::new(None)),
            cache: create_cache("", 300),
            plugins: Mutex::new(None),
            topology_apply_lock: Mutex::new(()),
            db_manager: StoreDatabaseManager::new(
                test_scratch_store_dir(),
                kasirmu_core::migrations::ALL,
            ),
            picker_ticket_secret: b"test-picker-ticket-secret".to_vec(),
            sync_daemon: Self::new_sync_daemon(),
        }
    }

    /// Construct a test state with an isolated store database directory.
    ///
    /// Injecting the manager lets scope tests prove that a session cannot
    /// observe another store's database file.
    pub fn for_test_with_db_manager(db_manager: StoreDatabaseManager) -> Self {
        let mut state = Self::for_test();
        state.db_manager = db_manager;
        state
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

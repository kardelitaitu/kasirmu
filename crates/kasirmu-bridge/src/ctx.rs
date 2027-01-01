//! `BridgeCtx` — the tauri-free command middleware context.
//!
//! The bridge crate owns no state: a [`BridgeCtx`] is a per-call bundle of
//! references into the shell's `AppState`, built by the shim's `bridge_ctx()`
//! accessor and dropped when the command returns. Borrowing (rather than
//! holding `Arc`s) means a shell that re-assigns `db_manager` or
//! `session_store` is seen immediately by the next call, and nothing here can
//! outlive the state it points at. No tauri, gtk or webkit type appears in this
//! module.
//!
//! Session/scope resolution ([`BridgeCtx::resolve_session`](crate::ctx::BridgeCtx::resolve_session),
//! [`BridgeCtx::resolve_scope`](crate::ctx::BridgeCtx::resolve_scope), [`BridgeCtx::resolve_store`](crate::ctx::BridgeCtx::resolve_store)) and the authz
//! helpers are verbatim ports of the `AppState` / `commands/authz.rs`
//! behaviour: multi-KDS `restaurant_pos_id` binding, expired-token removal,
//! and fail-closed scope denial.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex as StdMutex;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;

use kasirmu_core::cache::Cache;
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::session::SessionContext;
use kasirmu_hal::DriverRegistry;
use kasirmu_plugin::PluginManager;
use kasirmu_security::mask::mask_token;
use platform_core::StoreDatabaseManager;
use platform_kernel::Kernel;
use rusqlite::{Connection, OptionalExtension};
use tokio::sync::{Mutex, MutexGuard, oneshot};

use crate::error::BridgeError;

#[cfg(test)]
#[path = "gate_error_mapping_tests.rs"]
mod gate_error_mapping_tests;

#[cfg(test)]
#[path = "session_revalidation_tests.rs"]
mod session_revalidation_tests;

#[cfg(test)]
#[path = "ctx_refusal_matrix_tests.rs"]
mod ctx_refusal_matrix_tests;

/// The bridge's tauri-free stand-in for `tauri::Emitter`.
///
/// Wave D commands (kds, hardware, pos) broadcast UI events, but no tauri
/// type may enter this crate: the shell implements this object-safe trait over
/// its `AppHandle` (`commands/authz.rs::TauriEventSink`) and injects it as
/// [`BridgeCtx::emitter`](crate::ctx::BridgeCtx::emitter). A recording mock serves headless tests, and `None`
/// — the headless default — makes every emit a silent no-op, exactly matching
/// the shell's `if let Some(app) = state.app.as_ref()` pattern: a lost UI
/// event is never a command failure.
pub trait EventSink: Send + Sync {
    /// Broadcast `event` to the frontend with `payload`.
    fn emit(&self, event: &'static str, payload: serde_json::Value);

    /// Broadcast a UI-facing event.
    ///
    /// The desktop sink only ever serves the UI, so the default forwards to
    /// [`EventSink::emit`]; a sink with a second destination overrides this.
    fn emit_ui(&self, event: &'static str, payload: serde_json::Value) {
        self.emit(event, payload);
    }
}

/// Which offline queue a scoped settings write offers its
/// `settings.update` replication item to — a per-client policy, like
/// `debug_upgrade`, not a behaviour to collapse.
///
/// Both shells' background sync daemons drain the GLOBAL queue, so
/// both enqueue there under the session's store id as tenant (the
/// tablet daemon in `setup_daemons.rs` ticks every 30s and on wakeup
/// nudge, reading `state.db`). The tablet previously enqueued on the
/// store connection under a staged `"default"` tenant for its manual
/// sync cycle; that stranded items whenever only the daemon ran, so
/// the tablet ctx now passes `GlobalQueue` too, pinned by the tablet
/// suite's global-queue test. `StoreQueue` remains for a shell whose
/// only drain is the manual store-queue cycle. One bridge body, two
/// queue policies, chosen by the shell that builds the context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsEnqueueTarget {
    /// Global connection, tenant = the session's store id (both shells).
    GlobalQueue,
    /// Session store connection, tenant = `"default"` (no shell today).
    StoreQueue,
}

/// Which database the sync-conflict commands read the server URL and
/// API key from — a per-client policy, like `debug_upgrade`, not a
/// behaviour to collapse.
///
/// The desktop shell has always read the GLOBAL connection; the tablet
/// port deliberately read the session's scoped store so a tablet
/// operator never reaches another tenant's cloud even if the global
/// db is dirty. Both shapes are preserved exactly; choosing one for
/// both shells is a ruling, not a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncConflictCredentials {
    /// Global connection (desktop).
    GlobalDb,
    /// Session store connection (tablet).
    ScopedStore,
}

/// Everything a headless command body needs, borrowed from `AppState`.
pub struct BridgeCtx<'a> {
    /// Global identity DB (single connection, tokio Mutex).
    pub db: &'a Arc<Mutex<Connection>>,
    /// Per-store SQLite file manager (borrowed so re-assignment is seen).
    pub db_manager: &'a StoreDatabaseManager,
    /// Token -> SessionContext map (shared with AppState; tests mutate it after construction).
    pub sessions: &'a Arc<RwLock<HashMap<String, SessionContext>>>, // skipcq -- RwLock<HashMap> deliberate: borrowed session store; mint prunes (retain) and LRU-evicts by whole-map scan under one write lock, resolve double-checks expiry under the same lock
    /// Session TTL seconds (copied: immutable i64 field).
    pub session_ttl_seconds: i64,
    /// Cache layer for `Store::with_cache`.
    pub cache: &'a Arc<dyn Cache>,
    /// Kernel, for domain-event publishing on the event bus.
    pub kernel: &'a Mutex<Kernel>,
    /// Current terminal identity, if registered.
    pub terminal_id: &'a Arc<Mutex<Option<String>>>,
    /// Resolved `app_cache_dir` (None in headless/tests without an AppHandle).
    pub media_cache_dir: Option<PathBuf>,
    /// HMAC key for picker tickets (copied: minted per boot, tests seed their own).
    pub picker_ticket_secret: Vec<u8>,
    /// HAL driver registry: printers, scanners, drawers, displays, EDC, scales.
    pub registry: &'a DriverRegistry,
    /// Optional plugin manager for custom Lua business rules (`None` when no
    /// `plugins/` directory exists or loading failed).
    pub plugins: &'a Mutex<Option<PluginManager>>,
    /// UI event sink built from the shell's `AppHandle` (`None` headless).
    pub emitter: Option<Arc<dyn EventSink>>,
    /// Cancel token of the barcode-scanner poll loop: the shell keeps the
    /// `oneshot::Sender` while a loop is running; dropping or signalling it
    /// stops the loop gracefully.
    pub scanner_cancel: &'a Mutex<Option<oneshot::Sender<()>>>,
    /// Serializes topology Applies within this process: mirrors
    /// `AppState::topology_apply_lock` and guards the cross-database topology
    /// diff, which spans the global and store databases and cannot compare
    /// revisions or recover partial work concurrently.
    pub topology_apply_lock: &'a Mutex<()>,
    /// Per-client security-event tier policy: desktop passes `true` (dev
    /// Free->Premium promotion records in debug builds), tablet passes
    /// `false` so it never mirrors the desktop divergence. Threaded to
    /// `Store::record_security_event` unchanged; see
    /// `auth::record_security_event`.
    pub debug_upgrade: bool,
    /// Per-client settings-replication queue policy; see
    /// [`SettingsEnqueueTarget`]. Both shells pass `GlobalQueue`.
    pub settings_enqueue: SettingsEnqueueTarget,
    /// Per-client sync-conflict credential source; see
    /// [`SyncConflictCredentials`]. Desktop passes `GlobalDb`, tablet
    /// passes `ScopedStore`.
    pub sync_conflict_credentials: SyncConflictCredentials,
}

impl BridgeCtx<'_> {
    /// Expiry instant for a session minted/refreshed at `now_ts`
    /// under the configured TTL (always bounded; see
    /// `foundation::constants::effective_session_ttl_seconds`).
    #[must_use]
    pub fn session_expiry_from(&self, now_ts: i64) -> i64 {
        foundation::constants::session_expiry_from(self.session_ttl_seconds, now_ts)
    }
}

/// Map a gate denial to the client's `permissionDenied` wire shape.
///
/// `Store::require_permission_scoped` returns `CoreError::PermissionDenied`
/// for every fail-closed case; anything else (DB errors) becomes a `Core`
/// error as usual. Mirrors `commands/authz.rs::map_gate_error`; the one
/// bridge copy, shared `pub(crate)` by every module gate that needs it.
pub(crate) fn map_gate_error(e: kasirmu_core::CoreError) -> BridgeError {
    match e {
        kasirmu_core::CoreError::PermissionDenied(message) => {
            BridgeError::PermissionDenied(message)
        }
        other => BridgeError::from(other),
    }
}

/// Open a store connection by id, naming a failed open as the Internal
/// fault it is. The one bridge spelling of the `db_manager.open_store`
/// plus `opening store db: {e}` pair every scoped door used to
/// inline or copy locally. Doors that open or lock twice (a quota
/// re-open, a second-phase lock) fault through this same spelling, so
/// the race-only second arm is the body the first arm's pins fault.
pub(crate) fn open_store_conn(
    ctx: &BridgeCtx<'_>,
    store_id: &str,
) -> Result<Arc<StdMutex<Connection>>, BridgeError> {
    ctx.db_manager
        .open_store(store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))
}

/// Lock an opened store connection, naming a poisoned lock as the
/// Internal fault it is — the lock twin of [`open_store_conn`].
pub(crate) fn lock_store_db(
    conn: &StdMutex<Connection>,
) -> Result<std::sync::MutexGuard<'_, Connection>, BridgeError> {
    conn.lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))
}

/// How long a token may keep resolving before the identity DB is re-read.
///
/// [`BridgeCtx::resolve_session`](crate::ctx::BridgeCtx::resolve_session) runs on every scoped command, so a read there
/// would put a query on the hottest path in the process. Instead the account
/// behind a token is re-read at most once per window: a member trashed or
/// deactivated by ANOTHER host sharing the identity DB stops resolving after at
/// most this long, and the process pays one extra indexed SELECT per window per
/// token.
///
/// The window IS the revocation lag. 30s is short enough that a dismissed
/// member is out well inside a break, and long enough that a till under load
/// does not re-read per command. The single-instance desktop never notices: its
/// own `delete_staff_scoped` evicts the shared in-process session map at once.
const ACCOUNT_REVALIDATION_WINDOW: Duration = Duration::from_secs(30);

/// `(identity DB, token) -> (user_id, when the account was last re-read)`.
///
/// A module-level side map rather than a `BridgeCtx` field: the context is
/// rebuilt per call, so state hung off it would be forgotten between calls, and
/// a new field would change the struct both shells construct. Keyed by the
/// identity DB's `Arc` identity so the same token string used against a
/// DIFFERENT identity DB never inherits another database's window.
type AccountRevalidation =
    HashMap<(usize, String), (String, Instant, std::sync::Weak<Mutex<Connection>>)>;

/// The revalidation side map behind [`ACCOUNT_REVALIDATION_WINDOW`].
static ACCOUNT_REVALIDATION: LazyLock<StdMutex<AccountRevalidation>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

/// Lock a mutex, recovering its value if a previous holder panicked.
///
/// The revalidation cache is a revocation backstop: a poisoned lock
/// must not wedge every later resolve (or turn into a mass logout),
/// so all three cache sites recover through this one door instead
/// of each spelling the recovery inline.
fn lock_poison_recovering<T>(mutex: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Exact computed boolean (EXISTS/expression) from a SQLite row:
/// rusqlite's bool conversion is `i != 0`, so route the integer
/// through the exact seam (Boolean B slice 5). A refusal rides the
/// rusqlite error channel, preserving each caller's existing
/// fail-open/fail-closed posture.
pub(crate) fn exact_bool_row(
    field: &'static str,
    row: &rusqlite::Row<'_>,
    idx: usize,
) -> rusqlite::Result<bool> {
    foundation::boolean::exact(field, row.get(idx)?).map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(
            std::io::Error::new(std::io::ErrorKind::InvalidData, e).into(),
        )
    })
}

/// The session map's write door, with the poison fault named.
///
/// A poisoned map is an internal fault, never `InvalidSession`:
/// the UI must not read it as "log in again". The expired-session
/// eviction reaches this through [`BridgeCtx::resolve_session`]
/// only after a successful read, so the poison arm is a race no
/// fixture can schedule through the public door; naming the door
/// is what makes it directly testable.
fn write_sessions(
    sessions: &RwLock<HashMap<String, SessionContext>>,
) -> Result<std::sync::RwLockWriteGuard<'_, HashMap<String, SessionContext>>, BridgeError> {
    sessions
        .write()
        .map_err(|e| BridgeError::Internal(format!("session store lock poisoned: {e}")))
}

/// Remove a session best-effort, for revocation: a poisoned map is
/// logged and reported as not removed, never panicked on — the
/// revocation verdict (`InvalidSession`) stands either way, and a
/// later resolve retries the eviction.
fn revoke_session(sessions: &RwLock<HashMap<String, SessionContext>>, token: &str) -> bool {
    match write_sessions(sessions) {
        Ok(mut store) => store.remove(token).is_some(),
        Err(e) => {
            tracing::warn!("session store lock poisoned during revocation: {e}");
            false
        }
    }
}

/// Evict `token` iff it is still present and still expired under the
/// write lock, clearing its revalidation stamp with it.
///
/// The double-check is the point: between `resolve_session`'s read
/// and this write lock another thread may have removed the session
/// or refreshed it (a re-login under the same token), and neither
/// may be evicted by the stale expiry verdict — a refreshed session
/// stays live for its next resolve, and an already-gone one is not
/// an error. The caller still answers `InvalidSession` for THIS
/// resolve either way, because the token it read was expired. A
/// poisoned map faults as `Internal` through [`write_sessions`],
/// never as `InvalidSession`. Split out of `resolve_session`
/// because the refreshed/gone arms are a race no fixture can
/// schedule through the public door; naming the door makes the
/// double-check directly testable.
fn evict_expired_session(
    sessions: &RwLock<HashMap<String, SessionContext>>,
    db_identity: usize,
    token: &str,
) -> Result<(), BridgeError> {
    let mut store = write_sessions(sessions)?;
    if let Some(ctx) = store.get(token)
        && ctx.is_expired()
    {
        store.remove(token);
        lock_poison_recovering(&ACCOUNT_REVALIDATION).remove(&(db_identity, token.to_owned()));
        // Masked, not raw: this fires on ordinary use of a stale token,
        // and a session token is a bearer credential — anyone who reads
        // it off a console or a support capture can act as that session
        // without knowing the PIN.
        tracing::info!(token = %mask_token(token), "session expired — removed from store");
    }
    Ok(())
}

/// Log a failed event-bus publish, the only trace it leaves.
///
/// Publishing is fire-and-forget for a command, so the result is
/// consumed here: an `Err` is warned with its error, an `Ok` is
/// silent. The bus swallows handler faults and never returns
/// `Err` today, which left this warning with no drive; naming it
/// keeps the contract pinned if the bus ever does fail.
fn log_publish_result(result: foundation::contracts::ModuleResult) {
    if let Err(e) = result {
        tracing::warn!(error = %e, "event bus publish failed");
    }
}

/// The revalidation window in force.
///
/// Production reads [`ACCOUNT_REVALIDATION_WINDOW`]; a test may shrink it to
/// zero through the thread-local below, so the elapsed path is reachable
/// without sleeping a real 30 seconds.
fn revalidation_window() -> Duration {
    #[cfg(test)]
    if let Some(window) = TEST_REVALIDATION_WINDOW.with(std::cell::Cell::get) {
        return window;
    }
    ACCOUNT_REVALIDATION_WINDOW
}

#[cfg(test)]
thread_local! {
    /// Test-only override of [`ACCOUNT_REVALIDATION_WINDOW`], per test thread so
    /// a test that shortens it cannot leak the shorter window into a parallel
    /// test that relies on the production one.
    static TEST_REVALIDATION_WINDOW: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

/// Test hook: set the revalidation window for THIS thread, returning the
/// previous value so the caller can restore it.
///
/// The window is the only injected clock this design needs — a test shrinks it
/// to zero and the elapsed branch becomes reachable without sleeping.
#[cfg(test)]
pub(crate) fn set_revalidation_window_for_test(window: Option<Duration>) -> Option<Duration> {
    TEST_REVALIDATION_WINDOW.with(|cell| cell.replace(window))
}

impl<'a> BridgeCtx<'a> {
    /// Identity of the identity DB this context points at, for keying
    /// [`ACCOUNT_REVALIDATION`].
    fn db_identity(&self) -> usize {
        std::sync::Arc::as_ptr(self.db) as usize
    }

    /// Resolve an opaque session token to its [`SessionContext`].
    ///
    /// ADR #4 / ADR #7: commands call this to look up the caller's resolved
    /// scope (store, instance, type, user, role, terminal). Returns
    /// [`BridgeError::InvalidSession`] if the token is unknown, if the session
    /// has expired (TTL check), or if the account behind it is no longer on the
    /// live roster (see `ACCOUNT_REVALIDATION_WINDOW`, a private const in this
    /// module).
    ///
    /// Expired and revoked sessions are atomically removed from the store during
    /// resolution, so subsequent lookups also get `InvalidSession`.
    ///
    /// Uses a double-check lock pattern: the fast path (valid session) only
    /// acquires a shared read lock, released before the account revalidation
    /// below; the exclusive write lock is taken only when a session is actually
    /// expired or revoked, which is rare.
    pub fn resolve_session(&self, token: &str) -> Result<SessionContext, BridgeError> {
        // Fast path: read-only check. The guard is dropped before the account
        // revalidation, so the session map is never held across a DB read.
        let live = {
            let store = self
                .sessions
                .read()
                .map_err(|e| BridgeError::Internal(format!("session store lock poisoned: {e}")))?;

            match store.get(token) {
                Some(ctx) if !ctx.is_expired() => Some(ctx.clone()),
                Some(_) => None, // expired — fall through to write-lock path
                None => return Err(BridgeError::InvalidSession),
            }
        };

        if let Some(session) = live {
            self.revalidate_account(token, &session)?;
            return Ok(session);
        }

        // Slow path: expired session — acquire write lock to remove it.
        evict_expired_session(self.sessions, self.db_identity(), token)?;

        Err(BridgeError::InvalidSession)
    }

    /// Re-read the identity DB's account row for `session`, at most once per
    /// [`ACCOUNT_REVALIDATION_WINDOW`], revoking the session if the account is
    /// no longer live (trashed or deactivated).
    ///
    /// Three deliberate properties:
    ///
    /// - The FIRST resolve of a token against this DB only starts the window:
    ///   the token was minted by a login that already filters `deleted_at` and
    ///   `is_active`, so it cannot be born revoked, and the hot path stays
    ///   query-free.
    /// - The read uses `try_lock`, never `blocking_lock`: this runs inside the
    ///   async command bodies, where `blocking_lock` on the tokio `Mutex`
    ///   aborts (see `audit.rs`), and a busy identity DB must not stall a till.
    ///   A skipped check does not consume the window, so the next resolve
    ///   retries.
    /// - A busy or failing DB fails OPEN and is logged: this is a revocation
    ///   backstop on an already-authenticated session, and turning a transient
    ///   DB hiccup into a mass logout is worse than the bounded staleness it
    ///   would prevent.
    fn revalidate_account(&self, token: &str, session: &SessionContext) -> Result<(), BridgeError> {
        let now = Instant::now();
        let key = (self.db_identity(), token.to_owned());

        {
            let mut cache = lock_poison_recovering(&ACCOUNT_REVALIDATION);
            match cache.get(&key) {
                // Already re-read inside the window for this exact user.
                Some((user_id, checked_at, cached_db))
                    if user_id == &session.user_id
                        && cached_db
                            .upgrade()
                            .is_some_and(|db| Arc::ptr_eq(&db, self.db))
                        && now.duration_since(*checked_at) < revalidation_window() =>
                {
                    return Ok(());
                }
                // First resolve of this token against this DB: start the window
                // instead of spending a query on the hot path.
                None => {
                    cache.insert(key, (session.user_id.clone(), now, Arc::downgrade(self.db)));
                    return Ok(());
                }
                // Window elapsed, or the token now names a different user.
                Some(_) => {}
            }
        }

        let account_is_live = {
            let db = match self.db.try_lock() {
                Ok(db) => db,
                Err(_) => {
                    tracing::debug!(
                        token = %mask_token(token),
                        "account revalidation deferred: identity DB busy"
                    );
                    return Ok(());
                }
            };
            match db.query_row(
                "SELECT EXISTS(SELECT 1 FROM users \
                 WHERE id = ?1 AND deleted_at IS NULL AND is_active = 1)",
                rusqlite::params![session.user_id],
                |row| exact_bool_row("account_is_live", row, 0),
            ) {
                Ok(live) => live,
                Err(e) => {
                    tracing::warn!(
                        token = %mask_token(token),
                        error = %e,
                        "account revalidation failed; session left in place"
                    );
                    return Ok(());
                }
            }
        };

        let mut cache = lock_poison_recovering(&ACCOUNT_REVALIDATION);
        if account_is_live {
            cache.insert(key, (session.user_id.clone(), now, Arc::downgrade(self.db)));
            // Bound the map: an entry not refreshed within the window belongs to
            // a token that is no longer being resolved against this DB.
            cache.retain(|_, (_, checked_at, cached_db)| {
                cached_db.upgrade().is_some()
                    && now.duration_since(*checked_at) < revalidation_window()
            });
            return Ok(());
        }
        cache.remove(&key);
        drop(cache); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

        // Trashed or deactivated: end the session exactly as the TTL path does,
        // so this resolve and every later one fails with the SAME error an
        // unknown or expired token gets.
        revoke_session(self.sessions, token);
        tracing::info!(
            token = %mask_token(token),
            user_id = %session.user_id,
            "session account no longer live — removed from store"
        );
        Err(BridgeError::InvalidSession)
    }

    /// Resolve a session token to its [`SessionContext`] plus the
    /// store-scoped database connection for the session's effective store.
    ///
    /// Multi-KDS routing: when the session carries a `restaurant_pos_id`, the
    /// Restaurant POS terminal's `bound_location_id` (global `terminals`
    /// table) selects the store database. On lookup failure this falls back to
    /// `session.store_id` and logs a warning, exactly as
    /// `AppState::resolve_scope` does.
    pub fn resolve_scope(
        &self,
        token: &str,
    ) -> Result<(SessionContext, Arc<std::sync::Mutex<Connection>>), BridgeError> {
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
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        Ok((session, conn))
    }

    /// Resolve a session token and return only the store-scoped database
    /// connection. Convenience wrapper for commands that do not need the
    /// [`SessionContext`] (e.g. `adjust_stock_scoped`).
    pub fn resolve_store(
        &self,
        token: &str,
    ) -> Result<Arc<std::sync::Mutex<Connection>>, BridgeError> {
        self.resolve_scope(token).map(|(_, conn)| conn)
    }

    /// Look up the store ID bound to a Restaurant POS terminal.
    ///
    /// Queries the global `terminals` table for the terminal's
    /// `bound_location_id`. Used by [`BridgeCtx::resolve_scope`](crate::ctx::BridgeCtx::resolve_scope) when a
    /// session carries a `restaurant_pos_id`.
    ///
    /// # Why this uses `try_lock`, not `blocking_lock`
    ///
    /// This is a sync `fn` reached from the async command bodies via
    /// [`BridgeCtx::resolve_scope`](crate::ctx::BridgeCtx::resolve_scope), so the thread calling it is driving
    /// async tasks. In tokio 1.49 `blocking_lock` is
    /// `future::block_on(self.lock())`, whose first act is
    /// `try_enter_blocking_region().expect(..)` — there is **no**
    /// uncontended fast path, so calling it here was a guaranteed panic on
    /// first use, not a parked worker. `audit.rs` documents the same bug
    /// fixed on `require_audit_tier`; the previous comment ("safe here
    /// because the lock is held for a single indexed SELECT") was the exact
    /// reasoning that note rebuts — the critical-section duration is
    /// irrelevant, the panic fires on entry.
    ///
    /// `try_lock` cannot panic. A busy identity DB yields
    /// [`BridgeError::Invalid`](crate::error::BridgeError::Invalid), which `resolve_scope` already handles by
    /// logging and falling back to `session.store_id`, so a contended lock
    /// degrades to the documented default instead of aborting the till.
    ///
    /// Returns [`BridgeError::Invalid`](crate::error::BridgeError::Invalid) if the terminal is not found, has
    /// no binding, or the global DB is momentarily busy.
    fn resolve_restaurant_pos_store(&self, restaurant_pos_id: &str) -> Result<String, BridgeError> {
        let db = match self.db.try_lock() {
            Ok(db) => db,
            Err(e) => {
                return Err(BridgeError::Invalid(format!(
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
            .map_err(|e| BridgeError::Internal(format!("querying terminal binding: {e}")))?;
        binding.ok_or_else(|| {
            BridgeError::Invalid(format!(
                "restaurant POS '{restaurant_pos_id}' not found or has no store binding"
            ))
        })
    }

    /// Authorize a session against the GLOBAL identity database.
    ///
    /// Users + roles live ONLY in the global identity DB: staff CRUD writes
    /// there and per-store databases never receive user rows, so authorizing a
    /// store connection always fails with "user not found" for every caller —
    /// owner included. Commands that open a store-scoped DB MUST authorize here
    /// first.
    ///
    /// Scope-aware (ADR #35 D5 / spec 0048): the session's resolved store
    /// (branch) and workspace `type_key` are evaluated against the caller's
    /// assignment in addition to the permission — a scoped member whose session
    /// context is out of scope is denied fail-closed. Global assignments and
    /// legacy users without an assignment row are not scope-restricted.
    ///
    /// Mirrors `commands/authz.rs::require_permission_for_session`.
    ///
    /// # Errors
    ///
    /// Returns [`BridgeError::PermissionDenied`] when the user is missing,
    /// inactive, out of scope, or the role does not grant `required`;
    /// [`BridgeError::Core`] on DB errors.
    pub async fn require_session_permission(
        &self,
        session: &SessionContext,
        required: &str,
    ) -> Result<(), BridgeError> {
        let db = self.lock_global().await;
        let store = Store::new(&db);
        self.require_user_permission_scoped(
            &store,
            &session.user_id,
            required,
            Some(&session.store_id),
            Some(&session.type_key),
        )
    }

    /// [`Self::require_session_permission`] plus a DIRECT live-roster
    /// read for money/stock doors: that gate checks `is_active` only
    /// and `resolve_session` revalidation is windowed (first resolve
    /// skips), so without this a trashed-but-active holder could act.
    pub async fn require_permission_live(
        &self,
        session: &SessionContext,
        required: &str,
    ) -> Result<(), BridgeError> {
        self.require_session_permission(session, required).await?;
        match self.require_holder_live(session).await {
            Err(BridgeError::InvalidSession) => {
                Err(BridgeError::PermissionDenied("account is not live".into()))
            }
            other => other,
        }
    }

    /// Direct live-roster read for session-only doors (no permission
    /// to gate on): `resolve_session` revalidation is windowed and
    /// skips a token's first resolve, so a trashed-but-active or
    /// deactivated holder would otherwise act until the window
    /// elapsed. Refuses [`BridgeError::InvalidSession`], as the
    /// own-preferences and avatar doors do for a dead holder.
    pub async fn require_holder_live(&self, session: &SessionContext) -> Result<(), BridgeError> {
        let live: bool = self.lock_global().await.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 AND deleted_at IS NULL AND is_active = 1)",
            rusqlite::params![session.user_id], |r| exact_bool_row("account_is_live", r, 0))?;
        live.then_some(()).ok_or(BridgeError::InvalidSession)
    }

    /// Look up the user by `user_id`, load their role, and verify the role
    /// has the given permission, over a caller-built [`Store`].
    ///
    /// This is the NON-scope-aware identity gate: the backend always derives
    /// the role from the user, so a tampered front end cannot forge a
    /// different `role_id`, but no branch/workspace assignment is checked.
    /// Where a session-scoped check is wanted use
    /// [`BridgeCtx::require_user_permission_scoped`](crate::ctx::BridgeCtx::require_user_permission_scoped) instead; where the
    /// caller's assignment must also COVER a resource use
    /// [`BridgeCtx::require_permission_for_session_resource`](crate::ctx::BridgeCtx::require_permission_for_session_resource).
    ///
    /// # Errors
    ///
    /// Returns [`BridgeError::PermissionDenied`] if the user is not found,
    /// the role is missing, or the permission is not granted. Returns
    /// [`BridgeError::Core`] on DB errors.
    ///
    /// Mirrors `commands/authz.rs::require_permission_for_user`.
    pub fn require_permission_for_user(
        &self,
        store: &Store<'_>,
        user_id: &str,
        required: &str,
    ) -> Result<(), BridgeError> {
        store
            .require_permission(user_id, required)
            .map_err(map_gate_error)
    }

    /// The scope-aware gate over a caller-built [`Store`] (ADR #35 D5 /
    /// spec 0048): verifies the user's real role — so a tampered front end
    /// cannot forge a different `role_id` — plus that the role's assignment
    /// covers the given branch/workspace scope. Global assignments and legacy
    /// users without an assignment row are not scope-restricted.
    ///
    /// Mirrors `commands/authz.rs::require_permission_for_user_scoped`.
    pub fn require_user_permission_scoped(
        &self,
        store: &Store<'_>,
        user_id: &str,
        required: &str,
        branch: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<(), BridgeError> {
        store
            .require_permission_scoped(user_id, required, branch, workspace)
            .map_err(map_gate_error)
    }

    /// The hierarchical session gate (ADR #47): what
    /// [`BridgeCtx::require_session_permission`](crate::ctx::BridgeCtx::require_session_permission) enforces, PLUS the caller's
    /// assignment must COVER the named resource.
    ///
    /// Coverage follows ruling 3's downward-only inheritance: an
    /// `organization` assignment covers every resource kind, a `location`
    /// assignment only its own location id, and a `legal_entity` assignment
    /// its own entity id plus any location belonging to it (the walk reads
    /// the GLOBAL identity DB's `locations` copy). Sibling and upward access
    /// deny, unknown locations deny fail-closed.
    ///
    /// Legacy users without an assignment row are not scope-restricted
    /// (ruling 5, preserved bit-for-bit); the permission itself is still
    /// enforced on every path.
    ///
    /// Mirrors `commands/authz.rs::require_permission_for_session_resource`.
    pub async fn require_permission_for_session_resource(
        &self,
        session: &SessionContext,
        required: &str,
        scope_type: ScopeType,
        scope_id: &str,
    ) -> Result<(), BridgeError> {
        let db = self.lock_global().await;
        let store = Store::new(&db);
        self.require_user_permission_scoped(
            &store,
            &session.user_id,
            required,
            Some(&session.store_id),
            Some(&session.type_key),
        )?;
        store
            .require_permission_for_resource(&session.user_id, required, scope_type, scope_id)
            .map_err(map_gate_error)
    }

    /// Create a cache-aware [`Store`] over a locked connection.
    ///
    /// Prefer [`BridgeCtx::store_with_tid`](crate::ctx::BridgeCtx::store_with_tid) when inventory-change pub/sub
    /// tagging matters: this sync form cannot await the `terminal_id` lock.
    pub fn store<'c>(&self, conn: &'c Connection) -> Store<'c> {
        Store::with_cache(conn, self.cache.clone())
    }

    /// Create a [`Store`] with the shared cache layer and a pre-acquired
    /// terminal identity for pub/sub message tagging.
    ///
    /// Callers acquire the terminal id via [`BridgeCtx::terminal_id`](crate::ctx::BridgeCtx::terminal_id) BEFORE
    /// locking the database, so the db guard never crosses an await point.
    pub fn store_with_tid<'c>(&self, conn: &'c Connection, tid: Option<String>) -> Store<'c> {
        Store::with_cache(conn, self.cache.clone()).with_terminal_id(tid)
    }

    /// Lock the global identity DB (the authz path).
    ///
    /// Hold the returned guard only for the queries you need — it must not
    /// cross a long await.
    pub async fn lock_global(&self) -> MutexGuard<'a, Connection> {
        let db: &'a Arc<Mutex<Connection>> = self.db;
        db.lock().await
    }

    /// Current terminal id, or `None` when this device is not registered.
    pub async fn terminal_id(&self) -> Option<String> {
        self.terminal_id.lock().await.clone()
    }

    /// Best-effort domain-event publish on the kernel bus.
    ///
    /// Publishing is fire-and-forget for a command: a bus failure is logged
    /// and swallowed, so it never turns a committed write into a failed
    /// response.
    pub async fn publish_event<E>(&self, event: &E)
    where
        E: foundation::contracts::DomainEvent,
    {
        let kernel = self.kernel.lock().await;
        log_publish_result(kernel.event_bus().publish(event));
    }
}

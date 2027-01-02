// No crate-level lint allow lives here any more. There used to be one: an
// allow for the undeclared-cfg lint, justified as making
// `cfg(feature = "metrics")` legal because `kasirmu-reporting` enabled it. That
// premise was false — a dependency's features do not enter this crate's cfg
// space — and the gate it excused was real but dead: `metrics` was never
// declared in this crate's Cargo.toml, so the `pub mod server` in
// `src/metrics.rs` compiled in no build (not even CI's `--all-features`) and
// `start_metrics_server` had no call site anywhere. Both were retired on
// 2026-09-12: the file is deleted, its declaration with it, and the feature was
// not declared to make the code live. The attribute went out the same way,
// because the one cfg this crate still uses without Cargo knowing about it —
// the bare `tokio_unstable` that `console.rs` gates on — is now declared in
// `build.rs` instead of being silenced wholesale.
/*
last audited 25-07-26 by RSA-Agent (platform-startup slice A: lib deep read)
crate: platform-startup | status: SAFE | lint: CLEAN
findings: clean shared startup — module set pinned by parity test against the modules manifest.json set, documented loyalty-registration fix, spawn_daemon panic-isolated harness (error-logged-not-crash), pending-sale reaper on a dedicated connection with 60s cadence and non-fatal failure handling
next: none | perf: N/A
*/

//! Shared application startup for kasir.mu desktop and tablet clients.
//!
//! Both `apps/desktop-tauri` and `apps/mobile-tauri` call this crate
//! to avoid duplicating module registration and event handler wiring.
//!
//! The background sync daemon remains in each client because it depends on
//! the client-specific `AppState` type.
//!
//! # Usage
//! ```no_run
//! # use platform_startup::init_module_system;
//! # use platform_kernel::Kernel;
//! # use tokio::sync::Mutex as AsyncMutex;
//! # fn example() -> Result<(), Box<dyn std::error::Error>> {
//! # let kernel = AsyncMutex::new(Kernel::new());
//! # let db_path = std::path::Path::new(":memory:");
//! // In your Tauri setup closure:
//! init_module_system(&kernel, db_path)?;
//! # Ok(())
//! # }
//! ```

#![deny(unsafe_code)]

pub mod console;
pub mod daemon_health;
pub mod event_handlers;
/// Startup hardware registration from the saved terminal profile.
pub mod hardware;
pub mod rate_sync;

pub use daemon_health::{DaemonHealth, DaemonRegistry, DaemonState};

use daemon_health::DaemonKind;

use std::sync::{Arc, Mutex};

use kasirmu_core::cache::Cache;
use platform_kernel::Kernel;
use rusqlite::Connection;
use tokio::sync::Mutex as AsyncMutex;
use tracing::info;

/// Open a WAL-mode SQLite connection for event handlers.
fn open_handler_connection(
    db_path: &std::path::Path,
) -> Result<Arc<Mutex<Connection>>, Box<dyn std::error::Error>> {
    let conn = Connection::open(db_path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    Ok(Arc::new(Mutex::new(conn)))
}

/// The capability owner for the event-handler wiring that lives in this
/// crate rather than in a vertical module.
///
/// The handlers in `event_handlers.rs` are startup-owned plumbing (sync
/// outbox, audit log, loyalty award, settings relay), not part of any single
/// vertical's lifecycle. Phase 2 P3 routes their subscriptions through the
/// kernel's capability gate under this identity, so "which foreign topics may
/// this wiring listen on?" is declared in one place instead of being implicit
/// in the call sites.
const STARTUP_WIRING_OWNER: &str = "startup";

/// The topics the startup wiring is permitted to subscribe to.
///
/// Each entry is a `subscribe:<event>` capability from the plan's vocabulary
/// (`todo-modular-scaffolding.md` §11.4). A handler for a topic not listed
/// here is refused by `Kernel::subscribe_gated` before it can be registered.
pub const STARTUP_WIRING_CAPABILITIES: &[&str] = &[
    "subscribe:sale.completed",
    "subscribe:product.created",
    "subscribe:product.deleted",
    "subscribe:stock.adjusted",
    "subscribe:settings.updated",
];

/// Initialise the caching layer.
///
/// Attempts a Redis connection using `redis_url` and `ttl_seconds`.
/// Falls back to a no-op cache when Redis is unavailable or the
/// `cache-redis` feature is disabled.
pub fn init_cache(redis_url: &str, ttl_seconds: u64) -> Arc<dyn Cache> {
    kasirmu_core::cache::create_cache(redis_url, ttl_seconds)
}

/// Register all business modules and wire event handlers on the kernel.
///
/// Called from each client's `setup` closure after `AppState` is created.
pub fn init_module_system(
    kernel: &AsyncMutex<Kernel>,
    db_path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    // ── Fallible setup before any module state exists ─────────────────
    //
    // Open the handler connection FIRST. It is the one step here that
    // fails for environmental reasons (DB corrupt, unwritable, or
    // locked at boot), and it used to run after registration,
    // `load_all`, and `start_all`: a DB-open failure then left a
    // started kernel with zero handlers wired, and a retry on the
    // same kernel failed with `DuplicateModule` — the process could
    // never recover in-process, and a caller that continued would
    // run sales with no sync enqueue, audit, or loyalty handlers.
    // Failing here, before anything is registered, keeps the kernel
    // untouched and the call retryable.
    let handler_conn = open_handler_connection(db_path)?;

    // Parse the wiring capabilities up front for the same reason: a
    // malformed entry must fail boot before modules are registered,
    // not strand a half-initialised kernel.
    let wiring_capabilities = {
        let mut declared = platform_kernel::ModuleCapabilities::none();
        for raw in STARTUP_WIRING_CAPABILITIES {
            let cap = platform_kernel::Capability::parse(raw)?;
            declared = declared.require(cap.clone()).grant(cap);
        }
        declared
    };

    // ── Module system lifecycle ───────────────────────────────────────
    //
    // Registration order is not load order: each module declares its own
    // dependencies via `Module::dependencies()`, and the kernel
    // topologically sorts them before calling `on_load`/`on_start`. Every
    // id a module declares must appear in this block, or `load_all` fails
    // with `KernelError::MissingDependency`. The parity test in
    // `startup_tests.rs` asserts that this block stays in sync with the
    // `modules/*/manifest.json` set.
    {
        let mut k = kernel.blocking_lock();
        k.register(Box::new(modules_inventory::InventoryModule::new()))?;
        k.register(Box::new(modules_crm::CrmModule::new()))?;
        k.register(Box::new(modules_tax::TaxModule::new()))?;
        k.register(Box::new(modules_settings::SettingsModule::new()))?;
        k.register(Box::new(modules_staff::StaffModule::new()))?;
        k.register(Box::new(modules_sales::SalesModule::new()))?;
        k.register(Box::new(modules_reporting::ReportingModule::new()))?;
        k.register(Box::new(modules_terminal::TerminalModule::new()))?;
        k.register(Box::new(modules_currency::CurrencyModule::new()))?;
        // Loyalty was previously defined but never registered, so its
        // lifecycle hooks never ran even though the LoyaltyEarnHandler below
        // was subscribed to `sale.completed`.
        k.register(Box::new(modules_loyalty::LoyaltyModule::new()))?;
        // ── Stub verticals ───────────────────────────────────────────
        // These own their manifest, id, and dependency edges but no domain
        // logic yet; their hooks only log. Registering them now means the
        // dependency graph, load order, and shutdown order are exercised
        // from the first commit rather than at migration time.
        k.register(Box::new(modules_purchasing::PurchasingModule::new()))?;
        k.register(Box::new(modules_promotions::PromotionsModule::new()))?;
        k.register(Box::new(modules_giftcards::GiftCardsModule::new()))?;
        k.register(Box::new(modules_kitchen::KitchenModule::new()))?;
        k.register(Box::new(modules_topology::TopologyModule::new()))?;

        // ── Phase 2 P3: declare the wiring owner's capabilities ──────────
        //
        // The event handlers below are startup plumbing, not a vertical
        // module, so they declare under a dedicated owner id. Each topic the
        // wiring subscribes to is asserted as both required and granted; a
        // subscription to a topic not in the list is refused by
        // `Kernel::subscribe_gated` before the handler is registered, and a
        // malformed entry fails boot at parse time.
        k.declare_capabilities(STARTUP_WIRING_OWNER, wiring_capabilities);

        k.load_all()?;
        k.start_all()?;
        drop(k);

        // Wire event handlers on the bus, gated on the wiring owner's
        // declared capabilities (Phase 2 P3).
        let k = kernel.blocking_lock();

        k.subscribe_gated::<kasirmu_core::events::SaleCompleted>(
            STARTUP_WIRING_OWNER,
            "sale.completed",
            "subscribe:sale.completed",
            Box::new(crate::event_handlers::SaleSyncEnqueuer::new(
                handler_conn.clone(),
            )),
        )?;
        // CRM-06: the CrmHistoryHandler subscription was REMOVED. Its
        // projection (customers.total_spent_minor) moved into the
        // completion transaction itself (Store::finalize_sale →
        // apply_customer_stats_on_completion): base-currency,
        // replay-safe via the finalize CAS. The handler had no
        // idempotency guard (event re-delivery double-counted spend)
        // and no currency validation (foreign-currency sales were
        // added raw); leaving it subscribed alongside the transactional
        // hook would double-count every sale.
        k.subscribe_gated::<kasirmu_core::events::SaleCompleted>(
            STARTUP_WIRING_OWNER,
            "sale.completed",
            "subscribe:sale.completed",
            Box::new(crate::event_handlers::AuditLogHandler::new(
                handler_conn.clone(),
            )),
        )?;
        k.subscribe_gated::<kasirmu_core::events::ProductCreated>(
            STARTUP_WIRING_OWNER,
            "product.created",
            "subscribe:product.created",
            Box::new(crate::event_handlers::AuditLogHandler::new(
                handler_conn.clone(),
            )),
        )?;
        k.subscribe_gated::<kasirmu_core::events::ProductCreated>(
            STARTUP_WIRING_OWNER,
            "product.created",
            "subscribe:product.created",
            Box::new(crate::event_handlers::InventorySyncEnqueuer::new(
                handler_conn.clone(),
            )),
        )?;
        // The bridge publishes ProductDeleted on every product delete;
        // without this subscription the sync enqueuer never saw it, so a
        // product deleted on one terminal stayed sellable on every other.
        k.subscribe_gated::<kasirmu_core::events::ProductDeleted>(
            STARTUP_WIRING_OWNER,
            "product.deleted",
            "subscribe:product.deleted",
            Box::new(crate::event_handlers::InventorySyncEnqueuer::new(
                handler_conn.clone(),
            )),
        )?;
        k.subscribe_gated::<kasirmu_core::events::StockAdjusted>(
            STARTUP_WIRING_OWNER,
            "stock.adjusted",
            "subscribe:stock.adjusted",
            Box::new(crate::event_handlers::AuditLogHandler::new(
                handler_conn.clone(),
            )),
        )?;
        k.subscribe_gated::<kasirmu_core::events::StockAdjusted>(
            STARTUP_WIRING_OWNER,
            "stock.adjusted",
            "subscribe:stock.adjusted",
            Box::new(crate::event_handlers::InventorySyncEnqueuer::new(
                handler_conn.clone(),
            )),
        )?;
        // MSL-11: the `report_sales` projection handler was REMOVED. It wrote
        // every completed sale into a table with no reader anywhere in the tree
        // (no Rust, UI, or export path) while paying a lazy `CREATE TABLE` per
        // sale, and it dropped `event.store_id` so multi-store deployments lost
        // the store attribution. The aggregates it was meant to serve are
        // computed directly from `sales`/`refunds` by
        // `kasirmu_core::db::reports` (currency-grouped, store-offset aware,
        // refund-aware).
        k.subscribe_gated::<kasirmu_core::events::SaleCompleted>(
            STARTUP_WIRING_OWNER,
            "sale.completed",
            "subscribe:sale.completed",
            Box::new(crate::event_handlers::LoyaltyEarnHandler::new(handler_conn)),
        )?;

        // ── ADR #22 Phase 0e: SettingsUpdated handler (non-blocking) ──
        k.subscribe_gated::<kasirmu_core::events::SettingsUpdated>(
            STARTUP_WIRING_OWNER,
            "settings.updated",
            "subscribe:settings.updated",
            Box::new(crate::event_handlers::SettingsUpdatedHandler::new()),
        )?;

        // ── WhatsApp notification handlers (opt-in via feature flag + env vars) ─
        #[cfg(feature = "whatsapp-notifications")]
        {
            use kasirmu_notification::NotificationClient;

            match kasirmu_notification::whatsapp::WhatsAppClient::from_env() {
                Ok(whatsapp) => {
                    let client: std::sync::Arc<dyn NotificationClient> =
                        std::sync::Arc::new(whatsapp);

                    k.subscribe_gated::<kasirmu_core::events::SaleCompleted>(
                        STARTUP_WIRING_OWNER,
                        "sale.completed",
                        "subscribe:sale.completed",
                        Box::new(
                            kasirmu_notification::handlers::OrderConfirmationHandler::new(
                                client.clone(),
                                std::env::var("WHATSAPP_STORE_PHONE").ok(),
                            ),
                        ),
                    )?;
                    // NOT-B: register the receipt handler ONLY when a recipient
                    // is configured. It used to default to a hard-coded
                    // "+15550000000", so an install that enabled the feature
                    // without setting the var built messages addressed to a
                    // dummy US number and tried to send them. Skipping is the
                    // same fail-closed shape OrderConfirmationHandler uses when
                    // its store phone is absent.
                    match std::env::var("WHATSAPP_RECEIPT_PHONE") {
                        Ok(phone) if !phone.trim().is_empty() => {
                            k.subscribe_gated::<kasirmu_core::events::SaleCompleted>(
                                STARTUP_WIRING_OWNER,
                                "sale.completed",
                                "subscribe:sale.completed",
                                Box::new(
                                    kasirmu_notification::handlers::PaymentReceiptHandler::new(
                                        client.clone(),
                                        phone,
                                    ),
                                ),
                            )?;
                        }
                        _ => tracing::warn!(
                            "WHATSAPP_RECEIPT_PHONE not set — payment-receipt handler skipped"
                        ),
                    }
                    // Default threshold: alert when ≤ 5 items remaining.
                    let threshold: i64 = std::env::var("WHATSAPP_STOCK_ALERT_THRESHOLD")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(5);
                    // NOT-B: same rule for the manager alert — no phone, no
                    // handler, rather than a message to a placeholder.
                    match std::env::var("WHATSAPP_MANAGER_PHONE") {
                        Ok(phone) if !phone.trim().is_empty() => {
                            k.subscribe_gated::<kasirmu_core::events::StockAdjusted>(
                                STARTUP_WIRING_OWNER,
                                "stock.adjusted",
                                "subscribe:stock.adjusted",
                                Box::new(
                                    kasirmu_notification::handlers::StockLowAlertHandler::new(
                                        client, threshold, phone,
                                    ),
                                ),
                            )?;
                        }
                        _ => tracing::warn!(
                            "WHATSAPP_MANAGER_PHONE not set — low-stock alert handler skipped"
                        ),
                    }

                    tracing::info!(
                        "WhatsApp notification handlers wired (opt-in per configured phone number)"
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "WhatsApp notifications compiled in but env vars not set — handlers skipped"
                    );
                }
            }
        }
    }

    info!("module system initialised with event bus handlers");

    // Spawn the stale-pending-sale reaper as a background daemon.
    init_pending_sale_reaper(db_path);

    Ok(())
}

/// The runtime daemons are spawned on when no ambient runtime is reachable.
///
/// [`spawn_daemon`] is called from each shell's synchronous `setup` hook, where
/// no ambient runtime exists and a bare [`tokio::spawn`] would panic. The
/// shell's own runtime cannot be named from here without depending on that
/// shell's toolkit, which this crate must not do (ADR #49, ADR #53), so the
/// daemon runtime is owned here and built lazily on first use.
fn daemon_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        // INVARIANT: `build()` cannot fail for a reason any caller could act on.
        // The builder is fully configured before the call and executes no user
        // code while building, so its only failure modes are OS-level resource
        // acquisition: spawning the worker threads and creating the I/O driver.
        // This function is reached only from `spawn_daemon`'s
        // no-ambient-runtime path, and `spawn_daemon` returns `()` to 21 call
        // sites inside the shells' synchronous `setup` hooks — there is no error
        // channel to plumb a `Result` into. A host that refuses
        // `clone`/`epoll_create` cannot run these I/O-bound daemons at all, so
        // panicking here reports the true state of the world rather than
        // swallowing it.
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("kasirmu-daemon")
            .build()
            .expect("failed to build the daemon runtime")
    })
}

/// Spawn a detached task on the ambient runtime when there is one, and on the
/// daemon runtime otherwise.
///
/// Preferring the ambient handle means a caller that already has a runtime —
/// including the watchdog spawned from inside [`spawn_daemon`] — keeps sharing
/// it, so the fallback runtime is built only for the synchronous `setup` path.
fn spawn_detached(fut: impl std::future::Future<Output = ()> + Send + 'static) {
    // Dropping the returned handle detaches the task, which is what a daemon
    // wants: nothing joins it and it lives until the process exits.
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => drop(handle.spawn(fut)),
        Err(_) => drop(daemon_runtime().spawn(fut)),
    }
}

/// Spawn a background daemon with a watchdog that logs on panic or
/// unexpected exit.
///
/// Runs on the ambient runtime when the caller has one and on this crate's own
/// daemon runtime otherwise, which is what makes the call safe from a
/// synchronous `setup` hook — unlike a bare [`tokio::spawn`].  Panic
/// detection is done via a `oneshot` channel: if the daemon future
/// panics, the channel sender is dropped during unwind and the
/// watchdog sees a `RecvError`.
///
/// Use this only for a future that is meant never to resolve. A task that is
/// *expected* to finish belongs in [`spawn_once`], which reports the same
/// panic but does not report a healthy completion as a failure.
pub fn spawn_daemon(
    name: &'static str,
    fut: impl std::future::Future<Output = ()> + Send + 'static,
) {
    spawn_watched(name, fut, true);
}

/// Spawn a detached one-shot background task.
///
/// Identical to [`spawn_daemon`] except in what a normal completion means.
/// `spawn_daemon`'s watchdog exists to report a *loop* that stopped looping,
/// so a future that simply returns is reported as
/// `WARN <name> exited unexpectedly`. That is the right signal for a daemon and
/// the wrong one for boot work — a probe or a registration pass that finishes
/// is not a failure. Booting either shell used to log two such warnings per
/// launch purely from one-shot tasks, which trains everyone reading the log to
/// ignore the one warning that matters.
///
/// A panic is still reported, by the same `oneshot` mechanism: the sender is
/// dropped during unwind and the watchdog sees a `RecvError`.
pub fn spawn_once(name: &'static str, fut: impl std::future::Future<Output = ()> + Send + 'static) {
    spawn_watched(name, fut, false);
}

/// Shared body of [`spawn_daemon`] and [`spawn_once`].
///
/// `announce_exit` is the whole difference between them: with it, a resolved
/// future is a warning; without it, only a panic is. Both keep panic
/// detection, because losing it on the one-shot path would hide a boot task
/// that died before doing its work — the case most likely to be missed.
fn spawn_watched(
    name: &'static str,
    fut: impl std::future::Future<Output = ()> + Send + 'static,
    announce_exit: bool,
) {
    spawn_watched_registered(daemon_registry(), name, fut, announce_exit);
}

/// The process-wide daemon registry (C23).
///
/// A background task's liveness is a property of the process, not of any one
/// shell object, so the registry is a process global rather than a field on
/// each shell's `AppState`. That is what lets every existing `spawn_daemon`
/// call — 12 in the desktop shell, 5 in the tablet — be observed without
/// touching a single call site, and it mirrors the `static RUNTIME` used a few
/// lines above for the same reason.
///
/// Reads and writes go through the returned registry; see [`daemon_health`].
pub fn daemon_registry() -> &'static DaemonRegistry {
    static REGISTRY: std::sync::OnceLock<DaemonRegistry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(DaemonRegistry::new)
}

/// Shared body of `spawn_daemon` and `spawn_once`, recording into a registry.
///
/// C23: the state the watchdog observes is written to `registry` as well as
/// logged, so a daemon that dies stops being invisible. See
/// [`daemon_health`] for why nothing restarts automatically.
fn spawn_watched_registered(
    registry: &DaemonRegistry,
    name: &'static str,
    fut: impl std::future::Future<Output = ()> + Send + 'static,
    announce_exit: bool,
) {
    let kind = if announce_exit {
        DaemonKind::Daemon
    } else {
        DaemonKind::OneShot
    };
    let generation = registry.register_named(name, kind);

    let registry = registry.clone();
    spawn_detached(async move {
        let (tx, rx) = tokio::sync::oneshot::channel();

        // Watchdog: fired when the task future resolves or panics.
        spawn_detached(async move {
            let state = match rx.await {
                Ok(()) if announce_exit => {
                    tracing::warn!("{name} exited unexpectedly");
                    DaemonState::ExitedUnexpectedly
                }
                Ok(()) => DaemonState::Completed,
                Err(_) => {
                    tracing::error!("{name} panicked");
                    DaemonState::Panicked
                }
            };
            registry.record_generation(name, generation, state);
        });

        // Run the task.  If it panics, the `tx` drop during unwind
        // causes the watchdog to receive `Err(RecvError)`.
        fut.await;
        let _ = tx.send(());
    });
}

/// Spawn a daemon that records its health into `registry` (C23).
///
/// Identical to [`spawn_daemon`] except that the observed state is written to
/// the caller's registry, so the shell can ask which daemons have died.
pub fn spawn_daemon_registered(
    registry: &DaemonRegistry,
    name: &'static str,
    fut: impl std::future::Future<Output = ()> + Send + 'static,
) {
    spawn_watched_registered(registry, name, fut, true);
}

/// Spawn a one-shot that records its health into `registry` (C23).
///
/// Identical to [`spawn_once`] except for the registry. A one-shot that
/// finishes is recorded as [`DaemonState::Completed`], which
/// [`DaemonRegistry::dead`] deliberately does not report as a failure.
pub fn spawn_once_registered(
    registry: &DaemonRegistry,
    name: &'static str,
    fut: impl std::future::Future<Output = ()> + Send + 'static,
) {
    spawn_watched_registered(registry, name, fut, false);
}

/// Open a dedicated WAL-mode connection for the pending-sale reaper.
///
/// The reaper runs on its own connection so it never blocks (or is blocked
/// by) the main application connection. Foreign-key enforcement and WAL
/// journal mode are configured exactly like [`open_handler_connection`];
/// pragma failures are surfaced as errors (a reaper running without WAL or
/// FK enforcement would silently misbehave).
fn open_reaper_connection(
    db_path: &std::path::Path,
) -> Result<rusqlite::Connection, rusqlite::Error> {
    let conn = Connection::open(db_path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    Ok(conn)
}

/// Spawn the ADR-20 stale-pending-sale reaper as a periodic background task.
///
/// Every 60 seconds, queries for pending sales whose `pending_expires_at`
/// has passed and auto-voids them, crediting stock back to original
/// deduction locations. Uses a separate WAL-mode connection so the
/// background task doesn't block or get blocked by the main connection.
///
/// If the database at `db_path` cannot be opened, the reaper logs an error
/// and exits — it does not crash the application.
pub fn init_pending_sale_reaper(db_path: &std::path::Path) {
    use kasirmu_core::db::Store;
    use std::time::Duration;

    let path = db_path.to_owned();
    spawn_daemon("pending-sale-reaper", async move {
        // Create a dedicated connection for the reaper.
        let conn = match open_reaper_connection(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(?e, "pending sale reaper: failed to open DB — skipping");
                return;
            }
        };

        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;

            let store = Store::new(&conn);
            match store.reap_stale_pending_sales() {
                Ok(count) => {
                    if count > 0 {
                        tracing::info!("pending sale reaper: voided {count} stale sale(s)");
                    }
                }
                Err(e) => {
                    tracing::warn!("pending sale reaper: error: {e}");
                }
            }
        }
    });
}

/// Initialise and start the exchange rate auto-sync daemon.
///
/// Spawns a background task that periodically fetches exchange rates
/// from the public Frankfurter API and stores them in the database.
/// Returns the daemon handle so callers can inspect status or shut it
/// down.
///
/// The shells do not call this directly — they call [`init_rate_sync_at`],
/// which opens the connection this signature requires. Kept public because
/// the daemon handle it returns is the only way to observe or stop an
/// already-running instance.
pub async fn init_rate_sync(db: rate_sync::DbConnection) -> rate_sync::RateSyncDaemon {
    let daemon = rate_sync::RateSyncDaemon::new();
    daemon.start(db).await;
    daemon
}

/// Spawn the exchange-rate auto-sync daemon on its own database connection.
///
/// This is the wiring both Tauri shells call from their `setup` closure
/// (desktop `apps/desktop-tauri/src/lib.rs`, tablet
/// `apps/mobile-tauri/src/lib.rs`). Two reasons it opens its own connection
/// instead of borrowing `AppState.db`:
///
/// 1. **Type:** `rate_sync::DbConnection` is a `std::sync::Mutex` connection
///    because its ticks run inside `spawn_blocking`, while the shells' shared
///    `AppState.db` is a `tokio::sync::Mutex` (blocking on it from
///    `spawn_blocking` would be a lock-ordering hazard, not just slow).
/// 2. **Pattern:** it is the same shape as [`init_pending_sale_reaper`] — a
///    background daemon on a dedicated WAL connection, so neither the main
///    connection nor the daemon blocks the other.
///
/// Uses [`spawn_once`], not [`spawn_daemon`]: the future's job is to START the
/// daemon's own task, so a clean return is success. A panic is still reported
/// by the watchdog. If the database cannot be opened, the daemon is skipped
/// with an error log — a missing rate feed must never stop a POS from booting.
pub fn init_rate_sync_at(db_path: &std::path::Path) {
    let path = db_path.to_owned();
    spawn_once("rate-sync", async move {
        let conn = match open_handler_connection(&path) {
            Ok(conn) => conn,
            Err(e) => {
                tracing::error!(?e, "rate sync: failed to open DB — daemon not started");
                return;
            }
        };
        init_rate_sync(conn).await;
    });
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;

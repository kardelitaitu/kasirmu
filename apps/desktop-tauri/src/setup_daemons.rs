//! Long-lived background daemons for the desktop shell: prune, image push,
//! email scheduler, session cleanup, KDS health, memo expiry, topology
//! retention, audit retention/hash-chain, staff/role trash purge and the
//! PG sync daemon.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Invariant: each
//! daemon takes a clone of the state it needs and runs detached — nothing here
//! joins a daemon, and a panic inside one must never take the shell down.

use crate::commands;
use crate::state::AppState;
use kasirmu_security::mask::mask_token;
use tauri::Manager;

/// Decide whether image push may start, and with which cache dir.
/// `None` means do not start: it reads `<cache_dir>/images/<hash>.webp`,
/// so a relative fallback would read from the launch directory.
fn resolve_image_push_cache_dir<E: std::fmt::Display>(
    resolved: Result<std::path::PathBuf, E>,
) -> Option<std::path::PathBuf> {
    match resolved {
        Ok(dir) if dir.is_absolute() => Some(dir),
        Ok(dir) => {
            tracing::warn!(cache_dir = %dir.display(), "image push: app cache dir is not absolute; scheduler disabled");
            None
        }
        Err(e) => {
            tracing::warn!(error = %e, "image push: no app cache dir; scheduler disabled");
            None
        }
    }
}

/// Register image push only when it will run; a disable is not a death.
fn start_image_push<E: std::fmt::Display>(
    db: std::sync::Arc<tokio::sync::Mutex<rusqlite::Connection>>,
    resolved: Result<std::path::PathBuf, E>,
) {
    if let Some(dir) = resolve_image_push_cache_dir(resolved) {
        let scheduler = crate::image_push::ImagePushScheduler::new(db, dir);
        platform_startup::spawn_daemon("image push", async move {
            scheduler.run().await;
        });
    }
}

/// Whether a periodic daemon's first sweep runs at startup or only
/// after its first full period. Trash purge and audit-chain
/// verification sweep immediately (a desktop that was off past a
/// deadline must not wait another hour); session cleanup, KDS
/// health, memo expiry, topology retention and audit retention
/// wait one period so boot is not competing with sweeps.
#[derive(Clone, Copy)]
pub(crate) enum FirstTick {
    Immediate,
    AfterPeriod,
}

/// Build a daemon's tick interval.
///
/// Missed ticks are SKIPPED, never burst: a desktop asleep with the
/// lid closed stops polling for hours, and tokio's default `Burst`
/// behaviour would then fire every missed tick back-to-back on
/// wake — e.g. ~720 KDS health sweeps after 12 hours at a 60s
/// period, each taking database locks to redo work the first sweep
/// already did. With `Skip`, exactly one sweep runs promptly on
/// wake and the cadence resumes.
pub(crate) async fn daemon_interval(
    period: std::time::Duration,
    first: FirstTick,
) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if matches!(first, FirstTick::AfterPeriod) {
        // Consume the immediate first tick; the caller's loop tick
        // then lands one full period after startup.
        interval.tick().await;
    }
    interval
}

/// One session-cleanup sweep over the in-memory session store.
///
/// Drops every session whose TTL has passed and reports how many it pruned.
/// A poisoned store lock is recovered, not skipped: pruning is a removal
/// path, and removal recovers from poison (see
/// `AppState::session_store_write_for_removal`) because skipping every
/// cycle would leave expired sessions in the map for the life of the
/// process -- nothing ever clears the poison. Recovery only drops expired
/// entries, so it cannot grant access, and the poison is deliberately not
/// cleared: `resolve_session` keeps failing closed on the same store.
/// Extracted from the daemon loop so the sweep is drivable without a
/// Tauri app.
pub(crate) fn sweep_expired_sessions(
    session_store: &std::sync::RwLock<
        std::collections::HashMap<String, kasirmu_core::session::SessionContext>,
    >,
) -> usize {
    let mut store = match session_store.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!(
                "session store lock poisoned; recovering guard to prune expired sessions"
            );
            poisoned.into_inner()
        }
    };
    let before = store.len();
    store.retain(|token, ctx| {
        if ctx.is_expired() {
            tracing::trace!(
                token = %mask_token(token),
                "session cleanup: removing expired session"
            );
            false
        } else {
            true
        }
    });
    let pruned = before - store.len();
    if pruned > 0 {
        tracing::info!(
            "session cleanup: pruned {pruned} expired session(s), \
                     {remaining} remain",
            remaining = store.len()
        );
    }
    pruned
}

/// One KDS health sweep across every open store database: mark silent
/// devices stale (30 s), deactivate long-offline ones (24 h), prune
/// terminal-state orders (30 days). Each store fails independently: a
/// store that is unavailable, lock-poisoned, or missing its KDS tables
/// is logged and skipped, and the sweep always reaches the next store.
/// Extracted from the daemon loop so the per-store body is drivable
/// without a Tauri app.
pub(crate) fn sweep_kds_health(db_manager: &platform_core::StoreDatabaseManager) {
    for store_id in db_manager.open_store_ids() {
        let Ok(conn) = db_manager.open_store(&store_id) else {
            tracing::warn!(store_id, "kds health: store db unavailable");
            continue;
        };
        let Ok(db) = conn.lock() else {
            tracing::warn!(store_id, "kds health: store db lock poisoned");
            continue;
        };
        let store = kasirmu_core::db::Store::new(&db);
        // 1. Mark stale devices (no ping in 30s).
        if let Err(e) = store.mark_stale_kds_devices(30) {
            tracing::warn!(error = %e, store_id, "kds health: mark_stale failed");
        }
        // 2. Deactivate long-offline devices (stale for 24h).
        if let Err(e) = store.deactivate_stale_kds_devices(86400) {
            tracing::warn!(error = %e, store_id, "kds health: deactivate_stale failed");
        }
        // 3. Prune old terminal-state orders (30-day retention).
        if let Err(e) = store.cleanup_old_kds_orders(30) {
            tracing::warn!(error = %e, store_id, "kds health: cleanup failed");
        }
    }
}

/// Spawn every background daemon this shell runs.
///
/// Generic over the runtime (`R: tauri::Runtime`) so a test can drive the
/// real body over `tauri::test::MockRuntime`: the daemons only use `App::state`
/// and `App::handle`, both of which every runtime provides, so the concrete
/// Wry type was an accident of the call site rather than a requirement.
/// Boot order and behaviour are unchanged.
/// Phase 2 of the memo daemon: the outbound push.
///
/// Lifted out of the spawned loop for the same reason phase 1 was: the
/// acknowledgement handling only runs after a timer, and the rule it
/// enforces -- an empty ack is not news, a non-empty one is -- is worth a
/// test against a loopback server rather than a read of the match arms.
pub(crate) async fn memo_push_phase_two(
    config: &kasirmu_core::sync_client::SyncConfig,
    rows: &[kasirmu_core::sync_client::MemoPushRow],
) -> Result<kasirmu_core::sync_client::MemoSyncAck, kasirmu_core::sync_client::SyncHttpError> {
    kasirmu_core::sync_client::push_memos_to_server(config, rows).await
}

/// What one memo-expiry tick did, for the daemon log and for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemoTickOutcome {
    /// No cloud sync configured: the sweep ran alone. (An empty snapshot still pushes.)
    Idle,
    /// Phase one swept and phase two pushed this many rows.
    Pushed { upserted: usize, deleted: usize },
    /// Phase one swept; phase two could not reach the server, or
    /// its acknowledgement was garbled.
    PushFailed,
}

/// One memo-expiry tick: local retention, then the cloud push.
///
/// Split out of the daemon loop for the same reason as the retention and
/// chain ticks - the rule is testable, the cadence is the caller's. The lock
/// acquisition and the HTTP await stay in this order: phase one takes the
/// guard and lets it die before phase two awaits, because the Store borrow is
/// not Send.
pub(crate) async fn memo_expiry_tick(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    now: &str,
) -> MemoTickOutcome {
    let Some((config, snapshot)) = memo_sweep_phase_one(db, now).await else {
        return MemoTickOutcome::Idle;
    };
    match memo_push_phase_two(&config, &snapshot).await {
        Ok(ack) => match (usize::try_from(ack.upserted), usize::try_from(ack.deleted)) {
            (Ok(upserted), Ok(deleted)) => {
                if upserted > 0 || deleted > 0 {
                    tracing::info!("memo cloud push: {upserted} upserted, {deleted} deleted");
                }
                MemoTickOutcome::Pushed { upserted, deleted }
            }
            // The counts arrive as signed integers off the wire; a
            // negative one is an acknowledgement no producer mints.
            // Casting it to usize wrapped -1 into the largest
            // possible count, and an all-negative ack read as a
            // clean empty push. Refuse it as a failed push instead:
            // the snapshot is idempotent and the next tick retries.
            _ => {
                tracing::warn!(
                    upserted = ack.upserted,
                    deleted = ack.deleted,
                    "memo cloud push acknowledgement is garbled (retries next tick)"
                );
                MemoTickOutcome::PushFailed
            }
        },
        Err(e) => {
            tracing::warn!(
                error = %e,
                "memo cloud push failed (retries next tick)"
            );
            MemoTickOutcome::PushFailed
        }
    }
}

/// Phase 1 of the memo daemon: the three local sweeps plus the outbound
/// snapshot, under ONE lock acquisition and with no `await` inside the
/// guarded block.
///
/// Both properties are load-bearing. `Store` borrows the guard and is not
/// `Send`, so the guard must die lexically before the HTTP push in phase 2;
/// and keeping phase 1 as its own function is what makes the sweeps and the
/// snapshot narrowing testable without a running app -- the caller needs
/// only the connection and the current stamp.
async fn memo_sweep_phase_one(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    now: &str,
) -> Option<(
    kasirmu_core::sync_client::SyncConfig,
    Vec<kasirmu_core::sync_client::MemoPushRow>,
)> {
    let conn = db.lock().await;
    let store = kasirmu_core::db::Store::new(&conn);
    log_memo_sweep(
        store.sweep_all_expired(now),
        "memo expiry sweep: expired",
        "memo(s)",
        "memo expiry sweep failed",
    );
    log_memo_sweep(
        store.sweep_ended_to_archived(now),
        "memo retention sweep: archived",
        "memo(s)",
        "memo retention sweep failed",
    );
    log_memo_sweep(
        store.sweep_expired_archives(now, kasirmu_core::memo::RETENTION_WINDOW_DAYS),
        "memo retention sweep: deleted",
        "archived memo(s)",
        "memo retention delete failed",
    );
    memo_snapshot(&store)
}

/// Log one memo sweep's outcome: a non-empty sweep is news, an empty one
/// is not, and a failure must not pass silently. The caller passes its
/// exact log phrases so the three sweeps stay distinguishable in the log
/// (the retention delete's failure line names the delete, not the sweep).
fn log_memo_sweep(
    result: Result<usize, kasirmu_core::CoreError>,
    done: &str,
    unit: &str,
    failed: &str,
) {
    match result {
        Ok(n) if n > 0 => tracing::info!("{done} {n} {unit}"),
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "{failed}"),
    }
}

/// The outbound memo snapshot, when sync is configured: no config (or an
/// unreadable one) means nothing to push, and a failed snapshot collect
/// is logged rather than pushed as an empty batch.
fn memo_snapshot(
    store: &kasirmu_core::db::Store<'_>,
) -> Option<(
    kasirmu_core::sync_client::SyncConfig,
    Vec<kasirmu_core::sync_client::MemoPushRow>,
)> {
    match kasirmu_core::sync_client::SyncConfig::from_settings(store) {
        Ok(Some(config)) => match store.collect_memo_sync_snapshot() {
            Ok(snapshot) => Some((config, snapshot)),
            Err(e) => {
                tracing::warn!(error = %e, "memo snapshot failed");
                None
            }
        },
        Ok(None) => None,
        Err(e) => {
            tracing::warn!(error = %e, "memo sync config read failed");
            None
        }
    }
}

/// Spawn every background daemon in boot order. Each daemon
/// is its own `spawn_*` helper below; this fn only fixes the
/// order. Infallible by construction -- a daemon that cannot
/// run degrades inside its own task (log + retry next tick),
/// never failing the boot -- so it returns `()` instead of a
/// `Result` that is always `Ok`.
pub(crate) fn configure<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    spawn_prune_daemon(app);
    spawn_image_push_daemon(app);
    spawn_email_report_scheduler(app);
    spawn_session_cleanup_daemon(app);
    spawn_kds_health_daemon(app);
    spawn_memo_expiry_daemon(app);
    spawn_topology_retention_daemon(app);
    spawn_audit_retention_daemon(app);
    spawn_trash_purge_daemon(app);
    spawn_audit_chain_verification_daemon(app);
}

fn spawn_prune_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Background prune daemon (ADR #6 Q4 / P-1 Ledger Retention) ─
    // `start_prune_task` spawns its own loop and returns, so this
    // launcher is a one-shot: registering it as a daemon reported
    // "prune daemon exited unexpectedly" on every boot and put the
    // healthy loop in the registry's dead set.
    let prune_db = app.state::<AppState>().db.clone();
    platform_startup::spawn_once("prune daemon", async move {
        platform_sync::daemon::SyncDaemon::start_prune_task(prune_db);
    });
}

fn spawn_image_push_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Background image push daemon (spec 0046b §3.6) ───────
    // Jittered 60-300 s drain; no-ops until sync configured/queue empty.
    start_image_push(
        app.state::<AppState>().db.clone(),
        app.handle().path().app_cache_dir(),
    );
}

fn spawn_email_report_scheduler<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Background email report scheduler ──────────────────
    let email_db = app.state::<AppState>().db.clone();
    platform_startup::spawn_daemon("email report scheduler", async move {
        crate::email_scheduler::run_scheduler_loop(email_db).await;
    });
}

fn spawn_session_cleanup_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Background session cleanup daemon (TTL expiry) ──────
    // Runs every 5 minutes to sweep expired sessions from the
    // in-memory store. Expired sessions are also caught during
    // resolve_session, so this is a safety net + memory reclaimer.
    {
        let session_store = app.state::<AppState>().session_store.clone();
        platform_startup::spawn_daemon("session cleanup", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(300), FirstTick::AfterPeriod).await;
            loop {
                interval.tick().await;
                sweep_expired_sessions(&session_store);
            }
        });
    }
}

fn spawn_kds_health_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── KDS device health monitoring daemon ──────────────────
    // Runs every 60 seconds, per store database, to:
    // 1. Mark connected devices as stale if they haven't pinged recently
    // 2. Deactivate devices that have been stale for too long (24h)
    // 3. Prune old KDS orders in terminal states (30-day retention)
    //
    // KDS orders and devices live in PER-STORE databases
    // (db_manager.open_store), not in the global identity DB
    // (`AppState.db`) — cycling only over the global DB made this
    // whole daemon a silent no-op (its target tables were always
    // empty there). Iterate the manager's open store IDs instead;
    // the connection map grows as stores are opened, so only
    // databases that actually exist are touched.
    {
        let db_manager = app.state::<AppState>().db_manager.clone();
        platform_startup::spawn_daemon("kds health monitoring", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(60), FirstTick::AfterPeriod).await;
            loop {
                interval.tick().await;
                sweep_kds_health(&db_manager);
            }
        });
    }
}

fn spawn_memo_expiry_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Memo expiry sweep daemon ───────────────────────────────
    // Runs every 5 minutes to transition published Memos past their
    // `expires_at` to `expired` — the domain's Published → Expired
    // edge — and then runs the two retention stages on the same tick:
    // ended Memos (`stopped`/`expired`) → `archived` (stamping
    // `archived_at`), and deletion of archives past the fixed 30-day
    // window (ruled 2026-09-07). The display read path already filters
    // by `expires_at`/status, so this is record hygiene: it makes
    // `expired`/`archived` live statuses rather than values that only
    // exist in the enum, keeps the partial `idx_memos_expiry`
    // (status='published') from accumulating stale rows, and enforces
    // the retention promise. Mirrors the session-cleanup and
    // KDS-retention daemons; operates on the global identity DB where
    // Memos live.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon("memo expiry sweep", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(300), FirstTick::AfterPeriod).await;
            loop {
                interval.tick().await;
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                memo_expiry_tick(&db, &now).await;
            }
        });
    }
}

fn spawn_topology_retention_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Topology revision retention (ADR #46 §4) ───────────────
    // Deflates restorable snapshots beyond the newest
    // TOPOLOGY_REVISION_RESTORABLE_KEEP per branch while keeping every
    // row's who/when/why. Shape copied from the memo expiry sweep
    // above, for two reasons that are not interchangeable:
    //
    // - `state.db` is the GLOBAL database, which is where
    //   topology_revisions lives, keyed by branch_id. The kds health
    //   loop walks per-store databases via open_store_ids() and is the
    //   wrong handle for this table.
    // - 300s is already generous for a configuration table pruned a few
    //   times a month; startup-only pruning would be worse still, since
    //   a desktop app may run for weeks without restarting.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon("topology revision retention", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(300), FirstTick::AfterPeriod).await;
            loop {
                interval.tick().await;
                match topology_revision_tick(&db).await {
                    Ok(n) if n > 0 => {
                        tracing::info!("topology revision retention: deflated {n} snapshot(s)")
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(
                        error = %e,
                        "topology revision retention sweep failed"
                    ),
                }
            }
        });
    }
}

fn spawn_audit_retention_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Audit retention sweep daemon (todo-global-saas-2.md P1) ─
    // Enforces the adopted tier schedule (Free purge-all, Plus 90d,
    // Pro 180d, Premium 1y, Enterprise 3y default) on every DB that
    // carries an audit_log table: the GLOBAL database (Memos-adjacent
    // system events, api.write entries, sale/stock/product events from
    // the module handlers) AND each open per-store database (the
    // store-scoped entries the audit screen reads). Every 15 minutes —
    // audit rows expire on day boundaries, so 5-minute sweeps would
    // buy nothing. Same std-sync Mutex discipline as the KDS health
    // daemon: the guard lives only inside a lexical block.
    //
    // Fail-closed asymmetry: an unreadable/tampered subscription row
    // SKIPS the tick (a purge triggered by corrupted data would be
    // irreversible; a skipped sweep just delays deletion to a later
    // tick), while a validly-signed Free row purges everything.
    {
        let db = app.state::<AppState>().db.clone();
        let db_manager = app.state::<AppState>().db_manager.clone();
        platform_startup::spawn_daemon("audit retention sweep", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(900), FirstTick::AfterPeriod).await;
            loop {
                interval.tick().await;
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                audit_retention_tick(&db, &db_manager, &now).await;
            }
        });
    }
}

fn spawn_trash_purge_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Staff/role trash purge daemon (90-day erasure) ─────────
    // Closes the trash retention window on schedule: expired staff are
    // anonymised and expired custom roles deleted whether or not anyone
    // ever opens a trash list (the list doors keep their own idempotent
    // sweep between ticks). Staff and roles live in the GLOBAL identity
    // DB, so this is the only handle it needs. Hourly with an immediate
    // first tick — startup sweep, then a long-running shell crosses a
    // deadline within the hour, mirroring the audit-chain daemon below.
    // Best-effort: a failed sweep only logs and retries next tick; it
    // must never brick boot.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon("trash purge sweep", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(3600), FirstTick::Immediate).await;
            // First tick fires immediately: startup sweep, then hourly.
            loop {
                interval.tick().await;
                match trash_purge_tick(&db).await {
                    Ok((users, roles)) if users > 0 || roles > 0 => tracing::info!(
                        users,
                        roles,
                        "trash purge sweep: erased expired staff/role trash entries"
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(
                        error = %e,
                        "trash purge sweep failed (retries next tick)"
                    ),
                }
            }
        });
    }
}

fn spawn_audit_chain_verification_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    // ── Audit log hash chain integrity verification daemon (P1) ──
    // Periodically walks every open DB's audit log hash chain and logs
    // a warning if tampering is detected. The `verify_audit_chain()`
    // method checks continuity (each entry's previous_hash matches the
    // prior entry's hash) and integrity (each entry's hash matches its
    // recomputed canonical SHA-256). A broken chain is critical — it
    // means the audit log has been tampered with.
    {
        let chain_db = app.state::<AppState>().db.clone();
        let chain_db_manager = app.state::<AppState>().db_manager.clone();
        platform_startup::spawn_daemon("audit chain verification", async move {
            let mut interval =
                daemon_interval(std::time::Duration::from_secs(3600), FirstTick::Immediate).await;
            // First tick fires immediately: startup verification, then hourly.
            loop {
                interval.tick().await;
                audit_chain_verify_tick(&chain_db, &chain_db_manager).await;
            }
        });
    }
}

/// One topology-retention tick: deflate restorable snapshots beyond the newest
/// `keep` per branch, leaving every row's who/when/why intact.
///
/// Split out of the daemon loop so the rule can be driven directly; the loop
/// keeps the cadence. Returns how many snapshots were deflated, or the error
/// text the loop logs and moves on from.
pub(crate) async fn topology_revision_tick(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
) -> Result<usize, String> {
    let conn = db.lock().await;
    commands::topology::cleanup_old_topology_revisions(
        &conn,
        commands::topology::TOPOLOGY_REVISION_RESTORABLE_KEEP,
    )
    .map_err(|e| e.to_string())
}

/// One staff/role trash-purge tick: erase trash entries whose retention window
/// closed. Returns `(users, roles)` erased, or the error text the loop logs.
///
/// Split out of the daemon loop for the same reason as the other ticks: the
/// sweep is the rule, the hourly cadence is the caller's.
pub(crate) async fn trash_purge_tick(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
) -> Result<(usize, usize), String> {
    let conn = db.lock().await;
    let store = kasirmu_core::db::Store::new(&conn);
    match store.purge_expired_trash() {
        Ok(counts) => Ok((counts.users, counts.roles)),
        Err(e) => Err(e.to_string()),
    }
}

/// One audit-chain verification tick over the global database and every open store.
///
/// Split out of the daemon loop for the same reason as the retention tick: the
/// rule is what matters, the cadence is the caller's. Returns how many chain
/// rows the global database checked and how many open stores answered with a
/// BROKEN chain, so a test can tell "verified and fine" from "never looked".
pub(crate) async fn audit_chain_verify_tick(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    db_manager: &platform_core::StoreDatabaseManager,
) -> (usize, usize) {
    let mut global_checked: usize = 0;
    {
        let conn = db.lock().await;
        let store = kasirmu_core::db::Store::new(&conn);
        match store.verify_audit_chain() {
            Ok(result) => {
                global_checked = result.total_checked as usize;
                if result.is_valid {
                    tracing::debug!(
                        checked = result.total_checked,
                        "audit chain verification (global): hash chain is valid"
                    );
                } else {
                    tracing::error!(
                        checked = result.total_checked,
                        broken_at_id = ?result.broken_at_id,
                        failure = ?result.failure,
                        checkpoint_present = result.checkpoint_present,
                        "CRITICAL: audit log (global) hash chain integrity check FAILED -- audit tampering detected"
                    );
                }
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "audit chain verification (global) query failed"
                );
            }
        }
    }
    let mut broken_stores = 0;
    for store_id in db_manager.open_store_ids() {
        let Ok(conn) = db_manager.open_store(&store_id) else {
            tracing::warn!(store_id, "audit chain verification: store db unavailable");
            continue;
        };
        let Ok(guard) = conn.lock() else {
            tracing::warn!(store_id, "audit chain verification: store db lock poisoned");
            continue;
        };
        let store = kasirmu_core::db::Store::new(&guard);
        match store.verify_audit_chain() {
            Ok(result) if result.is_valid => {
                tracing::debug!(
                    store_id,
                    checked = result.total_checked,
                    "audit chain verification: hash chain is valid"
                );
            }
            Ok(result) => {
                broken_stores += 1;
                tracing::error!(
                    store_id,
                    checked = result.total_checked,
                    broken_at_id = ?result.broken_at_id,
                    failure = ?result.failure,
                    checkpoint_present = result.checkpoint_present,
                    "CRITICAL: audit log hash chain integrity check FAILED -- audit tampering detected"
                );
            }
            Err(e) => {
                tracing::warn!(
                    store_id,
                    error = %e,
                    "audit chain verification query failed"
                );
            }
        }
    }
    (global_checked, broken_stores)
}
/// One audit-retention tick across the global database and every open store.
///
/// Split out of the daemon loop so the fail-closed decision and the two sweep
/// arms are reachable without waiting fifteen minutes: the caller owns the
/// cadence, this owns the rule. Returns `None` when no valid subscription row
/// could be read — a tick that must not purge anything — and otherwise the
/// rows deleted from the global database and from every open store.
pub(crate) async fn audit_retention_tick(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    db_manager: &platform_core::StoreDatabaseManager,
    now: &str,
) -> Option<(usize, usize)> {
    let tier = {
        let conn = db.lock().await;
        audit_retention_tier_for(&conn)
    };
    let Some(tier) = tier else {
        tracing::warn!(
            "audit retention sweep: no valid subscription row -- skipping tick (fail-closed)"
        );
        return None;
    };
    let mut global_deleted = 0;
    {
        let conn = db.lock().await;
        match audit_sweep_with_tier(&conn, &tier, now) {
            Ok(n) if n > 0 => {
                tracing::info!(
                    "audit retention sweep (global): deleted {n} expired audit row(s) (tier: {})",
                    tier.name()
                );
                global_deleted = n;
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(
                error = %e,
                "audit retention sweep (global) failed"
            ),
        }
    }
    let mut store_deleted = 0;
    for store_id in db_manager.open_store_ids() {
        let Ok(conn) = db_manager.open_store(&store_id) else {
            tracing::warn!(store_id, "audit retention sweep: store db unavailable");
            continue;
        };
        let Ok(guard) = conn.lock() else {
            tracing::warn!(store_id, "audit retention sweep: store db lock poisoned");
            continue;
        };
        let store = kasirmu_core::db::Store::new(&guard);
        match store.sweep_audit_retention(&tier, now) {
            Ok(n) if n > 0 => {
                tracing::info!(
                    store_id,
                    "audit retention sweep: deleted {n} expired audit row(s) (tier: {})",
                    tier.name()
                );
                store_deleted += n;
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(
                error = %e, store_id,
                "audit retention sweep failed"
            ),
        }
    }
    Some((global_deleted, store_deleted))
}

/// Resolve the tier the audit retention sweep may purge under, or
/// `None` to skip the tick entirely.
///
/// NOT fail-closed, deliberately inverted from the caps projection:
/// a missing/tampered/unreadable subscription row (`loaded ==
/// false`) projects to Free, and Free's retention window is
/// purge-everything — so handing that projection to the sweep
/// would irreversibly delete the whole audit log because a row
/// was corrupted. Skipping only delays deletion to a later tick.
/// A validly-signed Free row returns `Some(Free)` and purges, as
/// the schedule demands. `debug_upgrade` is false: the dev
/// Free-to-Premium promotion must never change a purge decision.
///
/// `loaded` alone is not enough: `tier` is the EFFECTIVE tier, and
/// the row status is the server unsigned lifecycle verdict
/// (ADR-81 D4), which can only narrow it. Every narrowing verdict
/// (paused/canceled/revoked/expired, or a paid row past its grace
/// window) projects to Free, so an effective-Free answer is not
/// evidence the merchant is on the Free schedule -- a temporary
/// pause, an abuse revocation, or a hand-edited status column
/// would otherwise authorise the purge-all sweep. The purge-all
/// tiers (no retention window) therefore require a coherent
/// `Active` state; a windowed paid tier requires a state that
/// grants entitlements (`Active`/`Grace`), which is also what
/// keeps a lapsed paid row -- effective Free under a `Grace`
/// status -- from purging. Mirrors the mobile twin in
/// `apps/mobile-tauri/src/audit_retention.rs` (0f61a9581); keep
/// the two decisions identical.
/// Resolve the retention tier from a connection, the same fail-closed rule
/// `audit_retention_tier` owns: no valid subscription row, no sweep.
pub(crate) fn audit_retention_tier_for(
    conn: &rusqlite::Connection,
) -> Option<kasirmu_core::SubscriptionTier> {
    let store = kasirmu_core::db::Store::new(conn);
    audit_retention_tier(&store)
}

/// Sweep one connection with an already-resolved tier.
///
/// Split from the daemon loop so the sweep can be driven per connection:
/// the global DB and every open store share the tier resolved once per
/// tick, but each has its own audit table.
pub(crate) fn audit_sweep_with_tier(
    conn: &rusqlite::Connection,
    tier: &kasirmu_core::SubscriptionTier,
    now: &str,
) -> Result<usize, kasirmu_core::CoreError> {
    let store = kasirmu_core::db::Store::new(conn);
    store.sweep_audit_retention(tier, now)
}

fn audit_retention_tier(store: &kasirmu_core::db::Store) -> Option<kasirmu_core::SubscriptionTier> {
    let ent = kasirmu_core::entitlements::build_entitlements(
        store,
        kasirmu_core::availability::UsageCounts::default(),
        false,
    );
    if !ent.loaded {
        return None;
    }
    let coherent = if ent.tier.audit_retention_days().is_none() {
        ent.state == kasirmu_core::subscription::SubscriptionLifecycleState::Active
    } else {
        ent.state.grants_entitlements()
    };
    coherent.then_some(ent.tier)
}

#[cfg(test)]
#[path = "setup_daemons_tests.rs"]
mod setup_daemons_tests;

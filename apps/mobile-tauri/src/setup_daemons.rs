//! Long-lived tablet daemons: session cleanup (TTL expiry), memo expiry, audit
//! retention, staff/role trash purge, audit hash-chain verification, the
//! ledger prune loop and the background sync daemon.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Invariant: each
//! daemon takes a clone of the state it needs and runs detached — nothing here
//! joins a daemon, and a panic inside one must never take the tablet shell
//! down (Android would offer the user no recovery but a reinstall).

use crate::install_sync_wakeup_hook;
use crate::state::AppState;
use std::collections::HashMap;
use std::time::Duration;
use tauri::Manager;

/// Whether a periodic daemon's first sweep runs at startup or only
/// after its first full period. Trash purge and audit-chain
/// verification sweep immediately (a tablet that was off past a
/// deadline must not wait another hour); session cleanup, memo
/// expiry and audit retention wait one period so boot is not
/// competing with sweeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirstTick {
    Immediate,
    AfterPeriod,
}

/// One periodic daemon's schedule: registry name, period and
/// first-tick timing. Named consts (rather than literals at each
/// spawn site) so the roster test can pin the exact schedule
/// `configure` wires: flipping audit-chain verification or trash
/// purge to `AfterPeriod`, stretching a period, or dropping a
/// spawn would silently weaken a protection on a tablet-only
/// deployment, and the audit-chain tick itself is log-only, so no
/// database side effect can observe its timing end to end. The
/// prune launcher (one-shot) and sync daemon (its own loop) are
/// not periodic here; the roster test pins their registration by
/// name instead.
#[derive(Clone, Copy)]
pub(crate) struct DaemonSchedule {
    pub(crate) name: &'static str,
    pub(crate) period: Duration,
    pub(crate) first: FirstTick,
}

pub(crate) const SESSION_CLEANUP_SCHEDULE: DaemonSchedule = DaemonSchedule {
    name: "tablet session cleanup",
    period: Duration::from_secs(300),
    first: FirstTick::AfterPeriod,
};
pub(crate) const MEMO_EXPIRY_SCHEDULE: DaemonSchedule = DaemonSchedule {
    name: "tablet memo expiry sweep",
    period: Duration::from_secs(300),
    first: FirstTick::AfterPeriod,
};
pub(crate) const AUDIT_RETENTION_SCHEDULE: DaemonSchedule = DaemonSchedule {
    name: "tablet audit retention sweep",
    period: Duration::from_secs(900),
    first: FirstTick::AfterPeriod,
};
pub(crate) const TRASH_PURGE_SCHEDULE: DaemonSchedule = DaemonSchedule {
    name: "tablet trash purge sweep",
    period: Duration::from_secs(3600),
    first: FirstTick::Immediate,
};
pub(crate) const AUDIT_CHAIN_SCHEDULE: DaemonSchedule = DaemonSchedule {
    name: "tablet audit chain verification",
    period: Duration::from_secs(3600),
    first: FirstTick::Immediate,
};

/// Build a daemon's tick interval.
///
/// Missed ticks are SKIPPED, never burst: a tablet asleep or in
/// Android doze stops polling for hours, and tokio's default
/// `Burst` behaviour would then fire every missed tick
/// back-to-back on wake — e.g. ~144 memo sweeps after 12 hours,
/// each taking the single database lock and starving POS commands
/// to redo work the first sweep already did. With `Skip`, exactly
/// one sweep runs promptly on wake and the cadence resumes.
pub(crate) async fn daemon_interval(period: Duration, first: FirstTick) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if matches!(first, FirstTick::AfterPeriod) {
        // Consume the immediate first tick; the caller's loop tick
        // then lands one full period after startup.
        interval.tick().await;
    }
    interval
}

/// Remove every expired session from the store, returning how many
/// were pruned. Sessions with no expiry (`expires_at: None`, the
/// documented dev-mode switch) are never pruned here.
pub(crate) fn prune_expired_sessions(
    store: &mut HashMap<String, kasirmu_core::session::SessionContext>,
) -> usize {
    let before = store.len();
    store.retain(|_, ctx| !ctx.is_expired());
    before - store.len()
}

/// One session-cleanup cycle against the shared store, returning
/// how many expired sessions were pruned. A poisoned lock is
/// recovered, never skipped: std `RwLock` poison never clears on
/// its own, so skipping would leave expired sessions in the store
/// for the process life. Pruning is a removal path and cannot
/// grant access; the poison itself is left in place so session
/// resolution keeps failing closed on the same store.
pub(crate) fn sweep_expired_sessions(
    store: &std::sync::RwLock<HashMap<String, kasirmu_core::session::SessionContext>>,
) -> usize {
    let mut guard = match store.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!(
                "session store lock poisoned; recovering guard to prune expired sessions"
            );
            poisoned.into_inner()
        }
    };
    prune_expired_sessions(&mut guard)
}

pub(crate) fn configure<R: tauri::Runtime>(
    app: &mut tauri::App<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    let app_handle = app.handle().clone();
    // ── Background session cleanup daemon (TTL expiry) ──────
    // Runs every 5 minutes to sweep expired sessions from the
    // in-memory session store.
    {
        let session_store = app.state::<AppState>().session_store.clone();
        platform_startup::spawn_daemon(SESSION_CLEANUP_SCHEDULE.name, async move {
            let mut interval = daemon_interval(
                SESSION_CLEANUP_SCHEDULE.period,
                SESSION_CLEANUP_SCHEDULE.first,
            )
            .await;
            loop {
                interval.tick().await;
                let pruned = sweep_expired_sessions(&session_store);
                if pruned > 0 {
                    tracing::info!("tablet session cleanup: pruned {pruned} expired session(s)");
                }
            }
        });
    }

    // ── Memo expiry sweep daemon ───────────────────────────────
    // Mirrors the desktop sweep: every 5 minutes, transition
    // published Memos past their `expires_at` to `expired` on the
    // global identity DB, then run the two retention stages
    // (ended → `archived` with `archived_at` stamped; deletion of
    // archives past the fixed 30-day window — ruled 2026-09-07).
    // Needed here too so a tablet-only deployment still keeps the
    // Memo status column truthful and honors the retention window.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon(MEMO_EXPIRY_SCHEDULE.name, async move {
            let mut interval =
                daemon_interval(MEMO_EXPIRY_SCHEDULE.period, MEMO_EXPIRY_SCHEDULE.first).await;
            loop {
                interval.tick().await;
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let conn = db.lock().await;
                let store = kasirmu_core::db::Store::new(&conn);
                match store.sweep_all_expired(&now) {
                    Ok(n) if n > 0 => {
                        tracing::info!("tablet memo sweep: expired {n} memo(s)")
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "tablet memo sweep failed"),
                }
                match store.sweep_ended_to_archived(&now) {
                    Ok(n) if n > 0 => {
                        tracing::info!("tablet memo sweep: archived {n} memo(s)")
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "tablet memo retention failed")
                    }
                }
                match store.sweep_expired_archives(&now, kasirmu_core::memo::RETENTION_WINDOW_DAYS)
                {
                    Ok(n) if n > 0 => {
                        tracing::info!("tablet memo sweep: deleted {n} archived memo(s)")
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "tablet memo retention delete failed")
                    }
                }
            }
        });
    }

    // ── Audit retention sweep daemon (todo-global-saas-2.md P1) ─
    // Mirrors the desktop sweep: every 15 minutes, resolve the tier
    // from the global DB and enforce the adopted schedule (Free
    // purge-all, Plus 90d, Pro 180d, Premium 1y, Enterprise 3y) on
    // it. The tablet shares ONE database (AppState.db) — there is
    // no per-store split here. A missing/tampered subscription row
    // SKIPS the tick: the fail-closed projection is Free and a
    // purge triggered by corrupted data would be irreversible.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon(AUDIT_RETENTION_SCHEDULE.name, async move {
            let mut interval = daemon_interval(
                AUDIT_RETENTION_SCHEDULE.period,
                AUDIT_RETENTION_SCHEDULE.first,
            )
            .await;
            loop {
                interval.tick().await;
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let conn = db.lock().await;
                let store = kasirmu_core::db::Store::new(&conn);
                // `audit_retention_tier` owns the inverted
                // fail-closed rule: no valid row, no sweep.
                let Some(tier) = crate::audit_retention::audit_retention_tier(&store) else {
                    tracing::warn!("tablet audit sweep: no valid subscription row — skipping tick");
                    continue;
                };
                match store.sweep_audit_retention(&tier, &now) {
                    Ok(n) if n > 0 => tracing::info!(
                        "tablet audit sweep: deleted {n} expired audit row(s) (tier: {})",
                        tier.name()
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(
                        error = %e,
                        "tablet audit retention sweep failed"
                    ),
                }
            }
        });
    }

    // ── Staff/role trash purge daemon (90-day erasure) ─────────
    // Mirrors the desktop sweep: closes the trash retention window on
    // schedule — expired staff anonymised, expired custom roles deleted
    // — whether or not anyone ever opens a trash list (the list doors
    // keep their own idempotent sweep between ticks). The tablet shares
    // ONE database (AppState.db), where staff and roles live. Hourly
    // with an immediate first tick: startup sweep, then a long-running
    // tablet crosses a deadline within the hour. Best-effort: a failed
    // sweep only logs and retries next tick; it must never brick boot.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon(TRASH_PURGE_SCHEDULE.name, async move {
            let mut interval =
                daemon_interval(TRASH_PURGE_SCHEDULE.period, TRASH_PURGE_SCHEDULE.first).await;
            // First tick fires immediately: startup sweep, then hourly.
            loop {
                interval.tick().await;
                let conn = db.lock().await;
                let store = kasirmu_core::db::Store::new(&conn);
                match store.purge_expired_trash() {
                    Ok(counts) if counts.users > 0 || counts.roles > 0 => tracing::info!(
                        users = counts.users,
                        roles = counts.roles,
                        "tablet trash purge sweep: erased expired staff/role trash entries"
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(
                        error = %e,
                        "tablet trash purge sweep failed (retries next tick)"
                    ),
                }
            }
        });
    }

    // ── Audit log hash chain integrity verification daemon (P1) ──
    // Periodically walks the audit log hash chain and logs a warning
    // if tampering is detected. The `verify_audit_chain()` method
    // checks continuity (each entry's previous_hash matches the prior
    // entry's hash) and integrity (each entry's hash matches its
    // recomputed canonical SHA-256). A broken chain is critical — it
    // means the audit log has been tampered with.
    {
        let db = app.state::<AppState>().db.clone();
        platform_startup::spawn_daemon(AUDIT_CHAIN_SCHEDULE.name, async move {
            let mut interval =
                daemon_interval(AUDIT_CHAIN_SCHEDULE.period, AUDIT_CHAIN_SCHEDULE.first).await;
            // First tick fires immediately: startup verification, then hourly.
            loop {
                interval.tick().await;
                let conn = db.lock().await;
                let store = kasirmu_core::db::Store::new(&conn);
                match store.verify_audit_chain() {
                    Ok(result) if result.is_valid => {
                        tracing::debug!(
                            checked = result.total_checked,
                            "tablet audit chain verification: hash chain is valid"
                        );
                    }
                    Ok(result) => {
                        tracing::error!(
                            checked = result.total_checked,
                            broken_at_id = ?result.broken_at_id,
                            failure = ?result.failure,
                            checkpoint_present = result.checkpoint_present,
                            "CRITICAL: tablet audit log hash chain integrity check FAILED — audit tampering detected"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "tablet audit chain verification query failed"
                        );
                    }
                }
            }
        });
    }

    // ── Background prune daemon (ADR #6 Q4 / P-1 Ledger Retention) ─
    // Mirrors the desktop sweep: archives stock movements past the
    // 90-day retention window. Nothing else on the tablet calls
    // `archive_stock_movements`, so without this a tablet-only
    // deployment grows its stock-movement ledger without bound.
    // `start_prune_task` spawns its own loop and returns, so this
    // launcher is a one-shot: registering it as a daemon would
    // report a healthy loop as exited unexpectedly on every boot.
    let prune_db = app_handle.state::<AppState>().db.clone();
    platform_startup::spawn_once("tablet prune daemon", async move {
        platform_sync::daemon::SyncDaemon::start_prune_task(prune_db);
    });

    // ── Background sync daemon ────────────────────────────────
    // The canonical platform-sync daemon, push-only: it drains the
    // GLOBAL offline queue with backoff, auth refresh, bounded
    // batching and conflict handling, and a transport failure keeps
    // items pending for the next cycle (the retired inline loop
    // terminally failed the whole batch). Pull stays disabled
    // (`AppState::new_sync_daemon`) until its own decision/soak.
    // SYNC-EW wakeups arrive via `SyncDaemon::nudge` from commands
    // and via the JNI hook below, which holds the daemon's own
    // wakeup handle; Android trim-memory reports land on the
    // daemon's shared memory-pressure gate (threshold 40, halving
    // decay — see `commands::health::notify_memory_pressure`).
    // `SyncDaemon::start` spawns its own worker loop and returns,
    // so this launcher is a one-shot like the prune launcher
    // above: registering it as a daemon marked the healthy sync
    // loop exited-unexpectedly (and dead) on every boot, masking
    // a real death in the registry. Worker liveness is the sync
    // daemon's own status, not this launcher's.
    let sync_db = app_handle.state::<AppState>().db.clone();
    install_sync_wakeup_hook(app_handle.state::<AppState>().sync_daemon.wakeup_handle());
    platform_startup::spawn_once("tablet sync daemon", async move {
        let state = app_handle.state::<AppState>();
        state.sync_daemon.start(sync_db).await;
    });

    Ok(())
}

#[cfg(test)]
#[path = "setup_daemons_tests.rs"]
mod tests;

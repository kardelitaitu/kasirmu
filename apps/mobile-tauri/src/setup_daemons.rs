//! Long-lived tablet daemons: session cleanup (TTL expiry), memo expiry, audit
//! retention, staff/role trash purge, audit hash-chain verification and the
//! background sync daemon.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Invariant: each
//! daemon takes a clone of the state it needs and runs detached — nothing here
//! joins a daemon, and a panic inside one must never take the tablet shell
//! down (Android would offer the user no recovery but a reinstall).

use crate::SYNC_WAKEUP_HOOK;
use crate::state::AppState;
use tauri::Manager;

pub(crate) fn configure(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let app_handle = app.handle().clone();
    // ── Background session cleanup daemon (TTL expiry) ──────
    // Runs every 5 minutes to sweep expired sessions from the
    // in-memory session store.
    {
        let session_store = app.state::<AppState>().session_store.clone();
        platform_startup::spawn_daemon("tablet session cleanup", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
            interval.tick().await;
            loop {
                interval.tick().await;
                let Ok(mut store) = session_store.write() else {
                    tracing::warn!("session store lock poisoned — skipping cleanup cycle");
                    continue;
                };
                let before = store.len();
                store.retain(|_, ctx| !ctx.is_expired());
                let pruned = before - store.len();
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
        let sweep_handle = app_handle.clone();
        platform_startup::spawn_daemon("tablet memo expiry sweep", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
            interval.tick().await;
            loop {
                interval.tick().await;
                let Some(state) = sweep_handle.try_state::<AppState>() else {
                    continue;
                };
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let conn = state.db.lock().await;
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
        let sweep_handle = app_handle.clone();
        platform_startup::spawn_daemon("tablet audit retention sweep", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(900));
            interval.tick().await;
            loop {
                interval.tick().await;
                let Some(state) = sweep_handle.try_state::<AppState>() else {
                    continue;
                };
                let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let conn = state.db.lock().await;
                let store = kasirmu_core::db::Store::new(&conn);
                let ent = kasirmu_core::entitlements::build_entitlements(
                    &store,
                    kasirmu_core::availability::UsageCounts::default(),
                    false,
                );
                if !ent.loaded {
                    tracing::warn!("tablet audit sweep: no valid subscription row — skipping tick");
                    continue;
                }
                match store.sweep_audit_retention(&ent.tier, &now) {
                    Ok(n) if n > 0 => tracing::info!(
                        "tablet audit sweep: deleted {n} expired audit row(s) (tier: {})",
                        ent.tier.name()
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
        let sweep_handle = app_handle.clone();
        platform_startup::spawn_daemon("tablet trash purge sweep", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
            // First tick fires immediately: startup sweep, then hourly.
            loop {
                interval.tick().await;
                let Some(state) = sweep_handle.try_state::<AppState>() else {
                    continue;
                };
                let conn = state.db.lock().await;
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
        let chain_handle = app_handle.clone();
        platform_startup::spawn_daemon("tablet audit chain verification", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
            // First tick fires immediately: startup verification, then hourly.
            loop {
                interval.tick().await;
                let Some(state) = chain_handle.try_state::<AppState>() else {
                    continue;
                };
                let conn = state.db.lock().await;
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
    let sync_db = app_handle.state::<AppState>().db.clone();
    let _ = SYNC_WAKEUP_HOOK.set(app_handle.state::<AppState>().sync_daemon.wakeup_handle());
    platform_startup::spawn_daemon("tablet sync daemon", async move {
        let state = app_handle.state::<AppState>();
        state.sync_daemon.start(sync_db).await;
    });

    Ok(())
}

//! Local REST API phase for the desktop shell — lets merchants run
//! their own scripts against a running register, over loopback and
//! (ADR-88, opt-in) the shop LAN.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Both
//! surfaces off by default, enabled via Settings → Local API, with
//! independent toggles; boot failure on either is logged and
//! surfaced in Settings, never blocking startup.
//!
//! Also spawns the ADR-89 outbound-webhook delivery daemon
//! unconditionally: endpoints are independent of the local-API
//! toggles (a merchant can push webhooks with both listeners
//! off), the first tick drains immediately on boot, and the
//! cheap registry check makes the idle tick one indexed query.

use std::path::Path;
use std::sync::Arc;

use crate::local_api::webhook_doors;
use crate::local_api::webhooks::delivery::{DeliveryError, DrainReport};
use crate::local_api::webhooks::sender::{ReqwestSender, Sender, SystemResolver};
use crate::state::AppState;
use tauri::Manager;

/// Webhook delivery poll cadence (ADR-89 D7). Capture has no
/// notify seam into this shell, so delivery latency after a sale
/// is bounded by this interval; missed ticks skip, never burst.
pub(crate) const WEBHOOK_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

/// The terminal channel's port: the LAN event forwarder binds
/// `127.0.0.1:9180` by default and runs whether or not either
/// local-API surface is enabled, so it is a third own listener a
/// webhook must never target. The number is also spelled in
/// `setup_lan::resolve_lan_bind_addr` and refused as a LAN-API
/// port in `kasirmu_local_api::lan`; no crate exports it yet.
pub(crate) const TERMINAL_CHANNEL_PORT: u16 = 9180;

/// Refusal message when a loopback port collides with another own
/// listener, `None` when the pair is clean. Shared by the set-port
/// door (refusing before persist) and persisted-port starts --
/// Settings enable and boot auto-start -- so a collision persisted
/// before the set-port refusal existed (or restored from an older
/// backup) is refused with the remedy named instead of binding
/// 9180 over the terminal channel or sharing the LAN port. The
/// configured LAN port stays reserved even while LAN is off: the
/// LAN save validates the pair either way.
pub(crate) fn loopback_port_collision(port: u16, lan_port: u16) -> Option<String> {
    if port == TERMINAL_CHANNEL_PORT {
        return Some(format!(
            "port {port} refused: it is the terminal channel's port; \
             the loopback API needs its own port"
        ));
    }
    if port == lan_port {
        return Some(format!(
            "port {port} refused: it is the configured LAN API port; \
             change the LAN port in Settings first, or choose another \
             loopback port"
        ));
    }
    None
}

/// Assemble the own-ports refusal set: order-preserving, each
/// port once. A configured port can collide with another entry
/// (loopback set onto the LAN or terminal-channel port), and
/// both running handles can share a port number on different
/// bind addresses, so every construction dedupes through here.
pub(crate) fn merge_own_ports(ports: impl IntoIterator<Item = u16>) -> Vec<u16> {
    let mut merged: Vec<u16> = Vec::new();
    for port in ports {
        if !merged.contains(&port) {
            merged.push(port);
        }
    }
    merged
}

/// One webhook tick outcome: per-store drain reports, None on cheap skip.
pub(crate) type WebhookTickOutcome =
    Result<Option<Vec<(String, Result<DrainReport, DeliveryError>)>>, String>;

/// One webhook daemon tick, drivable without Tauri. Opens a
/// dedicated global connection (never the shell's `state.db`
/// lock, which must not be held across a network send), cheap-
/// skips when no endpoints are registered anywhere, else opens
/// every registered store DB — an unopenable store logs and
/// skips, the others still drain — and drains with the
/// configured loopback+LAN own-ports (plus any running-handle
/// ports the caller supplies) and the licence pause verdict.
/// `None` is the cheap skip.
pub(crate) async fn webhook_daemon_tick<S: Sender + 'static>(
    global_db_path: &Path,
    db_manager: &platform_core::StoreDatabaseManager,
    sender: Arc<S>,
    extra_own_ports: Vec<u16>,
) -> WebhookTickOutcome {
    let global = crate::local_api::open_global_connection(global_db_path)?;
    if !webhook_doors::webhook_registry_has_endpoints(&global).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let store_ids = webhook_doors::registered_store_ids(&global).map_err(|e| e.to_string())?;
    let own_ports = merge_own_ports(
        [
            crate::local_api::resolve_port(&global).unwrap_or(crate::local_api::DEFAULT_PORT),
            crate::local_api::lan::read_lan_settings(&global)
                .map(|s| s.port)
                .unwrap_or(crate::local_api::DEFAULT_LAN_PORT),
            TERMINAL_CHANNEL_PORT,
        ]
        .into_iter()
        .chain(extra_own_ports),
    );
    let ent_state = {
        let store = kasirmu_core::db::Store::new(&global);
        kasirmu_core::entitlements::build_entitlements(
            &store,
            kasirmu_core::availability::UsageCounts::default(),
            true,
        )
        .state
    };
    let cfg = webhook_doors::drain_config(own_ports, &ent_state);
    let mut stores = Vec::new();
    for store_id in &store_ids {
        match crate::local_api::open_store_connection(db_manager, store_id) {
            Ok((conn, _path)) => stores.push((store_id.clone(), conn)),
            Err(e) => {
                tracing::warn!(error = %e, store_id, "webhook daemon: store db unavailable; skipping store");
            }
        }
    }
    webhook_doors::drain_webhook_tick_on_thread(global, stores, sender, cfg, chrono::Utc::now())
        .await
        .map_err(|e| e.to_string())
}

/// Spawn the webhook delivery daemon: immediate first drain on
/// boot (a reopened till delivers its backlog promptly, D7),
/// then every [`WEBHOOK_POLL_INTERVAL`] with missed ticks
/// skipped. Detached like every shell daemon — there is no
/// clean-shutdown hook to join it on; a send interrupted by
/// process exit is reclaimed by its lease on next boot.
/// Ports of the loopback and LAN servers while they are RUNNING.
///
/// They join the configured own-ports refusal set: a handle bound to a
/// port the persisted setting does not name (port 0 or a restart race
/// divergence) is still OUR server, so a webhook aimed at it must be
/// refused as a self-loop. Split from the spawn so the projection can
/// be driven without a real listener.
async fn webhook_running_ports(state: &AppState) -> Vec<u16> {
    let loopback = state.local_api.lock().await.as_ref().map(|h| h.port);
    let lan = state.local_api_lan.lock().await.as_ref().map(|h| h.port);
    running_own_ports(loopback, lan)
}

/// Project the two running handles' bound ports into the refusal
/// set, loopback first. The surfaces toggle independently
/// (ADR-88 D2), so a LAN-only till still contributes its LAN port;
/// split from the handle reads because a `LanApiHandle` cannot be
/// fabricated in a test (private fields, real bind + identity),
/// which left the LAN arm unpinned. Duplicates are kept here and
/// deduped by [`merge_own_ports`] where the set is assembled.
fn running_own_ports(loopback: Option<u16>, lan: Option<u16>) -> Vec<u16> {
    [loopback, lan].into_iter().flatten().collect()
}

fn spawn_webhook_daemon<R: tauri::Runtime>(app: &tauri::App<R>) {
    let state = app.state::<AppState>();
    let db_path = state.db_path.clone();
    let db_manager = state.db_manager.clone();
    let app_handle = app.handle().clone();
    platform_startup::spawn_daemon("webhook delivery", async move {
        let sender = Arc::new(ReqwestSender::new(SystemResolver));
        let mut interval = crate::setup_daemons::daemon_interval(
            WEBHOOK_POLL_INTERVAL,
            crate::setup_daemons::FirstTick::Immediate,
        )
        .await;
        loop {
            interval.tick().await;
            let extra_ports = webhook_running_ports(&app_handle.state::<AppState>()).await;
            let outcome =
                webhook_daemon_tick(&db_path, &db_manager, Arc::clone(&sender), extra_ports).await;
            log_webhook_tick_outcome(outcome);
        }
    });
}

/// Log one webhook daemon tick.
///
/// Split from the spawn so the quiet paths are visible in a test: a
/// tick with no registered endpoints logs nothing (the cheap skip is
/// the common case on a till that never configured a webhook), a
/// store that failed logs a warning and the others still report, and
/// a store whose drain touched nothing stays quiet rather than
/// printing a zero row every fifteen seconds.
fn log_webhook_tick_outcome(outcome: WebhookTickOutcome) {
    match outcome {
        Ok(None) => {}
        Ok(Some(reports)) => {
            for (store_id, report) in reports {
                match report {
                    Ok(report)
                        if report.materialised > 0
                            || report.claimed > 0
                            || report.dead_lettered > 0
                            || report.cancelled > 0 =>
                    {
                        tracing::info!(
                            store_id,
                            materialised = report.materialised,
                            claimed = report.claimed,
                            delivered = report.delivered,
                            failed = report.failed,
                            dead_lettered = report.dead_lettered,
                            cancelled = report.cancelled,
                            "webhook delivery tick"
                        );
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            store_id,
                            "webhook delivery tick failed for store; others continue"
                        );
                    }
                }
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "webhook delivery tick failed; retrying next poll");
        }
    }
}

/// Decide which image directory the local API server may serve and
/// write. A relative, empty or "." app cache resolution is refused:
/// the server would otherwise serve and write product images under
/// the launch CWD instead of the per-user app cache. Split from the
/// `AppHandle` lookup so the refusal paths are testable without
/// mocking Tauri; mirrors `state::resolve_app_data_dir`. Shared by
/// the boot auto-start below and the Settings toggle commands
/// (`commands::local_api::image_dir_for`) so both doors refuse alike.
pub(crate) fn resolve_local_api_image_dir<E: std::fmt::Display>(
    resolved: Result<std::path::PathBuf, E>,
) -> Result<std::path::PathBuf, String> {
    match resolved {
        Ok(dir) if dir.is_absolute() => Ok(dir.join("images")),
        Ok(dir) => Err(format!(
            "app cache dir {dir:?} is not absolute; refusing to serve or write images relative to the launch CWD"
        )),
        Err(e) => Err(format!("resolving app cache dir: {e}")),
    }
}

/// Decide whether a LAN boot failure that bypasses
/// `boot_start_lan` (the image-dir resolution above) may land in
/// `local_api_lan_last_error`. It must mirror that door's silent
/// skips: a disabled LAN (this task also spawns for a loopback-only
/// boot, and a disable queued behind the op lock must win) and an
/// already-running LAN (a concurrent Settings enable won the race)
/// surface nothing. `None` intent means the settings read itself
/// failed, so LAN may be enabled and the failure still surfaces,
/// as `boot_start_lan` does for an unreadable settings row.
fn lan_boot_error_to_surface(
    lan_enabled: Option<bool>,
    lan_running: bool,
    error: String,
) -> Option<String> {
    if lan_running || lan_enabled == Some(false) {
        None
    } else {
        Some(error)
    }
}

/// Infallible by construction: a bind failure is logged and
/// surfaced in Settings status, never failing the boot -- so
/// this returns `()` instead of a `Result` that is always `Ok`.
/// Generic over the runtime so tests can drive the real body
/// on a mock app.
pub(crate) fn configure<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    // ── Outbound webhook delivery daemon (ADR-89 D7) ──
    // Unconditional: independent of both listener toggles.
    spawn_webhook_daemon(app);

    // ── Local REST API servers (loopback + LAN, default off) ──
    // Auto-start each surface when the merchant enabled it in
    // Settings (`local_api.enabled` / `local_api.lan_enabled`).
    // The toggles are independent (ADR-88 D2): LAN starts even
    // when loopback is off, and vice versa. A bind failure is
    // logged and surfaced in Settings status — never blocks boot.
    {
        let (loopback_at_boot, lan_at_boot) = {
            let state = app.state::<AppState>();
            let db_guard = state.db.blocking_lock();
            boot_local_api_intents(&db_guard)
        };
        if loopback_at_boot || lan_at_boot {
            let app_handle = app.handle().clone();
            // One-shot launcher, not a daemon: it binds the enabled
            // surfaces, stores their handles on the state, and
            // returns -- the servers live in those handles. As a
            // daemon it reported "local API server exited
            // unexpectedly" on every auto-starting boot and put a
            // healthy listener in the registry dead set.
            platform_startup::spawn_once("local API server", async move {
                let state = app_handle.state::<AppState>();
                let image_dir = resolve_local_api_image_dir(app_handle.path().app_cache_dir());
                autostart_local_api_surfaces(&state, image_dir).await;
            });
        }
    }
}

/// Read the two independent auto-start intents off the global
/// database. A settings read that fails is logged and answers
/// `false`: boot never blocks on an unreadable toggle, and the
/// Settings page shows the same state the boot used.
pub(crate) fn boot_local_api_intents(db: &rusqlite::Connection) -> (bool, bool) {
    let loopback = crate::local_api::is_enabled(db).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "local API auto-start: cannot read local_api.enabled");
        false
    });
    let lan = crate::local_api::lan::read_lan_settings(db)
        .map(|s| s.enabled)
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "LAN auto-start: cannot read LAN settings");
            false
        });
    (loopback, lan)
}

/// Auto-start whichever surface the merchant left enabled.
///
/// Serializes with the Settings toggles (review HIGH-2) and re-reads
/// the settings UNDER the op lock: a disable that landed while the
/// boot task queued must win, and a concurrent enable that already
/// bound must not be raced. One acquisition covers both surfaces.
/// `image_dir` is the already-resolved app cache; its `Err` arm is
/// the only way a boot failure reaches Settings without
/// `boot_start_lan` deciding first, so that arm re-reads the LAN
/// intent and mirrors the door's silent skips.
pub(crate) async fn autostart_local_api_surfaces(
    state: &AppState,
    image_dir: Result<std::path::PathBuf, String>,
) {
    let _op = state.local_api_op.lock().await;

    // Loopback surface.
    if state.local_api.lock().await.is_none() {
        let still_enabled = {
            let db = state.db.lock().await;
            crate::local_api::is_enabled(&db).unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "local API auto-start: cannot re-read the enabled flag"
                );
                false
            })
        };
        if still_enabled {
            match &image_dir {
                Ok(dir) => {
                    // Same code path as the Settings toggle — no
                    // parallel logic.
                    if let Err(e) =
                        crate::commands::local_api::start_and_store(state, dir.clone(), 0).await
                    {
                        tracing::warn!(
                            error = %e,
                            "local API auto-start failed — enable it again in Settings"
                        );
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "local API auto-start: cannot resolve app cache dir"
                    );
                }
            }
        }
    }

    // LAN surface (ADR-88): decision + failure surfacing live in
    // the LAN lifecycle module.
    match image_dir {
        Ok(dir) => {
            crate::commands::local_api_lan::boot_start_lan(state, dir).await;
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "LAN auto-start: cannot resolve app cache dir"
            );
            // Re-read intent under the op lock, like the loopback
            // arm and boot_start_lan: only a LAN that should have
            // started may carry this failure in Settings.
            let lan_enabled = {
                let db = state.db.lock().await;
                crate::local_api::lan::read_lan_settings(&db)
                    .map(|s| s.enabled)
                    .ok()
            };
            let lan_running = state.local_api_lan.lock().await.is_some();
            if let Some(e) = lan_boot_error_to_surface(lan_enabled, lan_running, e) {
                *state.local_api_lan_last_error.lock().await = Some(e);
            }
        }
    }
}

#[cfg(test)]
#[path = "setup_local_api_tests.rs"]
mod setup_local_api_tests;

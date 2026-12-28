//! Loopback local REST API phase for the desktop shell — lets merchants run
//! their own scripts against a running register.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Off by default;
//! enabled via Settings → Local API. Invariant: it binds loopback only and
//! inherits the scoped permission gate from `local_api`.

use crate::state::AppState;
use tauri::Manager;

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

pub(crate) fn configure(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // ── Local REST API server (loopback, default off) ─────────
    // Auto-start when the merchant enabled it in Settings
    // (`local_api.enabled = "1"`). A bind failure (port taken)
    // is logged and skipped — the Settings toggle retries on
    // demand. Loopback-only: LAN exposure is out of scope for
    // this surface (docs/guides/EXTENDING.md §10).
    {
        let enabled_at_boot = {
            let state = app.state::<AppState>();
            let db_guard = state.db.blocking_lock();
            crate::local_api::is_enabled(&db_guard).unwrap_or_else(|e| {
                        tracing::warn!(error = %e, "local API auto-start: cannot read {}", "local_api.enabled");
                        false
                    })
        };
        if enabled_at_boot {
            let app_handle = app.handle().clone();
            platform_startup::spawn_daemon("local API server", async move {
                let state = app_handle.state::<AppState>();
                // Serialize with the Settings toggles (review
                // HIGH-2) and re-read the setting UNDER the op
                // lock: a disable that landed while we queued
                // must win, and a concurrent enable that already
                // bound must not be raced.
                let _op = state.local_api_op.lock().await;
                if state.local_api.lock().await.is_some() {
                    return; // the toggle path won the race
                }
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
                if !still_enabled {
                    return; // disabled while we queued for the lock
                }
                let image_dir = match resolve_local_api_image_dir(app_handle.path().app_cache_dir())
                {
                    Ok(dir) => dir,
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "local API auto-start: cannot resolve app cache dir"
                        );
                        return;
                    }
                };
                // Same code path as the Settings toggle (secret
                // generation, store resolution, bind, slot
                // store) — no parallel logic to drift apart.
                if let Err(e) =
                    crate::commands::local_api::start_and_store(&state, image_dir, 0).await
                {
                    tracing::warn!(
                        error = %e,
                        "local API auto-start failed — enable it again in Settings"
                    );
                }
            });
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "setup_local_api_tests.rs"]
mod setup_local_api_tests;

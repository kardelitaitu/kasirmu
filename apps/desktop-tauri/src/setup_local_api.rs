//! Local REST API phase for the desktop shell — lets merchants run
//! their own scripts against a running register, over loopback and
//! (ADR-88, opt-in) the shop LAN.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Both
//! surfaces off by default, enabled via Settings → Local API, with
//! independent toggles; boot failure on either is logged and
//! surfaced in Settings, never blocking startup.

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
            let loopback = crate::local_api::is_enabled(&db_guard).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "local API auto-start: cannot read local_api.enabled");
                false
            });
            let lan = crate::local_api::lan::read_lan_settings(&db_guard)
                .map(|s| s.enabled)
                .unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "LAN auto-start: cannot read LAN settings");
                    false
                });
            (loopback, lan)
        };
        if loopback_at_boot || lan_at_boot {
            let app_handle = app.handle().clone();
            platform_startup::spawn_daemon("local API server", async move {
                let state = app_handle.state::<AppState>();
                // Serialize with the Settings toggles (review
                // HIGH-2) and re-read settings UNDER the op lock:
                // a disable that landed while we queued must win,
                // and a concurrent enable that already bound must
                // not be raced. One lock acquisition covers both
                // surfaces.
                let _op = state.local_api_op.lock().await;
                let image_dir = resolve_local_api_image_dir(app_handle.path().app_cache_dir());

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
                                // Same code path as the Settings
                                // toggle — no parallel logic.
                                if let Err(e) = crate::commands::local_api::start_and_store(
                                    &state,
                                    dir.clone(),
                                    0,
                                )
                                .await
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

                // LAN surface (ADR-88): decision + failure
                // surfacing live in the LAN lifecycle module.
                match image_dir {
                    Ok(dir) => {
                        crate::commands::local_api_lan::boot_start_lan(&state, dir).await;
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "LAN auto-start: cannot resolve app cache dir"
                        );
                        *state.local_api_lan_last_error.lock().await = Some(e);
                    }
                }
            });
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "setup_local_api_tests.rs"]
mod setup_local_api_tests;

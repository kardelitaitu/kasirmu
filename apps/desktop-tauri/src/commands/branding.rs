//! Brand / white-label Tauri commands.
//!
//! Exposes brand settings (primary colour, logo path, location name) to the
//! front-end and provides a file-picker for the logo image.

// Wave F: eight bodies moved to kasirmu_bridge::branding. pick_logo_file and
// pick_logo_file_scoped keep their full bodies here, byte-identical: the
// tauri_plugin_dialog blocking pick takes a Rust closure callback and
// BridgeCtx carries no dialog seam — inventing one is a parked owner
// decision, so this follows the browser.rs open_in_browser precedent. The
// app-data directory threaded to the two logo-set bridge fns is resolved
// here (app_handle.path() is tauri-only); it is NOT the ctx media_cache_dir
// (settings.rs module-doc rationale).

#[allow(unused_imports)] // sibling branding_tests.rs depends on it
use std::path::{Path, PathBuf};

use tauri::Manager;
use tauri::State;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;
use kasirmu_core::permissions;

pub use kasirmu_bridge::branding::{ALLOWED_LOGO_EXTENSIONS, BrandSettingsDto};

/// Load all brand settings resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_brand_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<BrandSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::branding::get_brand_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Load brand settings from the primary location **without a session**.
///
/// Pre-auth IPC surface for the lock/login screen, which shows the location
/// name, logo, and brand colour before any user is signed in. Branding is
/// non-sensitive and location-wide, so the primary location is the correct
/// source when no session scope exists yet.
#[tauri::command]
#[specta::specta]
pub async fn get_brand_settings(state: State<'_, AppState>) -> Result<BrandSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::branding::get_brand_settings(&ctx)
        .await
        .map_err(Into::into)
}

/// Ask the injected picker for an image path, or `None` when the operator
/// cancels. The picker is carried on [`AppState`] (see `state::LogoPicker`):
/// the dialog plugin needs a real `AppHandle`, which a mock runtime cannot
/// build, so the door's own logic — permission gate, cancel, dispatch failure —
/// is drivable only through the injected closure.
async fn pick_logo_file(state: &AppState) -> Result<Option<String>, AppError> {
    let picker = state.logo_picker.clone().ok_or_else(|| {
        AppError::Internal(
            "no native file picker is available in this runtime; the branding logo \
             door needs the dialog plugin"
                .into(),
        )
    })?;
    (picker)().await.map_err(AppError::Internal)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Set the primary brand colour resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn set_brand_primary_colour_scoped(
    colour: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::branding::set_brand_primary_colour_scoped(&ctx, &colour, &session_token)
        .await
        .map_err(Into::into)
}

/// Set the brand store display name resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn set_brand_store_name_scoped(
    name: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::branding::set_brand_store_name_scoped(&ctx, &name, &session_token)
        .await
        .map_err(Into::into)
}

/// Set the brand logo path (scoped — two-phase db access).
#[tauri::command]
#[specta::specta]
pub async fn set_brand_logo_path_scoped(
    path: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    let app_data = logo_app_data(
        state
            .app
            .as_ref()
            .map(|app_handle| app_handle.path().app_data_dir().map_err(|e| e.to_string())),
    );
    kasirmu_bridge::branding::set_brand_logo_path_scoped(&ctx, &path, &session_token, app_data)
        .await
        .map_err(Into::into)
}

/// Pick a logo file (SETTINGS_EDIT).
#[tauri::command]
#[specta::specta]
pub async fn pick_logo_file_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    pick_logo_file(&state).await
}

/// Decide which app data directory may contain the brand logo. A
/// non-absolute resolution (empty, `.`, relative) must refuse: the
/// bridge validator canonicalises both sides, so a relative app
/// data dir would resolve under the launch CWD and containment
/// would widen to that subtree -- a logo planted there could be
/// persisted and later rendered. Split from the `AppHandle` lookup
/// so the refusal is testable without mocking Tauri; a failed
/// resolution and the no-handle case pass through untouched, the
/// bridge owns those refusals (and the empty-path clear).
fn logo_app_data(resolved: Option<Result<PathBuf, String>>) -> Option<Result<PathBuf, String>> {
    resolved.map(|dir| dir.and_then(|dir| crate::state::resolve_app_data_dir(Ok::<_, String>(dir))))
}

#[cfg(test)]
#[path = "branding_tests.rs"]
mod tests;

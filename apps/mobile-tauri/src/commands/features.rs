//! Feature flag management Tauri commands.
//!
//! Exposes `list_all_features` (every feature with enabled status and metadata),
//! `set_feature` (toggle one flag with automatic dependency resolution) and the
//! bulk path, which the front-end's Feature Toggle screen (Settings → Features)
//! consumes so users can enable/disable capabilities after the Setup Wizard.
//!
//! Wave F parity: the command bodies live in `kasirmu_bridge::features`. This
//! file keeps the tauri-facing shims (headers byte-identical) and the DTO
//! re-exports that `features_tests.rs` reaches through `use super::*`. Until
//! 2026-12-23 the tablet carried its own copies of every body — a second
//! dependency-resolution order and a second bulk transaction — which are now
//! deleted rather than repaired.

use tauri::State;
use tauri::command;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::features::{
    FeatureDto, ListAllFeaturesResult, SetFeatureArgs, SetFeatureResult, SetFeaturesBulkArgs,
    all_feature_metadata,
};

/// Fetch every known feature with its current enabled status, metadata, and
/// dependency information.
///
/// The front-end renders this into the Feature Toggle screen.
#[command]
#[specta::specta]
pub async fn list_all_features(
    state: State<'_, AppState>,
) -> Result<ListAllFeaturesResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::features::list_all_features(&ctx)
        .await
        .map_err(Into::into)
}

/// Enable or disable multiple feature flags atomically in a single SQLite
/// transaction.
///
/// Unlike `set_feature`, this bulk operation executes all changes in ONE
/// transaction, does NOT run kernel module lifecycle (use `set_feature` for
/// module-backed features that need start/stop), and does NOT cascade
/// auto-enable dependencies.
#[command]
#[specta::specta]
pub async fn set_features_bulk(
    session_token: String,
    args: SetFeaturesBulkArgs,
    state: State<'_, AppState>,
) -> Result<ListAllFeaturesResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::features::set_features_bulk(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Enable or disable a single feature flag.
///
/// When enabling, all required dependencies are automatically enabled as well;
/// when disabling, only the specified feature is turned off (dependents are NOT
/// cascaded — the UI must handle that). When the feature corresponds to a
/// registered kernel module, the module is started (enable) or stopped
/// (disable); module lifecycle failures are logged but do not prevent the
/// toggle from persisting.
#[command]
#[specta::specta]
pub async fn set_feature(
    session_token: String,
    args: SetFeatureArgs,
    state: State<'_, AppState>,
) -> Result<SetFeatureResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::features::set_feature(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of [`list_all_features`].
#[command]
#[specta::specta]
pub async fn list_all_features_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<ListAllFeaturesResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::features::list_all_features_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "features_tests.rs"]
mod tests;

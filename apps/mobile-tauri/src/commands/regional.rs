//! Regional-configuration commands (slices 2–3 of the saas-2 design slice
//! queue) — tablet twin.
//!
//! All three doors delegate to `kasirmu_bridge::regional`, the same
//! bodies the desktop shell delegates to: the reads gate
//! `SETTINGS_READ` on the session; the write gates `SETTINGS_EDIT`
//! plus the ADR #47 location-resource check on the named
//! `location_id`, so a caller whose assignment covers a different
//! location cannot rewrite this location's locale/timezone/currency.
//!
//! The write was the holdout: it gated on the session alone here
//! while the bridge twin layered the ADR #47 check on top, so
//! adopting the bridge body is a gating change and landed in its own
//! commit (red-first: an out-of-assignment location write succeeded
//! before, and is refused now). The two reads were statement- and
//! gate-identical to their bridge twins, so delegating them in the
//! same slice is pure extraction. The write payload lives with the
//! bridge bodies and is re-exported so the command signatures and
//! the sibling tests keep resolving it at this path.
//!
//! Wire contract: the core `RegionalConfig` is returned **as-is** — its
//! fields are documented "serialized as snake_case so the IPC DTOs of later
//! slices reuse these names verbatim" (`kasirmu_core::regional`), so there is no
//! shell-side mirror DTO to drift. `ConfigScope` rides along with its
//! serde names ("location", "legal_entity", "organization", "built_in").

use tauri::State;

// Retained for the sibling test module, which reaches it through
// `use super::*`; the command bodies no longer name it.
#[allow(unused_imports)]
use kasirmu_core::Store;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::regional::SetRegionalConfig;

/// Read the effective regional configuration for one location of the
/// session's store (regional slice 2, saas-2 design slice queue #2).
///
/// Gates `settings:read` in the bridge body and walks Location →
/// Legal Entity → Organization in core. The location id is explicit
/// — the caller knows which location it is asking about (primary via
/// `get_primary_location_scoped`, or the inspector's selection) — so
/// a read can never silently answer for a different location than
/// the caller meant. An unknown location is a typed
/// `CoreErrorKind::NotFound` — the walk refuses to invent defaults for a
/// typo'd id.
#[tauri::command]
#[specta::specta]
pub async fn get_regional_config_scoped(
    location_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::RegionalConfig, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::regional::get_scoped(&ctx, &session_token, &location_id)
        .await
        .map_err(Into::into)
}

/// Write the regional configuration for one location of the session's
/// store (regional slice 3).
///
/// Gates `settings:edit` plus the ADR #47 location-resource check on
/// `location_id`, in the bridge body. All validation happens in
/// core — `Store::update_regional_config_for_location` enforces the
/// ADR #48 timezone contract (the three Indonesian IANA presets or
/// the legacy `UTC` sentinel), ISO-4217 currency shape, BCP-47
/// locale shape and ISO-3166 country shape, inside the same
/// transaction that writes the row. An empty string on any axis
/// means "clear it, inherit from the scope above".
///
/// Returns the freshly resolved effective config (read-after-write
/// on the same connection) so the card can re-render provenance
/// without a second round-trip.
#[tauri::command]
#[specta::specta]
pub async fn set_regional_config_scoped(
    location_id: String,
    config: SetRegionalConfig,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::RegionalConfig, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::regional::set_scoped(&ctx, &session_token, &location_id, &config)
        .await
        .map_err(Into::into)
}

/// Load the compiled, locked market profile for one location.
///
/// Gates `settings:read` in the bridge body and loads the active
/// profile from core in a single read pass.
#[tauri::command]
#[specta::specta]
pub async fn get_active_market_profile_scoped(
    location_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::ActiveMarketProfile, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::regional::get_active_market_profile(&ctx, &session_token, &location_id)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "regional_tests.rs"]
mod tests;

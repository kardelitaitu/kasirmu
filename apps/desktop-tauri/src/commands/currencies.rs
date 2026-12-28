//! Currency lookups and the default-currency setting for the front-end.
//!
//! R2 Phase 3 moved these reads onto [`modules_currency::repository::CurrencyRepository`]
//! directly, and `CurrencyDto` now comes from [`modules_currency::commands`].
//!
//! What the shell registers is `currency_info`, `get_default_currency`,
//! and the session-scoped default-currency pair. The dead session-scoped
//! `currency_info` twin was retired in gate-debt slice 3 (no production
//! caller on either shell; the unscoped pure lookup is the live door).
//! The unscoped
//! `set_default_currency` was retired on 2026-12-24
//! (`CURRENCY-DOORS-WITHOUT-A-SESSION-01`): it took no session and checked no
//! permission while its `_scoped` twin requires `SETTINGS_EDIT`, and nothing
//! pre-session ever called the write. The unscoped
//! `list_currencies` this paragraph used to name was retired on 2026-09-16 (T19): it was
//! registered in neither shell, unnamed by UI code and uncalled by any Rust here, so the
//! only reader left with that name is the dev-mock alias that seeds `list_currencies_scoped`.
//!
//! Wave A / S4: the bodies now live in the headless `kasirmu_bridge::currency`
//! module. Each `#[tauri::command]` below keeps its exact name, parameter list
//! and `Result<_, AppError>` return so the registered IPC surface and the
//! serialized error shape never move; it borrows a `BridgeCtx` from
//! `AppState`, calls the bridge, and maps `BridgeError` back to `AppError`
//! variant-for-variant. The two DTOs defined here moved with the bodies and are
//! re-exported for the sibling shim tests. `currency_info` and
//! `get_default_currency` still take no session — the bridge reads the GLOBAL
//! database for them, as before; `list_currencies_scoped` additionally gates
//! in this wrapper (see its doc comment).

use tauri::State;

use kasirmu_core::permissions;
use modules_currency::commands::CurrencyDto;

use crate::{commands::authz::require_permission_for_session, error::AppError, state::AppState};

pub use kasirmu_bridge::currency::{CurrencyInfo, SetDefaultCurrencyArgs};

#[tauri::command]
#[specta::specta]
/// Currency info.
pub async fn currency_info(code: String) -> Result<CurrencyInfo, AppError> {
    kasirmu_bridge::currency::currency_info(&code).map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// List currencies resolved from a session token. ADR #7.
///
/// Requires `SALES_PROCESS` (payment UI, Staff) or `SETTINGS_READ`
/// (settings screens, Manager/Admin/Auditor): every preset holds at
/// least one, so no legitimate caller loses the catalogue, and a
/// session holding neither no longer reads it on session alone. The
/// bridge twin is ungated (`ungated-ok: documented split`), so the
/// gate is enforced here rather than via delegation; the tablet
/// wrapper still delegates ungated and owes the same gate.
pub async fn list_currencies_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<CurrencyDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    if require_permission_for_session(&state, &session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    }
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::list_currencies_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// Get default currency.
pub async fn get_default_currency(state: State<'_, AppState>) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::get_default_currency(&ctx)
        .await
        .map_err(Into::into)
}

// ── Scoped variants (CUR-03) ─────────────────────────────────────────
//
// The default-currency commands above operate on the global database and
// are kept only as compatibility wrappers for single-store deployments.
// Scoped variants resolve the store from the session token and enforce
// `SETTINGS_READ` / `SETTINGS_EDIT` on the backend, so multi-store
// deployments cannot read or mutate another store's currency setting.
// The gate now runs inside the bridge, in the same order as before.

/// Get the default currency in the store resolved from a session token. ADR #7.
///
/// CUR-03: resolves the store from the session and enforces
/// `SETTINGS_READ` on the backend.
#[tauri::command]
#[specta::specta]
pub async fn get_default_currency_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::get_default_currency_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set the default currency in the store resolved from a session token. ADR #7.
///
/// CUR-03: resolves the store from the session and enforces
/// `SETTINGS_EDIT` on the backend. Validates the code is a well-formed
/// ISO-4217 code before persisting (mirror of the exchange-rate path).
#[tauri::command]
#[specta::specta]
pub async fn set_default_currency_scoped(
    session_token: String,
    args: SetDefaultCurrencyArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::set_default_currency_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "currencies_shim_tests.rs"]
mod shim_tests;

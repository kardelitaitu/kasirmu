//! Currency lookups and the default-currency setting for the front-end.
//!
//! Wave A / S4 parity: the bodies live in the headless `kasirmu_bridge::currency`
//! module and this file keeps only the IPC shape — the same arrangement the
//! desktop shell has used since that wave. Until 2026-12-23 the tablet carried
//! its own copy of every body (a second permission order, a second DTO) while
//! the desktop delegated; the copies are deleted rather than repaired, so the
//! two shells cannot answer a currency question differently again.
//!
//! Each `#[tauri::command]` keeps its exact name, parameter list and
//! `Result<_, AppError>` return, so the registered IPC surface and the
//! serialized error shape never moved. The four legacy commands still take no
//! session; the bridge reads the GLOBAL database for them, as before.
//!
//! `CurrencyDto` comes from [`modules_currency::commands`]; `CurrencyInfo` and
//! `SetDefaultCurrencyArgs` are re-exported so `use super::*` in
//! `currencies_tests.rs` still resolves them.

use tauri::State;
use tauri::command;

use kasirmu_core::permissions;
use modules_currency::commands::CurrencyDto;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::currency::{CurrencyInfo, SetDefaultCurrencyArgs};

#[command]
#[specta::specta]
/// Currency info.
pub async fn currency_info(code: String) -> Result<CurrencyInfo, AppError> {
    kasirmu_bridge::currency::currency_info(&code).map_err(Into::into)
}

#[command]
#[specta::specta]
/// List currencies resolved from a session token. ADR #7.
///
/// Requires `SALES_PROCESS` (payment UI, Staff) or `SETTINGS_READ`
/// (settings screens, Manager/Admin/Auditor): every preset holds at
/// least one, so no legitimate caller loses the catalogue, and a
/// session holding neither no longer reads it on session alone. The
/// bridge twin is ungated (`ungated-ok: documented split`), so the
/// gate is enforced here rather than via delegation, mirroring the
/// desktop wrapper.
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

#[command]
#[specta::specta]
/// Get default currency.
pub async fn get_default_currency(state: State<'_, AppState>) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::get_default_currency(&ctx)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Get the default currency in the store resolved from a session token. ADR #7.
pub async fn get_default_currency_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::get_default_currency_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Set the default currency in the store resolved from a session token. ADR #7.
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
#[path = "currencies_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "currencies_shim_tests.rs"]
mod shim_tests;

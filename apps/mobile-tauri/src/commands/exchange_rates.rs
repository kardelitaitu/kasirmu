//! Exchange rate commands.
//!
//! Wave A / S4 parity: the handler bodies live in the headless
//! `kasirmu_bridge::currency` module and this file keeps only the IPC shape —
//! the arrangement the desktop shell has used since that wave. Until
//! 2026-12-23 the tablet carried its own copies of every body (a second
//! permission order, a second effective-date rule); the copies are deleted
//! rather than repaired, so the two shells cannot answer a rate question
//! differently again.
//!
//! `validate_create_rate_args` stays here as an `AppError`-returning adapter
//! over the bridge validator, because `exchange_rates_tests.rs` calls it
//! directly and matches on `AppError::Invalid`.

use tauri::State;
use tauri::command;

use modules_currency::commands::{CreateExchangeRateArgs, ExchangeRateDto};

use crate::error::AppError;
use crate::state::AppState;

/// Shared validation for exchange-rate creation (CUR-05), used by both the
/// legacy and scoped command paths so the two cannot drift.
///
/// The rules live in `kasirmu_bridge::currency::validate_create_rate_args`;
/// this adapter exists so the shell and its tests keep seeing `AppError`.
#[allow(dead_code)] // called directly by exchange_rates_tests.rs
fn validate_create_rate_args(args: &CreateExchangeRateArgs) -> Result<(), AppError> {
    kasirmu_bridge::currency::validate_create_rate_args(args).map_err(AppError::from)
}

#[command]
/// Create a global exchange rate.
///
/// Legacy compatibility command: it operates on the global catalog database,
/// which carries no store or location context, so `effective_date` defaults to
/// the UTC business date — the deliberate, documented contract for the global
/// path (ADR #48 Decision 3). Location-scoped callers must use
/// `create_exchange_rate_scoped`, which resolves the business date in the
/// store's IANA zone.
pub async fn create_exchange_rate(
    args: CreateExchangeRateArgs,
    state: State<'_, AppState>,
) -> Result<ExchangeRateDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::create_exchange_rate(&ctx, &args)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// List exchange rates in the store resolved from a session token. ADR #7.
pub async fn list_exchange_rates_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<ExchangeRateDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::list_exchange_rates_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// The current rate for every pair (CUR-11), store resolved from a session
/// token. ADR #7.
///
/// Bounded counterpart to `list_exchange_rates_scoped`: one row per currency
/// pair (newest effective date), so rate-overview consumers never ship the full
/// history over IPC.
pub async fn list_latest_exchange_rates_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<ExchangeRateDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::list_latest_exchange_rates_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Create an exchange rate in the store resolved from a session token. ADR #7.
pub async fn create_exchange_rate_scoped(
    session_token: String,
    args: CreateExchangeRateArgs,
    state: State<'_, AppState>,
) -> Result<ExchangeRateDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::create_exchange_rate_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Delete an exchange rate in the store resolved from a session token. ADR #7.
pub async fn delete_exchange_rate_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::delete_exchange_rate_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Return the latest exchange rate for a pair effective on/before
/// `effective_date` in the session store (CUR-04).
///
/// The checkout path must use this instead of `find()`-ing the full history
/// list, so a rate is selected by effective date rather than list order.
pub async fn get_latest_exchange_rate_scoped(
    session_token: String,
    from_currency: String,
    to_currency: String,
    effective_date: Option<String>,
    state: State<'_, AppState>,
) -> Result<Option<ExchangeRateDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::currency::get_latest_exchange_rate_scoped(
        &ctx,
        &session_token,
        &from_currency,
        &to_currency,
        effective_date,
    )
    .await
    .map_err(Into::into)
}

#[cfg(test)]
#[path = "exchange_rates_tests.rs"]
mod tests;

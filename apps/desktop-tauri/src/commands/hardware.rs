//! Hardware-facing Tauri commands: cash drawer, receipt printer, and
//! barcode scanner lifecycle (start/stop/list). All commands reach into
//! the HAL via `state.registry` — they never construct a concrete driver.
//!
//! Wave D / D3a: the bodies now live in the headless
//! `kasirmu_bridge::hardware` module. Each `#[tauri::command]` below keeps its
//! exact name, parameter list, attributes and `Result<_, AppError>` wire
//! contract; it builds a `BridgeCtx` from `AppState` and delegates. UI
//! events ride the bridge's injected `EventSink` and the scanner poll task
//! is spawned inside the bridge; the DTOs moved with the bodies and are
//! re-exported so `use super::*` in `hardware_tests.rs` still resolves
//! them. `prefer_first` and `run_print_receipt_inner` stay only as
//! `#[cfg(test)]` local adapters — the sibling test module calls them
//! directly.

use tauri::State;

use kasirmu_hal::transport::usb::UsbDeviceInfo;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::hardware::{
    DisplayShowArgs, LineItemDto, MoneyDto, OpenCashDrawerArgs, OpenCashDrawerResult, PaymentDto,
    PrintEdcSettlementArgs, PrintKasbonSettlementArgs, PrintReceiptArgs, PrintReceiptResult,
    PrintSalesReceiptArgs, PrintSalesReceiptResult, ScannerInfo,
};

/// Print an EDC settlement slip on the default receipt printer (scoped).
#[tauri::command]
#[specta::specta]
pub async fn print_edc_settlement_slip_scoped(
    session_token: String,
    args: PrintEdcSettlementArgs,
    state: State<'_, AppState>,
) -> Result<PrintSalesReceiptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::print_edc_settlement_slip_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Print a Kasbon (receivable) settlement slip on the default receipt printer (scoped).
#[tauri::command]
#[specta::specta]
pub async fn print_kasbon_settlement_slip_scoped(
    session_token: String,
    args: PrintKasbonSettlementArgs,
    state: State<'_, AppState>,
) -> Result<PrintSalesReceiptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::print_kasbon_settlement_slip_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Print sales receipt for the store resolved from a session token. ADR #7.
/// Settings (store name, address, receipt config) are loaded from the
/// store-scoped database, while the printer hardware itself is not
/// store-specific.
#[tauri::command]
#[specta::specta]
pub async fn print_sales_receipt_scoped(
    session_token: String,
    args: PrintSalesReceiptArgs,
    state: State<'_, AppState>,
) -> Result<PrintSalesReceiptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::print_sales_receipt_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Open cash drawer (scoped — requires valid session).
#[tauri::command]
#[specta::specta]
pub async fn open_cash_drawer_scoped(
    args: OpenCashDrawerArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<OpenCashDrawerResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::open_cash_drawer_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Print receipt (scoped — requires valid session).
#[tauri::command]
#[specta::specta]
pub async fn print_receipt_scoped(
    args: PrintReceiptArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<PrintReceiptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::print_receipt_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

// Test-seam adapters: hardware_tests.rs is their only caller, so they
// live in a cfg(test) module instead of the production shell count (a
// lone cfg(test) fn still counts); production doors reach the bridge
// directly.
#[cfg(test)]
mod test_seams {
    use super::*;

    /// Async inner: format and print receipt (no DB reference — all
    /// config already loaded), on the shell signature the sibling tests
    /// assert.
    pub(super) async fn run_print_receipt_inner(
        args: PrintSalesReceiptArgs,
        config: kasirmu_hal::drivers::receipt::ReceiptConfig,
        store_info: kasirmu_hal::drivers::receipt::StoreInfo,
        state: State<'_, AppState>,
    ) -> Result<PrintSalesReceiptResult, AppError> {
        let ctx = state.bridge_ctx();
        kasirmu_bridge::hardware::run_print_receipt_inner(&ctx, args, config, store_info)
            .await
            .map_err(Into::into)
    }

    /// Preference-order scanners, on the signature the sibling tests
    /// assert; the command body calls the bridge's copy.
    pub(super) fn prefer_first(scanners: Vec<ScannerInfo>, preferred: &str) -> Vec<ScannerInfo> {
        kasirmu_bridge::hardware::prefer_first(scanners, preferred)
    }
}

#[cfg(test)]
use test_seams::{prefer_first, run_print_receipt_inner};

/// List all registered barcode scanners (scoped), preference-ordered.
///
/// `useBarcodeScanner.ts` auto-detects by taking element 0 and never asks
/// the operator, so fronting the saved `scanner_device_id` is the only way
/// that setting has any effect. Unset reads as an empty string and leaves
/// discovery's order alone.
#[tauri::command]
#[specta::specta]
pub async fn list_scanners_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<ScannerInfo>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::list_scanners_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Start a barcode scanner (scoped).
#[tauri::command]
#[specta::specta]
pub async fn start_scanner_scoped(
    scanner_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::start_scanner_scoped(&ctx, &scanner_id, &session_token)
        .await
        .map_err(Into::into)
}

/// Stop the active barcode scanner (scoped).
#[tauri::command]
#[specta::specta]
pub async fn stop_scanner_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::stop_scanner_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// List all registered customer displays (scoped).
#[tauri::command]
#[specta::specta]
pub async fn list_displays_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::list_displays_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Show content on a customer-facing pole display (scoped).
#[tauri::command]
#[specta::specta]
pub async fn display_show_scoped(
    args: DisplayShowArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::display_show_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Discover all connected USB hardware devices (scoped).
#[tauri::command]
#[specta::specta]
pub async fn discover_hardware_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<UsbDeviceInfo>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::discover_hardware_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Clear a customer-facing pole display (scoped).
#[tauri::command]
#[specta::specta]
pub async fn display_clear_scoped(
    display_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::display_clear_scoped(&ctx, &display_id, &session_token)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "hardware_tests.rs"]
mod tests;

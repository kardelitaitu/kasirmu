//! Hardware-facing Tauri commands: cash drawer, receipt printer,
//! barcode scanner lifecycle (start/stop/list), customer displays, and
//! USB discovery. All commands reach into the HAL via `state.registry`
//! — they never construct a concrete driver.
//!
//! Most bodies are thin shims over `kasirmu_bridge::hardware` (the one
//! shared implementation, same as the desktop shell). Five doors stay
//! tablet-native on purpose: `stop_scanner_scoped`,
//! `list_displays_scoped`, `display_show_scoped`,
//! `display_clear_scoped` and `discover_hardware_scoped` are
//! body-identical to their bridge twins apart from session resolution
//! (the bridge also opens the store), and those twins gate nothing
//! beyond the session by ruling. Delegating would make the
//! registration-gate sweep read the bridge call as evidence of a
//! permission gate and erase five real debt-ledger rows without a
//! permission being added — ADR #49 forbids exactly that, so they stay
//! local until the sweep can tell an ungated bridge door from a gated
//! one, or a ruling gates them.
//!
//! Divergences the deletion adopted from the bridge, pinned in
//! `hardware_tests.rs`: the printer fault check before printing (no
//! real driver overrides `get_status` today, so it refuses only a
//! printer that reports itself faulted), and session resolution
//! before printer resolution on the sales-receipt door (the tablet
//! copy let an unauthenticated caller distinguish printer states).

use tauri::{State, command};

use kasirmu_hal::DisplayContent;
use kasirmu_hal::transport::usb::{UsbDeviceInfo, probe_all};

use crate::error::AppError;
use crate::state::AppState;

// The hardware DTOs are defined in kasirmu_bridge::hardware and
// re-exported here because they name the types in the command
// signatures below, which are the IPC wire surface the renderer invokes.
pub use kasirmu_bridge::hardware::{
    DisplayShowArgs, LineItemDto, MoneyDto, OpenCashDrawerArgs, OpenCashDrawerResult, PaymentDto,
    PrintEdcSettlementArgs, PrintKasbonSettlementArgs, PrintReceiptArgs, PrintReceiptResult,
    PrintSalesReceiptArgs, PrintSalesReceiptResult, ScannerInfo,
};

#[cfg(test)]
mod test_seams {
    use super::*;

    /// Shim adapter retained for the sibling test module, which calls
    /// `prefer_first` through its glob import; the command body uses
    /// the bridge's copy.
    pub(super) fn prefer_first(scanners: Vec<ScannerInfo>, preferred: &str) -> Vec<ScannerInfo> {
        kasirmu_bridge::hardware::prefer_first(scanners, preferred)
    }
}
#[cfg(test)]
pub(crate) use test_seams::*;

/// Open cash drawer resolved from a session token. ADR #7.
#[command]
pub async fn open_cash_drawer_scoped(
    session_token: String,
    args: OpenCashDrawerArgs,
    state: State<'_, AppState>,
) -> Result<OpenCashDrawerResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::open_cash_drawer_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Print receipt resolved from a session token. ADR #7. A printer
/// that reports a fault is refused before printing (bridge body).
#[command]
pub async fn print_receipt_scoped(
    session_token: String,
    args: PrintReceiptArgs,
    state: State<'_, AppState>,
) -> Result<PrintReceiptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::print_receipt_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Print sales receipt resolved from a session token. ADR #7.
/// Settings are loaded from the store-scoped database; the session
/// resolves before any printer state is reported.
#[command]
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

/// Print an EDC settlement slip (scoped — requires valid session).
#[command]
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

/// Print a Kasbon (receivable) settlement slip (scoped — requires
/// valid session).
#[command]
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

/// List all registered barcode scanners resolved from a session
/// token. ADR #7. Preference-ordered: the saved scanner device is
/// fronted, and the saved input mode can veto the list.
#[command]
pub async fn list_scanners_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<ScannerInfo>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::list_scanners_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Start a background polling task for the named scanner resolved
/// from a session token. ADR #7.
#[command]
pub async fn start_scanner_scoped(
    session_token: String,
    scanner_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::hardware::start_scanner_scoped(&ctx, &scanner_id, &session_token)
        .await
        .map_err(Into::into)
}

// ── Tablet-native doors (see module doc) ─────────────────────────

/// Stop the active barcode scanner background task (if any) resolved
/// from a session token. ADR #7. Not delegated — see module doc.
#[command]
pub async fn stop_scanner_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let _session = state.resolve_session(&session_token)?;
    let mut cancel = state.scanner_cancel.lock().await;
    if let Some(sender) = cancel.take() {
        let _ = sender.send(());
    }
    Ok(())
}

/// List all registered customer displays (scoped). Not delegated —
/// see module doc.
#[command]
pub async fn list_displays_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<String>, AppError> {
    let _session = state.resolve_session(&session_token)?;
    Ok(state.registry.display_ids().await)
}

/// Show content on a customer-facing pole display (scoped). Not
/// delegated — see module doc.
#[command]
pub async fn display_show_scoped(
    args: DisplayShowArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let _session = state.resolve_session(&session_token)?;
    let display = state
        .registry
        .display(&args.display_id)
        .await
        .ok_or_else(|| {
            AppError::Invalid(format!("no display registered as '{}'", args.display_id))
        })?;
    let content = DisplayContent {
        line1: args.line1,
        line2: args.line2,
    };
    display.connect().await?;
    display.show(&content).await?;
    Ok(())
}

/// Clear a customer-facing pole display (scoped). Not delegated —
/// see module doc.
#[command]
pub async fn display_clear_scoped(
    display_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let _session = state.resolve_session(&session_token)?;
    let display = state
        .registry
        .display(&display_id)
        .await
        .ok_or_else(|| AppError::Invalid(format!("no display registered as '{display_id}'")))?;
    display.clear().await?;
    Ok(())
}

/// Discover all connected USB hardware devices (scoped). Not
/// delegated — see module doc. On Android this needs USB host mode
/// (OTG); a tablet without it gets an error rather than an empty
/// list, which the setup wizard treats as "no devices".
#[command]
pub async fn discover_hardware_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<UsbDeviceInfo>, AppError> {
    let _session = state.resolve_session(&session_token)?;
    probe_all().map_err(|e| AppError::Internal(format!("hardware discovery failed: {e}")))
}

#[cfg(test)]
#[path = "hardware_tests.rs"]
mod tests;

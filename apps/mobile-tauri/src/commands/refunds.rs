//! Refund commands — process refund against a completed sale.
//!
//! The bodies live in the headless `kasirmu_bridge::refunds` module,
//! exactly as on desktop. This shell used to carry a tablet-native
//! copy that ran all three scoped doors against the GLOBAL identity
//! database with a plain role check. That was the wrong database:
//! POS checkout and shifts write the session's store database
//! (`store-<id>.sqlite`, resolved from the session), so a sale made
//! on this tablet was "not found" when the operator tried to refund
//! it, and the barcode lookup / refund list read a database the sale
//! never landed in. Delegating also picks up the bridge's
//! scope-aware, live-holder gate (`require_permission_live`): session
//! revalidation is windowed, so a trashed-but-active holder must be
//! refused at this money door rather than after the window elapses.
//!
//! The wire contracts are the bridge's, re-exported rather than
//! restated: the tablet's own copies once lost the
//! `#[serde(rename_all = "camelCase")]` the UI payload carries, and
//! one declaration per contract is what keeps the shells answering
//! the same keys. The unscoped `process_refund` name stays retired
//! on both shells; the scoped command is the only refund path.

use tauri::{State, command};

use kasirmu_core::{Refund, Sale};

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::refunds::{
    ProcessRefundArgs, ProcessRefundResult, ProcessRefundScopedArgs, RefundLineArg,
};

/// Process a refund within the store resolved from a session token.
/// ADR #7.
///
/// The `user_id` for permission checks and the refund record is read
/// from the resolved session context.
#[command]
#[specta::specta]
pub async fn process_refund_scoped(
    session_token: String,
    args: ProcessRefundScopedArgs,
    state: State<'_, AppState>,
) -> Result<ProcessRefundResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::refunds::process_refund_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Look up a sale by receipt barcode in the store resolved from a
/// session token. ADR #7.
///
/// Requires `SALES_PROCESS` permission.
#[command]
#[specta::specta]
pub async fn lookup_sale_by_receipt_barcode_scoped(
    session_token: String,
    barcode: String,
    state: State<'_, AppState>,
) -> Result<Option<Sale>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::refunds::lookup_sale_by_receipt_barcode_scoped(&ctx, &session_token, &barcode)
        .await
        .map_err(Into::into)
}

/// List refunds in the store resolved from a session token. ADR #7.
///
/// Requires `SALES_PROCESS` permission.
#[command]
#[specta::specta]
pub async fn list_refunds_scoped(
    session_token: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<Refund>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::refunds::list_refunds_scoped(&ctx, &session_token, &sale_id)
        .await
        .map_err(Into::into)
}

// Test-only AppError adapter over the moved bridge body: the
// sibling refunds_tests.rs is its only caller, so it lives in a
// cfg(test) module instead of the production shell count (a lone
// #[cfg(test)] fn still counts), with the test-only imports the
// sibling reaches through `use super::*`. Name, parameter list
// and `Result<_, AppError>` type are unchanged.
#[cfg(test)]
mod test_adapters {
    use super::*;

    pub(super) use kasirmu_core::db::Store;
    pub(super) use kasirmu_core::{Money, RefundLine};

    /// Process an already-authorized refund against a store-scoped
    /// database (the scoped command authorizes first, in the bridge).
    pub(super) fn run_process_refund_unchecked(
        db: &rusqlite::Connection,
        sale_id: &str,
        reason: &str,
        note: Option<&str>,
        user_id: &str,
        lines: &[RefundLineArg],
    ) -> Result<ProcessRefundResult, AppError> {
        kasirmu_bridge::refunds::process_refund_unchecked(db, sale_id, reason, note, user_id, lines)
            .map_err(AppError::from)
    }
}

#[cfg(test)]
use test_adapters::{Money, RefundLine, Store, run_process_refund_unchecked};

#[cfg(test)]
#[path = "refunds_tests.rs"]
mod tests;

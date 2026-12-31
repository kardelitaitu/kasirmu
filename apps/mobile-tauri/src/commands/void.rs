//! Void sale command — void a completed sale and restore stock.
//!
//! The body lives in the headless `kasirmu_bridge::void` module,
//! exactly as on desktop. This shell used to carry a tablet-native
//! copy that voided against the GLOBAL identity database with a
//! plain role check. That was the wrong database: POS checkout
//! writes the session's store database (`store-<id>.sqlite`,
//! resolved from the session), so a sale made on this tablet was
//! "not found" when the operator tried to void it — and a same-id
//! sale in the global database would have been voided instead,
//! restoring the wrong store's stock. Delegating also picks up the
//! bridge's scope-aware, live-holder gate
//! (`require_permission_live`), the same gate the refund doors
//! moved to, so both money/stock doors answer from the session
//! store under one authorization rule.
//!
//! The args DTOs are the bridge's, re-exported rather than
//! restated: they carry the `#[serde(rename_all = "camelCase")]`
//! the UI payload sends (`args: { saleId, reason }` —
//! ui/src/api/sales.ts voidSaleScoped), and one declaration per
//! contract is what keeps the shells answering the same keys.

use tauri::{State, command};

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::void::{VoidSaleArgs, VoidSaleScopedArgs};

/// Void a sale within the store resolved from a session token.
/// ADR #7.
///
/// The `user_id` for permission checks and audit logging is read
/// from the resolved session context.
#[command]
#[specta::specta]
pub async fn void_sale_scoped(
    session_token: String,
    args: VoidSaleScopedArgs,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::Sale, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::void::void_sale_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "void_tests.rs"]
mod tests;

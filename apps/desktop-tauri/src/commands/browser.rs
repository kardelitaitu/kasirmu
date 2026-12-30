//! External-browser commands (ADR #38).
//!
//! `open_product_images_scoped` opens the OS default browser in a new
//! tab at a Google Images search for a product's name (+ brand when
//! set). This is the app's first browser-opening mechanism, exposed
//! through `tauri-plugin-opener` with an https-only, percent-encoded
//! URL built server-side.
//!
//! Wave F: URL construction moved to `kasirmu_bridge::browser`; `open_in_browser`
//! stays here because `tauri-plugin-opener` is a Tauri plugin the bridge must
//! never depend on, and it gates the string through
//! `crate::browser_url::validated_browser_url` (https-only) before opening.
//! `urlencoding` is re-exported so the sibling tests keep exercising it by name.

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::browser::urlencoding;

/// Open a Google Images search for a product in the default browser.
///
/// ADR #38 D2/D3: the query is `name` plus `brand` (when the product
/// has one), percent-encoded server-side. The URL is https-only and
/// never reflects user-controlled input outside the query string.
///
/// Returns `Ok(())` when the opener accepted the request.
#[tauri::command]
#[specta::specta]
pub async fn open_product_images_scoped(
    session_token: String,
    sku: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    let url = kasirmu_bridge::browser::product_image_search_url(&ctx, &session_token, &sku).await?;

    open_in_browser(&url).await
}

/// Open a URL in the OS default browser via `tauri-plugin-opener`.
///
/// Shared with the device-link command (ADR #54 §2.5), which hands it the
/// licence server's consent URL — hence the https-only gate before the opener.
pub(crate) async fn open_in_browser(url: &str) -> Result<(), AppError> {
    let url = &crate::browser_url::validated_browser_url(url)?;
    tauri_plugin_opener::open_url(url, None::<&str>)
        .map_err(|e| AppError::Internal(format!("opening browser: {e}")))
}

#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;

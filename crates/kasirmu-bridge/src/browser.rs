//! External-browser URL construction (ADR #38) — the tauri-free half of
//! apps/desktop-tauri/src/commands/browser.rs.
//!
//! Key items: build_image_query (product name + optional brand), urlencoding
//! (the percent-encoder for the query component) and product_image_search_url,
//! which resolves the session's store, reads the product row and returns the
//! finished https-only URL. It also owns `pairing_qr_url_ok`, the
//! single pairing-QR gate both shells delegate to (ADR #56).
//!
//! The actual open does NOT live here: `open_in_browser` shells out to the platform
//! opener through `tauri-plugin-opener`, a Tauri plugin dependency the bridge is
//! forbidden to carry, so it stays in the desktop shell and receives the URL this
//! module builds. Query text is taken from the database, never from the caller,
//! and the encoding rules, the NotFound message and the lock scope are
//! byte-identical to the original body.

use kasirmu_core::permissions;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Build the Google Images search query: product name plus brand (when set).
pub fn build_image_query(product: &kasirmu_core::Product) -> String {
    let mut query = product.name.trim().to_owned();
    if let Some(brand) = product
        .brand
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        // A blank name (a synced/imported row can carry one) must not
        // leave a leading separator: `q=+Brand` is a different search.
        if !query.is_empty() {
            query.push(' ');
        }
        query.push_str(brand);
    }
    query
}

/// Percent-encode a UTF-8 query for use in a URL query component.
pub fn urlencoding(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Resolve the product and build its Google Images search URL.
///
/// # Errors
///
/// Returns BridgeError::InvalidSession for a bad token,
/// BridgeError::PermissionDenied when the session lacks `PRODUCTS_READ`,
/// BridgeError::Core (NotFound) when the SKU is unknown, and
/// BridgeError::Internal for a poisoned store lock or a database read failure.
pub async fn product_image_search_url(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    sku: &str,
) -> Result<String, BridgeError> {
    // Resolve the session and require PRODUCTS_READ permission (BR-S4).
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PRODUCTS_READ)
        .await?;

    // Read the product's name/brand from the session's store DB
    // (never trust the frontend with the query text).
    let conn = ctx.resolve_store(session_token)?;
    // Scope the DB borrow so `Store` (!Send) is dropped before the await
    // below; only the owned query string crosses the await point.
    let query = {
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = kasirmu_core::db::Store::new(&db);
        let product = store.get_product(sku)?.ok_or_else(|| BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            message: format!("product {sku} not found"),
        })?;
        build_image_query(&product.product)
    };

    let url = format!(
        "https://www.google.com/search?tbm=isch&q={}",
        urlencoding(&query)
    );

    Ok(url)
}

/// True when a pairing session's QR URL is exactly the shape the
/// licence server mints: https on a kasir.mu/ozpos.my.id host, no
/// credentials or non-default port, path `/pair`, no fragment, and
/// the session's own code as the only query value.
///
/// Judged with a real parser, not by splitting on '/': a fragment,
/// query or backslash ends the authority, so
/// `https://evil.example#.kasir.mu/pair?code=...` puts the
/// allowlisted name between the first two slashes while every
/// browser dials evil.example -- and the QR is rendered for the
/// operator's phone to claim the session on, so a smuggled host
/// sends the phone to a foreign origin. Whitespace/control
/// characters are refused outright rather than left for the parser
/// to strip into a different string than the QR carries. Both
/// shells delegate here; there is no second copy to drift.
pub fn pairing_qr_url_ok(qr_url: &str, code: &str) -> bool {
    let query = format!("code={code}");
    !qr_url.chars().any(|c| c.is_whitespace() || c.is_control())
        && reqwest::Url::parse(qr_url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.port().is_none()
                && u.path() == "/pair"
                && u.fragment().is_none()
                && u.query() == Some(query.as_str())
                && u.host_str().is_some_and(|h| {
                    ["kasir.mu", "ozpos.my.id"].contains(&h)
                        || h.ends_with(".kasir.mu")
                        || h.ends_with(".ozpos.my.id")
                })
        })
}

#[cfg(test)]
#[path = "browser_tests.rs"]
mod browser_tests;

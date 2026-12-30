//! Handler-side authorisation for grantable master-data writes
//! (ADR-87 D6/D7, slice 5A).
//!
//! The scope gate (`crate::read_tiers::read_gate_middleware`) already
//! refuses a scoped credential that lacks a grantable route's keys.
//! This helper is the handler half the gate cannot be: it makes the
//! scope REPLACE the install-secret admin-key factor on those routes
//! instead of stacking on top of it, so an integration credential
//! never has to hold the install secret to do the one write it was
//! granted. Three credential shapes, three verdicts:
//!
//! - **Terminal identity** (`terminal_id: Some`) — always refused
//!   `403 insufficient_scope`, whatever keys the claim carries and
//!   whatever admin key rides along. A device credential must never
//!   mutate money-relevant master data; the gate passes a terminal
//!   token that somehow carries `inventory:adjust`, so this denial
//!   has to live in the handler.
//! - **Scoped** (`permissions: Some(list)`) — every required key by
//!   EXACT claim membership (a wildcard never satisfies a write, same
//!   rule as the gate) authorises WITHOUT the admin key; a missing
//!   key refuses `403 insufficient_scope` naming exactly the missing
//!   keys in `required`. Presenting the admin key does not rescue a
//!   scoped credential that lacks the key: scope is the authority
//!   for this credential class, not a hint.
//! - **Legacy** (`permissions: None`) — unchanged operator tier on
//!   loopback/cloud: the `X-Admin-Key` factor decides (`401
//!   invalid_admin_key` when a key is configured and
//!   missing/mismatched; dev-open when none is configured). On
//!   LAN legacy claims cannot exist (keys-only auth, ADR-88 D1)
//!   and the admin factor authorises nothing there (D5), so this
//!   arm refuses — the dev-open trap is unreachable, not
//!   backstopped.
//!
//! Only the five routed grantable master-data handlers call this
//! (product create, stock patch, tax-rate create, exchange-rate
//! create/delete); `write_auth_tests` censuses the call sites so a
//! new admin-factor handler — or a grantable handler quietly keeping
//! the old factor — fails the build. Sales create/status and image
//! upload have no handler factor to replace: the gate is their whole
//! check, as before.

use axum::{
    Json,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};

use crate::auth::ApiTokenClaims;
use crate::routes::tokens::admin_key_authorised_on;

/// Authorise one grantable master-data write; see the module docs for
/// the three credential shapes. `required_keys` are the route's
/// ADR-87 D7 keys (plus any body-dependent extra the handler adds,
/// e.g. `inventory:adjust` for `initial_stock > 0`).
///
/// Returns `Ok(())` to proceed, or the error response to
/// short-circuit.
#[allow(clippy::result_large_err)]
pub fn authorize_grantable_write(
    surface: crate::mount::MountSurface,
    headers: &HeaderMap,
    claims: &ApiTokenClaims,
    configured_admin_key: Option<&str>,
    required_keys: &[&str],
) -> Result<(), Response> {
    // Terminal denial first, unconditionally: neither a smuggled
    // write key nor a valid admin key turns a device credential into
    // a master-data writer. Same body shape the old
    // `require_admin_write` terminal arm returned.
    if claims.terminal_id.is_some() {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "insufficient_scope",
                "message": "master-data writes require an admin-minted token; \
                            this token is scoped to a registered terminal",
            })),
        )
            .into_response());
    }

    match &claims.permissions {
        Some(permissions) => {
            // Exact membership only, mirroring the gate: `sales:*` or
            // `*` in a claim must not satisfy a write here either,
            // even if a future gate change let it through.
            let missing: Vec<&str> = required_keys
                .iter()
                .filter(|key| !permissions.iter().any(|held| held == *key))
                .copied()
                .collect();
            if missing.is_empty() {
                // Scope replaces the admin factor (ADR-87 D6): no
                // `X-Admin-Key` is consulted on this arm at all.
                Ok(())
            } else {
                Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({
                        "error": "insufficient_scope",
                        "required": missing,
                    })),
                )
                    .into_response())
            }
        }
        None => {
            // Legacy operator tier, byte-compatible with the old
            // handler factor, dev-open included.
            if admin_key_authorised_on(surface, headers, configured_admin_key) {
                Ok(())
            } else {
                Err((
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({"error": "invalid_admin_key"})),
                )
                    .into_response())
            }
        }
    }
}

#[cfg(test)]
#[path = "write_auth_tests.rs"]
mod tests;

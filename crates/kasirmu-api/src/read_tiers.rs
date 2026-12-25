//! Read-tier presets, READ_KEY_MAP, and read-gate middleware for JWT
//! tokens (spec 0047 Part B F2–F3).
//!
//! A token may carry an optional `permissions` claim — a list of registry
//! keys. Reads are gated through [`kasirmu_core::has_permission`] against a
//! static route-to-key map. A token without the claim = legacy: full-read
//! on every mount, and full-write only on a loopback (single-tenant)
//! mount — on a multi-tenant mount its non-GETs are refused (ADR-75).
//!
//! Presets are named key lists used at mint time: terminal client-credential
//! tokens bind the `terminal` preset unconditionally; admin-key mints
//! accept an optional `read_preset` or `read_permissions` field.

use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::auth::ApiTokenClaims;

/// One entry in the static read-key map.
pub struct ReadKeyEntry {
    /// HTTP method (e.g. "GET").
    pub method: &'static str,
    /// Axum-style path template with `{param}` placeholders.
    pub path: &'static str,
    /// Registry key required to read this route.
    pub key: &'static str,
    /// Whether the route may carry PII (customer references, staff
    /// identity, etc.). Used by the `dashboard` preset derivation and
    /// the PII-invariant test.
    pub pii: bool,
}

/// Read-key map covering every JWT-protected GET route.
///
/// Sync routes (under `/api/sync/`) keep their existing gating — they
/// are excluded from this map. Health/metrics/docs are public and also
/// excluded.
pub const READ_KEY_MAP: &[ReadKeyEntry] = &[
    // ── Products ─────────────────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/products",
        key: "products:read",
        pii: false,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/products/{sku}",
        key: "products:read",
        pii: false,
    },
    // ── Categories ───────────────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/categories",
        key: "categories:read",
        pii: false,
    },
    // ── Exchange rates ───────────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/exchange-rates",
        key: "reference:read",
        pii: false,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/exchange-rates/latest",
        key: "reference:read",
        pii: false,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/exchange-rates/latest/{from}/{to}",
        key: "reference:read",
        pii: false,
    },
    // ── Plan ─────────────────────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/tenants/me/plan",
        key: "plan:read",
        pii: false,
    },
    // ── Sales ────────────────────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/sales/{id}",
        key: "sales:view",
        pii: true, // customer refs + notes can ride sale payloads
    },
    // ── Memos (API-A) ────────────────────────────────────────────
    // This route is on the protected router but was MISSING from this map, and
    // the gate passes any unmapped path through — so a read-scoped token
    // reached it with no permission check. It carries terminal-scoped
    // operational messages, so it belongs to the sales read tier.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/memos/active",
        key: "sales:view",
        pii: false,
    },
    // ── Images (spec 0046b) ──────────────────────────────────────
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/images:pack",
        key: "products:read",
        pii: false,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/images:missing",
        key: "products:read",
        pii: false,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/images/{hash16}",
        key: "products:read",
        pii: false,
    },
    // ── Topology (ADR-66 replication pull) ───────────────────────
    // Same defect class as /api/v1/memos/active above: the Phase 3/5 router
    // added this GET under the protected router and the gate passes unmapped
    // paths through, so a read-scoped token could pull revision payloads with
    // no permission check. The key is the topology family's existing one —
    // the registry declares no read key for the family (only "topology:write"),
    // and a reader who may publish the graph may plainly read it.
    // No "topology:read" is invented here: an entry naming an unregistered key
    // would deny every scoped token (has_permission is false for unknown keys)
    // and quietly break terminal replication.
    // pii: false — the payload is a diagram envelope plus revision metadata
    // (ids, counts, signature); workspace node payloads are not queried here.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/topology/revisions/pull",
        key: "topology:write",
        pii: false,
    },
];

// ── Presets ──────────────────────────────────────────────────────────

/// `terminal` preset — POS terminal reads (minimal, non-PII).
pub const TERMINAL_PRESET: &[&str] = &[
    "products:read",
    "categories:read",
    "reference:read",
    "plan:read",
];

/// `dashboard` preset — third-party dashboard reads, derived by
/// excluding pii-marked routes (spec 0047 decision 3).
pub const DASHBOARD_PRESET: &[&str] = &["products:read", "reports:view", "analytics:view"];

/// `audit` preset — auditor/accountant reads.
pub const AUDIT_PRESET: &[&str] = &["audit:view", "reports:view"];

/// Resolve a preset name to its permission key list.
///
/// Returns `None` for unknown preset names (the caller should reject
/// with 422).
pub fn resolve_preset(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "terminal" => Some(TERMINAL_PRESET),
        "dashboard" => Some(DASHBOARD_PRESET),
        "audit" => Some(AUDIT_PRESET),
        _ => None,
    }
}

/// Validate that every key is registered in the permission registry.
///
/// Returns the list of unknown keys (empty = all valid). Uses
/// `kasirmu_core::permission_registry::is_registered` for each key.
pub fn validate_keys(keys: &[String]) -> Result<(), Vec<String>> {
    let unknown: Vec<String> = keys
        .iter()
        .filter(|k| !kasirmu_core::permission_registry::is_registered(k))
        .cloned()
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(unknown)
    }
}

// ── Path matching helper ────────────────────────────────────────────

/// Check whether an actual request path matches an axum-style template.
///
/// Axum templates use `{param}` for path parameters.  This function
/// splits both on `/` and compares segment by segment; a `{...}` segment
/// in the template matches any single concrete segment.
///
/// Double-slash, trailing slashes, and empty segments are not expected
/// from a running axum server.
fn path_matches(template: &str, actual: &str) -> bool {
    let t_segs: Vec<&str> = template.split('/').collect();
    let a_segs: Vec<&str> = actual.split('/').collect();
    if t_segs.len() != a_segs.len() {
        return false;
    }
    t_segs
        .iter()
        .zip(a_segs.iter())
        .all(|(t, a)| t.starts_with('{') && t.ends_with('}') || t == a)
}

// ── Read-gate middleware ────────────────────────────────────────────

/// 403 response body: `insufficient_scope`.
fn insufficient_scope() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({"error": "insufficient_scope"})),
    )
        .into_response()
}

/// ADR-75 refusal: a legacy (unscoped) token writing on a multi-tenant
/// mount. Same `insufficient_scope` code, with the remedy named — the
/// caller must re-mint with scopes, there is no header that fixes it.
fn legacy_write_refused() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "insufficient_scope",
            "message": "this mount needs a scoped token: a legacy token without a permissions claim is read-only here",
        })),
    )
        .into_response()
}

/// The one WRITE a read-tier token may still call: the terminal memo channel.
///
/// Terminals are minted with the `terminal` read preset and their memo sync/ack
/// endpoints are writes by design (`memos.rs` requires the terminal credential for
/// them). Denying those here would silently stop operator messages reaching
/// tablets. Every other write needs an unscoped (legacy) token on a loopback
/// mount (ADR-75: legacy is read-only on a multi-tenant mount) or the operator
/// admin key — that is what `require_admin_write` already demands of master-data
/// routes.
fn terminal_write_allowed(method: &str, path: &str) -> bool {
    method == "POST"
        && (path == "/api/v1/memos/sync"
            || (path.starts_with("/api/v1/memos/") && path.ends_with("/ack")))
}

/// Axum middleware that gates GET requests against the token's
/// read-tier permissions.
///
/// Must run AFTER [`crate::auth::auth_middleware`] so that
/// `ApiTokenClaims` are available in request extensions.
///
/// - Claims with `permissions: None` (legacy) → GET passes on every
///   mount (full read, ADR-75 D1); non-GET passes only when the mount
///   declared itself single-tenant/loopback (`multi_tenant: false`,
///   D2) and is refused `403 insufficient_scope` on a multi-tenant
///   mount, naming the scoped-token remedy. The terminal memo channel
///   exception does not extend to legacy tokens — it belongs to scoped
///   terminal tokens (D3).
/// - Claims with `permissions: Some(list)` → check the current
///   (method, path) against [`READ_KEY_MAP`]; if found, assert
///   `has_permission(key)`; if denied → 403 `insufficient_scope`.
/// - Routes not in the map and GET → pass through (the map carries every gated
///   read; `read_tiers_tests::every_get_route_is_gated_or_explicitly_public`
///   parses the router and fails when a GET is neither mapped nor on its reasoned
///   public allowlist).
/// - Routes not in the map and NOT GET → **403**, unless they are the terminal
///   memo channel (`API-WRITE-READ-TIER-01`). A read-tier token is sold as least
///   privilege; before this arm it could POST a sale and PATCH it to `completed`.
#[allow(clippy::result_large_err)]
pub async fn read_gate_middleware(
    State(multi_tenant): State<bool>,
    req: Request,
    next: Next,
) -> Result<Response, Response> {
    // Claims inserted by auth_middleware — must be ordered after it.
    let Some(claims) = req.extensions().get::<ApiTokenClaims>() else {
        // No claims means PUBLIC BY CONSTRUCTION, not a missing check: this
        // middleware is layered after `auth_middleware`, which rejects a protected
        // route with no (or a bad) token before this runs. The routes that reach
        // here unclaimed are the ones auth deliberately lets through — health,
        // openapi.json, the webhook receivers — and gating them on a read key would
        // break them. What must NOT happen is a protected path arriving unclaimed;
        // the auth layer owns that, and `every_get_route_is_gated_or_explicitly_
        // public` keeps the map side honest (CLOUD-READ-GATE-FAILS-OPEN-01).
        return Ok(next.run(req).await);
    };

    let Some(permissions) = &claims.permissions else {
        // Legacy token. ADR-75: full read everywhere; full write only
        // where the loopback premise holds (the operator is the
        // tenant). The mount declares that fact via `multi_tenant` —
        // no route-by-route check, no second authority.
        if multi_tenant && req.method().as_str() != "GET" {
            return Err(legacy_write_refused());
        }
        return Ok(next.run(req).await);
    };

    // Look up the current (method, path) in the read-key map.
    let method = req.method().as_str();
    let path = req.uri().path();

    let Some(entry) = READ_KEY_MAP
        .iter()
        .find(|e| e.method == method && path_matches(e.path, path))
    else {
        // Route not in the map. A READ-TIER TOKEN must not write here:
        // `API-WRITE-READ-TIER-01` — the map covered only GETs, so a token minted
        // with `read_preset: "terminal" | "dashboard" | "audit"` reached
        // `POST /api/v1/sales` and `PATCH /api/v1/sales/{id}/status`, the strongest
        // write in the system, while the read tiers are sold as least privilege.
        // The terminal memo channel is the one allowed exception (see
        // `terminal_write_allowed`).
        if method != "GET" && !terminal_write_allowed(method, path) {
            return Err(insufficient_scope());
        }
        return Ok(next.run(req).await);
    };

    if !kasirmu_core::has_permission(permissions, entry.key) {
        return Err(insufficient_scope());
    }

    Ok(next.run(req).await)
}

#[cfg(test)]
#[path = "read_tiers_tests.rs"]
mod tests;

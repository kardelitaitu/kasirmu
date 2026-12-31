//! Scope presets, READ_KEY_MAP / WRITE_KEY_MAP, and scope-gate middleware
//! for JWT tokens (spec 0047 Part B F2–F3; write scopes ADR-87 D6/D7).
//!
//! A token may carry an optional `permissions` claim — a list of registry
//! keys. Reads are gated through [`kasirmu_core::has_permission`] against a
//! static route-to-key map; writes are gated against [`crate::read_tiers::WRITE_KEY_MAP`] by
//! EXACT claim membership (a wildcard claim never satisfies a write). A
//! token without the claim = legacy: full-read on the loopback
//! and cloud mounts, full-write only on loopback — on the cloud
//! mount its non-GETs are refused (ADR-75), and on the LAN mount
//! the credential class never reaches this gate at all (keys
//! only, ADR-88 D1; the gate still refuses it as defence in
//! depth).
//!
//! Presets are named key lists used at mint time: terminal client-credential
//! tokens bind the `terminal` preset unconditionally; admin-key mints and
//! named API keys accept a preset name (see [`PRESET_NAMES`](crate::read_tiers::PRESET_NAMES)) or an
//! explicit permission list.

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
    // ── Inventory (ADR-87 D2) ────────────────────────────────────
    // Per-location stock breakdown behind the aggregate
    // products:read already serves; non-PII, dashboard-carried.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/inventory/stock",
        key: "inventory:view",
        pii: false,
    },
    // ── Reports (ADR-87 D3, SCOPE_LOCAL) ────────────────────────
    // Daily summary, registered only on single-tenant surfaces
    // (loopback and LAN, ADR-88 D4);
    // aggregates only, non-PII, dashboard/audit-carried. The map
    // entry is mount-independent: on the cloud mount the route is
    // absent, so the gate never sees the path.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/reports/daily",
        key: "reports:view",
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
    // ADR-87 D1 list: bulk customer/user/payment data, PII-flagged
    // like the single-sale read it pages over.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/sales",
        key: "sales:view",
        pii: true,
    },
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/sales/{id}",
        key: "sales:view",
        pii: true, // customer refs + notes can ride sale payloads
    },
    // ADR-87 D1 refunds list: same key (a refund is a sale-ledger
    // read), PII because reason/note are cashier free text.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/refunds",
        key: "sales:view",
        pii: true,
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
    // no permission check. The key stays "topology:write" even though the
    // registry gained "topology:read" on 2026-12-28 for the bridge read
    // doors: this pull's audience is terminal replication, whose tokens
    // carry the write key, and widening it to read-scoped tokens is a
    // separate decision.
    // pii: false — the payload is a diagram envelope plus revision metadata
    // (ids, counts, signature); workspace node payloads are not queried here.
    ReadKeyEntry {
        method: "GET",
        path: "/api/v1/topology/revisions/pull",
        key: "topology:write",
        pii: false,
    },
];

// ── Write-key map (ADR-87 D6/D7) ────────────────────────────────────

/// Classification of one mutating operation for scoped credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteClass {
    /// An integration credential may be granted this write; the claim
    /// must carry ALL of the entry's keys, by exact membership.
    Grantable,
    /// A read wearing a POST: gated exactly like a grantable write on
    /// its (read) key, and grantable at mint like one.
    ReadClass,
    /// The terminal memo ack channel: passes the scope gate for any
    /// scoped claim; the handler's terminal-identity check is the gate.
    TerminalChannel,
    /// Never grantable to an integration credential, regardless of
    /// claim contents. The in-app registry keys for some of these
    /// doors (`staff:create`, `settings:edit`, `topology:write`,
    /// `terminals:register`) are explicitly not API scopes.
    AdminOnly,
}

/// One entry in the static write-key map.
pub struct WriteKeyEntry {
    /// HTTP method (e.g. "POST").
    pub method: &'static str,
    /// Axum-style path template with `{param}` placeholders, verbatim
    /// as registered in `lib.rs`.
    pub path: &'static str,
    /// ADR-87 D7 classification.
    pub class: WriteClass,
    /// Registry keys the claim must carry (all of them, exact match).
    /// Empty for `TerminalChannel` / `AdminOnly`.
    pub keys: &'static [&'static str],
    /// Why the route carries this classification. Census-enforced
    /// non-empty so a new route cannot be classified silently.
    pub reason: &'static str,
}

/// Write-key map classifying every mutating operation exactly once
/// (ADR-87 D6). `read_tiers_tests::every_mutating_route_is_classified`
/// parses the router source and fails the build on any mutating route
/// missing here, any entry with no route, and any duplicate.
///
/// Passing this gate is the scoped credential's whole authority on
/// grantable routes: the handler gate replacement landed in ADR-87
/// slice 5 (`5172941fa`), so a scoped master-data write needs no
/// install-secret admin key, while a legacy token keeps that factor.
pub const WRITE_KEY_MAP: &[WriteKeyEntry] = &[
    // ── Grantable (10) ────────────────────────────────────────────
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/products",
        class: WriteClass::Grantable,
        keys: &["products:create"],
        // `initial_stock > 0` additionally requires `inventory:adjust`;
        // that is body-dependent, so it is handler work, not gate
        // work — the gate cannot see the body.
        reason: "catalogue sync creates products; initial_stock>0 extra \
                 inventory:adjust is body-dependent handler work",
    },
    WriteKeyEntry {
        method: "PATCH",
        path: "/api/v1/products/{sku}/stock",
        class: WriteClass::Grantable,
        keys: &["inventory:adjust"],
        reason: "inventory sync adjusts stock levels",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/tax-rates",
        class: WriteClass::Grantable,
        keys: &["reference:write"],
        reason: "reference-data sync writes tax rates",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/exchange-rates",
        class: WriteClass::Grantable,
        keys: &["reference:write"],
        reason: "reference-data sync writes exchange rates",
    },
    WriteKeyEntry {
        method: "DELETE",
        path: "/api/v1/exchange-rates/{id}",
        class: WriteClass::Grantable,
        keys: &["reference:write"],
        reason: "reference-data sync deletes exchange rates",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/sales",
        class: WriteClass::Grantable,
        keys: &["sales:process", "sales:override_price"],
        reason: "order push books sales at client-supplied prices, so \
                 both keys are required",
    },
    WriteKeyEntry {
        method: "PATCH",
        path: "/api/v1/sales/{id}/status",
        class: WriteClass::Grantable,
        keys: &["sales:status_update"],
        reason: "integration flips sale status without void authority",
    },
    WriteKeyEntry {
        method: "PUT",
        path: "/api/v1/images",
        class: WriteClass::Grantable,
        keys: &["products:upload_images"],
        reason: "paired terminals and catalogue sync push product images",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/images",
        class: WriteClass::Grantable,
        keys: &["products:upload_images"],
        reason: "batch image push, same authority as the single PUT",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/images:batch",
        class: WriteClass::Grantable,
        keys: &["products:upload_images"],
        reason: "alias of POST /api/v1/images for the image-push client (ADR-87 D8)",
    },
    // ── Read-class (1) ───────────────────────────────────────────
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/topology/plan",
        class: WriteClass::ReadClass,
        keys: &["topology:read"],
        reason: "planning is a read despite POST; publish stays admin-only",
    },
    // ── Terminal channel (1) ─────────────────────────────────────
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/memos/{memo_id}/ack",
        class: WriteClass::TerminalChannel,
        keys: &[],
        reason: "terminal ack channel; handler terminal-identity check stands",
    },
    // ── Admin-only / never grantable (10) ────────────────────────
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/tokens",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "minting credentials is operator authority",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/terminals",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "terminal registration is operator authority",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/terminals/{terminal_id}/revoke",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "terminal revocation is operator authority",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/tokens/revoke",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "token revocation is operator authority",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/tokens/revoke-all",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "revoking every token is operator authority",
    },
    WriteKeyEntry {
        method: "PUT",
        path: "/api/v1/tenants/{tenant_id}/plan",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "tenant plan is billing authority",
    },
    WriteKeyEntry {
        method: "PUT",
        path: "/api/v1/settings",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "settings writes are operator authority",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/users",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "body carries a caller-chosen role, including owner",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/topology/publish",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "publish signs immutable topology revisions",
    },
    WriteKeyEntry {
        method: "POST",
        path: "/api/v1/memos/sync",
        class: WriteClass::AdminOnly,
        keys: &[],
        reason: "desktop-to-cloud replication with delete-by-omission semantics",
    },
];

// ── Presets ──────────────────────────────────────────────────────────

/// `terminal` preset — POS terminal reads (minimal, non-PII) plus
/// `products:upload_images` (ADR-87 D8), so a paired terminal can push
/// product images through the write gate.
pub const TERMINAL_PRESET: &[&str] = &[
    "products:read",
    "categories:read",
    "reference:read",
    "plan:read",
    "products:upload_images",
];

/// `dashboard` preset — third-party dashboard reads, derived by
/// excluding pii-marked routes (spec 0047 decision 3); carries
/// `inventory:view` for the ADR-87 D2 stock snapshot.
pub const DASHBOARD_PRESET: &[&str] = &[
    "products:read",
    "inventory:view",
    "reports:view",
    "analytics:view",
];

/// `audit` preset — auditor/accountant reads.
pub const AUDIT_PRESET: &[&str] = &["audit:view", "reports:view"];

/// `accounting` preset — sales/refunds/stock/daily reads for an
/// accounting sync (ADR-87 D8). PII-BEARING: `sales:view` opens the
/// sales and refunds lists (customer references, cashier free text),
/// so this preset is labelled PII wherever it is offered and is
/// never a default.
pub const ACCOUNTING_PRESET: &[&str] = &["sales:view", "inventory:view", "reports:view"];

/// `inventory-sync` preset — read the catalogue and per-location
/// stock, adjust stock levels. No sales data, no catalogue writes.
pub const INVENTORY_SYNC_PRESET: &[&str] = &["products:read", "inventory:view", "inventory:adjust"];

/// `catalog-sync` preset — read and create products, read reference
/// data, push product images. `reference:write` is deliberately in
/// no preset (ADR-87 D7/D8): tax/exchange-rate writes need an
/// explicit grant.
pub const CATALOG_SYNC_PRESET: &[&str] = &[
    "products:read",
    "products:create",
    "categories:read",
    "reference:read",
    "products:upload_images",
];

/// `ecommerce-sync` preset — catalogue/stock sync plus sale-status
/// flips for an order-push integration. Deliberately WITHOUT
/// `sales:view` (ADR-87 D8), so the credential cannot bulk-read
/// customer data, and without `sales:process` /
/// `sales:override_price`: booking sales at client-supplied prices
/// needs that explicit pair granted on top of this preset.
pub const ECOMMERCE_SYNC_PRESET: &[&str] = &[
    "products:read",
    "inventory:view",
    "inventory:adjust",
    "products:create",
    "sales:status_update",
];

/// Every preset name the mint doors accept, in offer order: the
/// three read presets, then the four ADR-87 D8 integration presets.
/// One list for every door (token mint, named API keys, desktop IPC)
/// so a preset cannot exist at one door and be unknown at another.
pub const PRESET_NAMES: [&str; 7] = [
    "terminal",
    "dashboard",
    "audit",
    "accounting",
    "inventory-sync",
    "catalog-sync",
    "ecommerce-sync",
];

/// Pending-read exceptions to the mint allowlist (ADR-87 D8): read
/// keys the `dashboard`/`audit` presets already carry whose routes
/// land in Phase 1 (sales/refunds/stock/daily reads), so explicit
/// mint of the same keys must not be stricter than preset mint until
/// then. One source of truth: mint validation reads this list and the
/// census test grades it (each entry still unrouted, still carried by
/// a preset, reasoned) — when a Phase 1 route lands its key joins
/// [`READ_KEY_MAP`] and the exception here is removed in the same
/// change, or the census fails.
pub const PENDING_READ_EXCEPTIONS: &[(&str, &str)] = &[
    (
        "analytics:view",
        "no analytics read route yet; mintable pending a future route (ADR-87 Phase 1 landed without one)",
    ),
    (
        "audit:view",
        "no audit read route yet; mintable pending a future route (ADR-87 Phase 1 landed without one)",
    ),
];

/// Whether `key` may be named in an explicit mint list (ADR-87 D8):
/// a [`READ_KEY_MAP`] key, a grantable or read-class
/// [`WRITE_KEY_MAP`] key, or a [`PENDING_READ_EXCEPTIONS`] key —
/// exact membership only, so wildcards (`*`, `sales:*`,
/// `reference:*`), padded spellings, and every other registered
/// in-app key (`sales:void`, `staff:create`, `settings:edit`, …)
/// are refused. The rule is allowlist membership, never a denylist.
///
/// The one read-map key excluded is `topology:write`: it sits in
/// [`READ_KEY_MAP`] only to gate the terminal-replication pull, and
/// ADR-87 D7 names it a never-grantable-associated in-app key, not an
/// API scope — minting it explicitly would hand a script the
/// replication audience the map comment reserves. If that audience
/// ever widens, it widens here deliberately, not by map accident.
fn mint_allowlisted(key: &str) -> bool {
    (key != "topology:write" && READ_KEY_MAP.iter().any(|entry| entry.key == key))
        || WRITE_KEY_MAP
            .iter()
            .filter(|entry| matches!(entry.class, WriteClass::Grantable | WriteClass::ReadClass))
            .any(|entry| entry.keys.contains(&key))
        || PENDING_READ_EXCEPTIONS
            .iter()
            .any(|(pending, _)| *pending == key)
}

/// Resolve a preset name to its permission key list.
///
/// Returns `None` for unknown preset names (the caller should reject
/// with 422).
pub fn resolve_preset(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "terminal" => Some(TERMINAL_PRESET),
        "dashboard" => Some(DASHBOARD_PRESET),
        "audit" => Some(AUDIT_PRESET),
        "accounting" => Some(ACCOUNTING_PRESET),
        "inventory-sync" => Some(INVENTORY_SYNC_PRESET),
        "catalog-sync" => Some(CATALOG_SYNC_PRESET),
        "ecommerce-sync" => Some(ECOMMERCE_SYNC_PRESET),
        _ => None,
    }
}

/// Validate an explicit mint list against the ADR-87 D8 allowlist.
///
/// Every key must be registered AND mint-allowlisted (see
/// `mint_allowlisted`): before D8 any registered key validated, so
/// `sales:void` or `staff:create` were inert only while the gate
/// refused every scoped non-GET. Returns the rejected keys in
/// request order (empty result = all valid); the mint door names
/// them in its 422 — keys are not secret.
pub fn validate_keys(keys: &[String]) -> Result<(), Vec<String>> {
    let rejected: Vec<String> = keys
        .iter()
        .filter(|k| !kasirmu_core::permission_registry::is_registered(k) || !mint_allowlisted(k))
        .cloned()
        .collect();
    if rejected.is_empty() {
        Ok(())
    } else {
        Err(rejected)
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
pub(crate) fn path_matches(template: &str, actual: &str) -> bool {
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

/// 403 response body: `insufficient_scope`, naming the missing keys in
/// `required` (map order; empty when no key could grant the route —
/// admin-only or unmapped). The error value stays stable (ADR-87 D6).
fn insufficient_scope(required: &[&str]) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "insufficient_scope",
            "required": required,
        })),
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
            "required": [],
            "message": "this mount needs a scoped token: a legacy token without a permissions claim is read-only here",
        })),
    )
        .into_response()
}

/// Axum middleware that gates requests against the token's scope claim
/// (reads via [`READ_KEY_MAP`], writes via [`WRITE_KEY_MAP`]).
///
/// Must run AFTER [`crate::auth::auth_middleware`] so that
/// `ApiTokenClaims` are available in request extensions.
///
/// - Claims with `permissions: None` (legacy) → GET passes on the
///   loopback and cloud surfaces (full read, ADR-75 D1); non-GET
///   passes only on loopback and is refused `403
///   insufficient_scope` on cloud, naming the scoped-token remedy.
///   On LAN legacy claims cannot exist (keys-only auth, ADR-88
///   D1); if they somehow arrive, every method refuses — defence
///   in depth, not a second authority. Unchanged by ADR-87: the
///   legacy sunset is staged separately (D9).
/// - Claims with `permissions: Some(list)`, GET → check the path
///   against [`READ_KEY_MAP`]; if found, assert
///   `has_permission(key)` (wildcards honoured, as before); if denied
///   → 403 `insufficient_scope` naming the key in `required`. Unmapped
///   GETs pass through (the census test keeps every GET mapped or on
///   its reasoned public allowlist).
/// - Claims with `permissions: Some(list)`, non-GET → check
///   (method, path) against [`WRITE_KEY_MAP`] (ADR-87 D6/D7):
///   grantable/read-class entries require ALL listed keys by EXACT
///   claim membership — `sales:*` or `*` never satisfies a write —
///   and a refusal names the missing keys in `required`; the terminal
///   memo ack channel passes (handler identity check stands);
///   admin-only entries and unmapped non-GETs refuse fail-closed with
///   `required: []`, whatever the claim carries.
#[allow(clippy::result_large_err)]
pub async fn read_gate_middleware(
    State(surface): State<crate::mount::MountSurface>,
    req: Request,
    next: Next,
) -> Result<Response, Response> {
    // Subtracted from this surface: plain 404 downstream, never a
    // gate refusal confirming the route exists elsewhere (ADR-88
    // D5 — admin/mint/health on LAN).
    if crate::mount::operation_subtracted(surface, req.method().as_str(), req.uri().path()) {
        return Ok(next.run(req).await);
    }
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
        // Legacy token. ADR-75: full read on loopback/cloud; full
        // write only where the loopback premise holds (the
        // operator is the tenant). The surface declaration decides
        // — no route-by-route check, no second authority. LAN
        // refuses the class at authentication (ADR-88 D1), so a
        // legacy claim reaching this gate is a wiring bug; refuse
        // every method rather than honour it.
        match surface {
            crate::mount::MountSurface::Loopback => return Ok(next.run(req).await),
            crate::mount::MountSurface::Cloud if req.method().as_str() == "GET" => {
                return Ok(next.run(req).await);
            }
            crate::mount::MountSurface::Cloud | crate::mount::MountSurface::Lan => {
                return Err(legacy_write_refused());
            }
        }
    };

    let method = req.method().as_str();
    let path = req.uri().path();

    if method == "GET" {
        // Read arm, unchanged from spec 0047 except the refusal now
        // names the missing key.
        let Some(entry) = READ_KEY_MAP
            .iter()
            .find(|e| e.method == method && path_matches(e.path, path))
        else {
            return Ok(next.run(req).await);
        };
        if !kasirmu_core::has_permission(permissions, entry.key) {
            return Err(insufficient_scope(&[entry.key]));
        }
        return Ok(next.run(req).await);
    }

    // Write arm (ADR-87 D6/D7). Before this, every non-GET from a
    // scoped token refused except the terminal memo channel — which
    // also let memo SYNC through, the broader half of that exception.
    // Now each mutating route is classified exactly once in
    // WRITE_KEY_MAP and the census test keeps the map total.
    let Some(entry) = WRITE_KEY_MAP
        .iter()
        .find(|e| e.method == method && path_matches(e.path, path))
    else {
        // Unmapped non-GET: fail closed.
        return Err(insufficient_scope(&[]));
    };

    match entry.class {
        WriteClass::TerminalChannel => Ok(next.run(req).await),
        WriteClass::AdminOnly => Err(insufficient_scope(&[])),
        WriteClass::Grantable | WriteClass::ReadClass => {
            // Exact membership only: has_permission's wildcard
            // semantics are for in-app roles, and a claim carrying
            // `sales:*` must not book sales.
            let missing: Vec<&str> = entry
                .keys
                .iter()
                .filter(|key| !permissions.iter().any(|held| held == *key))
                .copied()
                .collect();
            if missing.is_empty() {
                Ok(next.run(req).await)
            } else {
                Err(insufficient_scope(&missing))
            }
        }
    }
}

#[cfg(test)]
#[path = "read_tiers_tests.rs"]
mod tests;

//! Shared OpenAPI 3.1 document for the `kasirmu-api` surface.
//!
//! Single source of truth for the contract served by BOTH the cloud
//! server (`apps/cloud-server`, which merges its own sync/webhook/docs
//! paths on top) and the desktop local API
//! (`apps/desktop-tauri/src/local_api.rs`, which serves exactly this
//! base document). Every operation carries `x-oz-scope`:
//!
//! - `"both"` — served by the cloud server AND the desktop local API
//!   (the base document);
//! - `"cloud"` — cloud-only (added by the cloud server's builder);
//! - `"local"` — desktop-local-API-only (ADR-87 D3): merged into
//!   [`local_spec`](crate::spec::local_spec) only, absent from the base document, matching
//!   the router, which registers these routes only on the
//!   single-tenant mount.
//!
//! The document is generated programmatically (no utoipa dependency —
//! spec 0047 records the migration as deliberately deferred). Drift is
//! policed by `apps/cloud-server/src/openapi_tests.rs`: the merged spec
//! must equal the route set registered in the router sources, in BOTH
//! directions.
//!
//! Every operation also carries machine-readable auth extensions
//! (`x-auth-class`, `x-required-permissions`, `x-admin-key`,
//! `x-legacy-full-access`, ADR-87 D6), generated from the gate maps
//! in [`auth`] — see that module for the semantics. The base document
//! stamps the cloud surface's behaviour; [`local_spec`](crate::spec::local_spec) re-stamps
//! for loopback, where legacy writes and `kasir_` API keys exist;
//! [`lan_spec`](crate::spec::lan_spec) subtracts everything a key cannot reach and
//! re-stamps keys-only (ADR-88 D4/D5).

use serde_json::{Value, json};

mod auth;
mod paths;
mod schemas;
pub use auth::{MountSurface, annotate_auth};
use paths::{build_base_paths, build_local_paths};
use schemas::{build_base_parameters, build_base_schemas, build_local_schemas};

/// Scope value: operation served by cloud server and desktop local API.
pub const SCOPE_BOTH: &str = "both";
/// Scope value: cloud-server-only operation (sync, webhooks, docs UI).
pub const SCOPE_CLOUD: &str = "cloud";
/// Scope value: desktop-local-API-only operation (ADR-87 D3).
pub const SCOPE_LOCAL: &str = "local";

/// Every local-only operation as `(method, path)` — the census list
/// the drift tests grade in both directions: each entry must be
/// documented in [`local_spec`] with `x-oz-scope: "local"`, absent
/// from the base/cloud document, and registered in the router
/// source (where the cloud drift test subtracts exactly this set
/// before demanding router↔cloud-spec equality). Adding a
/// local-only route without an entry here — or an entry without
/// the route — fails those tests.
pub const LOCAL_ONLY_OPERATIONS: &[(&str, &str)] = &[("GET", "/api/v1/reports/daily")];

/// The OpenAPI 3.1 document for the shared (`x-oz-scope: "both"`)
/// surface: exactly what `router()` serves, plus the self-documenting
/// `/api/openapi.json` path that both embedders register.
pub fn base_spec() -> Value {
    let mut spec = json!({
        "openapi": "3.1.0",
        "info": {
            "title": "kasir.mu API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "REST API for the kasir.mu point-of-sale system.\n\n## Authentication\nMost endpoints require a JWT bearer token from `POST /api/v1/tokens`. Pass it as `Authorization: Bearer <token>`. On the desktop local API mount only, a named API key (`kasir_…`) is also accepted as the bearer credential; the cloud mount accepts JWTs only, so this document never advertises a key-auth scheme. API keys are minted only in the desktop Settings panel (IPC) — no HTTP endpoint creates one.\n\n## Machine-readable auth (ADR-87)\nEvery operation carries `x-auth-class`, `x-required-permissions` (keys a scoped credential must ALL hold; `[]` where no scoped credential is the authority), `x-admin-key` (an `X-Admin-Key` factor gates the operator path), and `x-legacy-full-access` (a legacy unscoped JWT is accepted on this mount, plus the admin factor where `x-admin-key` is true). On grantable writes a scoped credential holding the listed keys needs NO admin key — scope replaces the install-secret factor; a legacy token keeps that factor on master-data writes (`grantable-master-data-write`) and is accepted for writes only on the desktop loopback mount, never on the cloud mount described here. `admin-only-write` / `operator-write` / `admin-key` operations are never grantable to a scoped credential, whatever keys it holds.\n\n## Endpoint scope\nEvery operation carries `x-oz-scope`: `both` means the endpoint is served by the cloud server AND the desktop app's loopback local API (Settings → Local API); `cloud` means cloud-server-only (sync, webhooks, docs UI); `local` means desktop-local-API-only and never appears in this document. This document describes the `both` surface; the cloud server serves the merged superset at its own `/api/openapi.json`.\n\n## Versioning\nThe API is versioned by URL path prefix (`/api/v1/`). Breaking changes will ship under a new version prefix (`/api/v2/`) — the old version remains available for at least 6 months after the new one lands.\n\n## Pagination\nThe keyset-paged list endpoints (products, sales, refunds, inventory stock) accept `?limit` (default 100, clamped to 1..=500) and `?after`, the `next_after` a previous response returned (an opaque cursor for sales/refunds, the plain last sku for products and the stock snapshot), and answer an envelope carrying the page plus `has_more` and `next_after`. There is no offset paging on these endpoints; other list endpoints return flat arrays as their operation descriptions state.\n\n## Errors\nError responses are a flat object: `{ \"error\": \"<message or stable code>\" }`. Scope refusals use the stable value `insufficient_scope` (with a `required` array naming the missing keys); other messages are human-readable and not a stable contract — branch on the HTTP status, not the message string.\n\n## Changelog\n- **Read tiers (0.0.34, spec 0047):** terminal client-credential tokens now bind the `terminal` preset — reads are gated by `permissions` claim keys (403 `insufficient_scope` when missing). Legacy tokens without the claim keep full read. The `OZ_TERMINAL_READ_TIER=full` escape hatch restores legacy terminal reads and is **deprecated** (removal after one release cycle).",
            "contact": { "name": "kasir.mu" }
        },
        "externalDocs": {
            "description": "kasir.mu documentation",
            "url": "https://github.com/kardelitaitu/kasirmu"
        },
        "tags": [
            { "name": "Health", "description": "Server health and monitoring endpoints" },
            { "name": "Auth", "description": "Token generation and authentication. **Read tiers (spec 0047):** a token may carry an optional `permissions` claim (list of permission-registry keys). Reads are then gated per route: a missing key returns `403 insufficient_scope`. A token without the claim is grandfathered as full-read. Presets (`terminal`, `dashboard`, `audit`, `accounting` — PII-bearing —, `inventory-sync`, `catalog-sync`, `ecommerce-sync`) are mint-time sugar — terminal client-credential tokens automatically bind the `terminal` preset; admin-key mints choose exactly one of `preset`, `permissions`, or `full_access: true` (legacy opt-in; `read_preset`/`read_permissions` are deprecated aliases), defaulting to `dashboard` when scopeless (ADR-87 D9 Stage A). The `OZ_TERMINAL_READ_TIER=full` escape hatch preserves legacy terminal reads (deprecated, one release window). **Machine-readable auth (ADR-87 D6):** each operation's `x-required-permissions` lists the keys a scoped credential must ALL hold, generated from the same maps the gate enforces; `x-admin-key` marks the operator admin factor (scoped grantable writes need no admin key, legacy master-data writes do); `x-legacy-full-access` states whether a legacy unscoped JWT is accepted on this mount. Named `kasir_` API keys are a local-mount credential minted only via desktop IPC, never over HTTP, and are refused on the cloud mount." },
            { "name": "Products", "description": "Product CRUD and stock management" },
            { "name": "Images", "description": "Content-addressed product/menu-item image store (spec 0046b)" },
            { "name": "Categories", "description": "Product category listing" },
            { "name": "Tax Rates", "description": "Tax rate configuration" },
            { "name": "Exchange Rates", "description": "Currency exchange rate management (global reference data)" },
            { "name": "Users", "description": "User account management" },
            { "name": "Sales", "description": "Sale creation, retrieval, and status transitions" },
            { "name": "Memos", "description": "Cloud memo serving layer (2026-09-07 ruling): the desktop pushes its complete memo state and terminals read their active memos. Serving is cloud-Postgres-backed; both endpoints are JWT-protected." },
            { "name": "Plans", "description": "Tenant cloud sync plans (ADR sync-plan-gating)" },
            { "name": "Terminals", "description": "Terminal registration for client-credential authentication" },
            { "name": "Settings", "description": "Per-tenant cloud settings provisioning (SMTP, report schedule, store name). Gated by the admin key (X-Admin-Key), not by JWT — see the operation descriptions." },
            { "name": "Docs", "description": "Self-describing API documentation endpoints (OpenAPI 3.1 document)" },
            { "name": "Inventory", "description": "Stock movements, transfers, low-stock alerts, and purchase order management" },
            { "name": "Orders", "description": "Kitchen display order routing, course firing, and production tracking" },
            { "name": "Reports", "description": "Sales summaries, category breakdowns, hourly heatmaps, and staff performance reports" },
            { "name": "Customers", "description": "Customer profiles, loyalty points, gift card balances, and CRM integrations" },
            { "name": "Notifications", "description": "Push notification registration, email alerts, and in-app messaging" },
            { "name": "Analytics", "description": "Menu engineering scores, popularity metrics, trend forecasts, and margin analysis" }
        ],
        "components": {
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "bearerFormat": "JWT",
                    "description": "JWT token obtained from `POST /api/v1/tokens`. Include as `Authorization: Bearer <token>`."
                },
                "adminKeyAuth": {
                    "type": "apiKey",
                    "in": "header",
                    "name": "X-Admin-Key",
                    "description": "Operator admin key. The only credential on `x-auth-class: admin-key` operations, the legacy-token factor on master-data writes (a scoped credential holding `x-required-permissions` needs no admin key), and the admin mint path. On the desktop local API this is the per-install secret."
                }
            },
            "parameters": build_base_parameters(),
            "schemas": build_base_schemas()
        },
        "paths": build_base_paths()
    });
    annotate_scope(&mut spec["paths"], SCOPE_BOTH);
    // The base document is the cloud mount's contract: legacy writes
    // refused, no kasir_ key auth (ADR-87 D6).
    annotate_auth(&mut spec["paths"], MountSurface::Cloud);
    spec
}

/// The document the desktop local API serves: [`base_spec`] plus
/// the local-only (`x-oz-scope: "local"`, ADR-87 D3) paths and
/// schemas, with loopback server info and local-facing wording
/// injected. The base document — and therefore the cloud server's
/// merged document — never contains the local-only operations,
/// matching the router's single-tenant-only registration.
pub fn local_spec(port: u16) -> Value {
    let mut spec = base_spec();
    let mut local_paths = build_local_paths();
    annotate_scope(&mut local_paths, SCOPE_LOCAL);
    if let (Some(paths), Some(local)) = (spec["paths"].as_object_mut(), local_paths.as_object()) {
        for (path, item) in local {
            paths.insert(path.clone(), item.clone());
        }
    }
    if let (Some(schemas), Some(local)) = (
        spec["components"]["schemas"].as_object_mut(),
        build_local_schemas().as_object(),
    ) {
        for (name, schema) in local {
            schemas.insert(name.clone(), schema.clone());
        }
    }
    // Re-stamp auth for the loopback mount: legacy writes accepted,
    // kasir_ API keys accepted where a scoped credential can succeed.
    annotate_auth(&mut spec["paths"], MountSurface::Loopback);
    spec["components"]["securitySchemes"]["apiKeyAuth"] = json!({
        "type": "http",
        "scheme": "bearer",
        "bearerFormat": "kasir_ API key",
        "description": "Named API key (`kasir_…`) minted in Settings → Local API (desktop IPC only — no HTTP endpoint creates a key). Accepted on this local mount only; the cloud mount refuses kasir_ bearers. A key is always scoped: it carries exactly its granted permissions and never legacy full access."
    });
    spec["info"]["title"] = json!("kasir.mu Local Terminal API");
    spec["info"]["description"] = json!(
        "REST API served by the kasir.mu desktop app on this machine only \
         (127.0.0.1). Enable it in Settings → Local API. Tokens are minted \
         in that panel; operations here are `x-oz-scope: \"both\"` (also \
         served by the cloud server) or `\"local\"` (this surface only, \
         e.g. the daily summary) — cloud-only endpoints (sync, webhooks, \
         docs UI) are absent. This \
         server reads and writes the PRIMARY STORE's database — the same \
         data the register UI shows; note `POST /api/v1/users` therefore \
         does not create register login accounts (identity lives outside \
         this server). See docs/guides/developer/EXTENDING.md in the source tree \
         for scripting recipes.\n\n\
         ## Authentication\nJWT bearer from the Settings panel: \
         `Authorization: Bearer <token>`, or a named API key (`kasir_…`, \
         minted in that panel via desktop IPC only — no HTTP endpoint \
         creates a key; keys work on this local mount only and are refused \
         by the cloud mount). Every operation states its auth \
         machine-readably: `x-required-permissions` (keys a scoped \
         credential must ALL hold), `x-admin-key`, `x-legacy-full-access`, \
         `x-auth-class`. A scoped credential holding the listed keys \
         writes with NO admin key — scope replaces the install-secret \
         factor; a legacy unscoped token keeps the `X-Admin-Key` factor on \
         master-data writes (the per-install secret — see the guide §2.2). \
         The terminal client-credentials mint path is disabled on this \
         surface — device credentials are cloud-fleet provisioning."
    );
    spec["servers"] = json!([
        { "url": format!("http://127.0.0.1:{port}"), "description": "This terminal (loopback only)" }
    ]);
    // The desktop server ALWAYS has an admin key configured (the
    // per-install secret), so the dev-open escape hatch the shared
    // descriptions mention does not exist on this surface (review
    // LOW-10: false affordance).
    strip_dev_mode_clauses(&mut spec);
    spec
}

/// The document the LAN surface serves (ADR-88 D5): the
/// [`local_spec`] operation set minus everything a `kasir_` key
/// cannot reach — admin router, public mint, health,
/// never-grantable writes, the terminal ack channel, the
/// topology replication pull — re-stamped keys-only
/// (`x-legacy-full-access` and `x-admin-key` false everywhere,
/// `apiKeyAuth` the only scheme), with the LAN bind as server.
/// Served only to a valid key; the subtraction is graded against
/// [`crate::mount::expected_operations`] so this document and
/// the router census cannot drift apart.
pub fn lan_spec(bind: std::net::IpAddr, port: u16) -> Value {
    let mut spec = local_spec(port);
    let retained = crate::mount::expected_operations(MountSurface::Lan);
    if let Some(paths) = spec["paths"].as_object_mut() {
        paths.retain(|path, item| {
            let Some(op_map) = item.as_object_mut() else {
                return false;
            };
            op_map.retain(|verb, _| {
                !is_operation_key(verb) || retained.contains(&(verb.to_uppercase(), path.clone()))
            });
            op_map.keys().any(|verb| is_operation_key(verb))
        });
    }
    annotate_auth(&mut spec["paths"], MountSurface::Lan);
    if let Some(schemes) = spec["components"]["securitySchemes"].as_object_mut() {
        schemes.retain(|name, _| name == "apiKeyAuth");
    }
    spec["components"]["securitySchemes"]["apiKeyAuth"]["description"] = json!(
        "Named API key (`kasir_…`) minted in Settings → Local API (desktop IPC only — no HTTP endpoint creates a key). The ONLY credential on this LAN surface: JWTs of every class are refused before validation. A key is always scoped: it carries exactly its granted permissions and never legacy full access."
    );
    spec["info"]["title"] = json!("kasir.mu LAN API");
    spec["info"]["description"] = json!(
        "REST API served by the kasir.mu desktop app on the shop LAN over TLS.          Authentication is a named API key only (`kasir_…`, minted in Settings → Local API via desktop IPC; no HTTP endpoint creates a key, and JWTs are refused).          Every operation states its auth machine-readably: `x-required-permissions` (keys the API key must ALL hold), `x-admin-key` (always false here — scope is the only factor), `x-legacy-full-access` (always false), `x-auth-class`.          Admin, settings, terminal and token-management operations do not exist on this surface. Verify the TLS certificate against the fingerprint or exported PEM shown in Settings; never disable verification."
    );
    let bind_host = match bind {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => format!("[{v6}]"),
    };
    spec["servers"] = json!([
        { "url": format!("https://{bind_host}:{port}"), "description": "This terminal (shop LAN, TLS)" },
        { "url": format!("https://kasirmu.local:{port}"), "description": "This terminal by mDNS name (shop LAN, TLS)" }
    ]);
    spec
}

/// Recursively drop the "; open in dev mode" / " (open in dev mode)"
/// clauses from every string in the document tree.
fn strip_dev_mode_clauses(value: &mut Value) {
    match value {
        Value::String(s) => {
            if s.contains("open in dev mode") {
                *s = s
                    .replace(" (open in dev mode)", "")
                    .replace("; open in dev mode", "");
            }
        }
        Value::Array(items) => {
            for item in items {
                strip_dev_mode_clauses(item);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                strip_dev_mode_clauses(v);
            }
        }
        _ => {}
    }
}

/// Insert `x-oz-scope: <scope>` into every operation object under
/// `paths` (mutating in place). Path-item keys that are not HTTP
/// operations (`parameters`, `summary`, …) are skipped.
pub fn annotate_scope(paths: &mut Value, scope: &str) {
    let Some(items) = paths.as_object_mut() else {
        return;
    };
    for item in items.values_mut() {
        let Some(op_map) = item.as_object_mut() else {
            continue;
        };
        for (key, operation) in op_map.iter_mut() {
            if !is_operation_key(key) {
                continue;
            }
            if let Some(op) = operation.as_object_mut() {
                op.insert("x-oz-scope".to_string(), json!(scope));
            }
        }
    }
}

/// True for OpenAPI path-item operation keys (HTTP verbs).
pub fn is_operation_key(key: &str) -> bool {
    matches!(
        key,
        "get" | "put" | "post" | "delete" | "options" | "head" | "patch" | "trace"
    )
}

#[cfg(test)]
#[path = "spec_tests.rs"]
mod tests;

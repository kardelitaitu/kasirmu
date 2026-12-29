//! Machine-readable auth extensions for every shared/local operation
//! (ADR-87 D6).
//!
//! Each operation carries four extensions, GENERATED here from
//! [`crate::read_tiers::READ_KEY_MAP`] /
//! [`crate::read_tiers::WRITE_KEY_MAP`] plus the small reasoned census
//! of operations those maps do not cover (public surface, the
//! admin-router read) and of handler factors the maps cannot express
//! (the master-data admin factor, admin-router vs in-handler admin
//! checks). Generating from the maps makes spec↔gate drift structural:
//! `spec_tests::every_operation_carries_machine_readable_auth` grades
//! both documents against an independent expectation derived from the
//! same maps, and [`annotate_auth`] panics naming any operation with
//! no classification, so a new route cannot be documented silently
//! unclassified.
//!
//! Extension semantics (also stated in the documents' info/Auth text):
//!
//! - `x-auth-class` — the credential shape that can succeed:
//!   `public`, `public-mint`, `admin-key`, `scoped-read`,
//!   `grantable-write`, `grantable-master-data-write`,
//!   `read-class-write`, `terminal-channel`, `admin-only-write`,
//!   `operator-write`.
//! - `x-required-permissions` — permission-registry keys a SCOPED
//!   credential (JWT `permissions` claim or `kasir_` API key) must ALL
//!   hold; `[]` where no scoped credential is the authority (public,
//!   admin-key, terminal-channel, and the never-grantable writes a
//!   scoped credential cannot call at any key set).
//! - `x-admin-key` — an `X-Admin-Key` factor gates the operator path:
//!   the only credential on `admin-key` operations, the legacy-token
//!   factor on `grantable-master-data-write` (a scoped credential
//!   holding the listed keys needs NO admin key — scope replaces the
//!   factor, ADR-87 D6), an in-handler second factor on
//!   `admin-only-write`, and the admin mint path of `public-mint`
//!   (whose alternative is terminal client credentials in the body,
//!   cloud mount only). When no admin key is configured on a
//!   non-production mount the factor is dev-open; the desktop local
//!   mount always configures one (the per-install secret).
//! - `x-legacy-full-access` — a legacy unscoped JWT (no `permissions`
//!   claim), by itself plus the `x-admin-key` factor where that is
//!   true, is accepted ON THIS MOUNT. Legacy reads pass everywhere;
//!   legacy writes pass only on the single-tenant loopback mount
//!   (ADR-75), so the base/cloud document stamps `false` for writes
//!   and the local document stamps `true`. `false` on `public` /
//!   `admin-key` / `public-mint` means a bearer token is not the
//!   authority at all; on `terminal-channel` it means a legacy token
//!   carries no terminal identity and the handler refuses it.

use serde_json::{Value, json};

use crate::read_tiers::{READ_KEY_MAP, WRITE_KEY_MAP, WriteClass};

/// Which mount's gate behaviour the annotations describe. The base
/// document is the cloud (multi-tenant) mount's contract; the local
/// document re-annotates for the single-tenant loopback mount, where
/// legacy writes and `kasir_` API keys exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMount {
    /// Multi-tenant (cloud) mount: legacy writes refused, no
    /// `kasir_` key auth.
    Cloud,
    /// Single-tenant loopback (desktop local API) mount: legacy
    /// writes accepted, `kasir_` keys accepted where a scoped
    /// credential can succeed.
    Local,
}

impl AuthMount {
    fn is_local(self) -> bool {
        matches!(self, AuthMount::Local)
    }
}

/// The five grantable master-data writes whose handler keeps the
/// admin factor for legacy tokens (`routes/write_auth.rs`, whose own
/// census test pins exactly these call sites). Scoped credentials
/// replace that factor with scope; terminal-identity tokens are
/// refused outright on these routes.
const MASTER_DATA_WRITES: &[(&str, &str)] = &[
    ("POST", "/api/v1/products"),
    ("PATCH", "/api/v1/products/{sku}/stock"),
    ("POST", "/api/v1/tax-rates"),
    ("POST", "/api/v1/exchange-rates"),
    ("DELETE", "/api/v1/exchange-rates/{id}"),
];

/// AdminOnly writes served by the admin router (`require_admin_
/// middleware` in `lib.rs`): `X-Admin-Key` is the only credential, no
/// bearer token is consulted. `GET /api/v1/settings` is the same
/// router's read and is censused with the non-map operations below.
const ADMIN_ROUTER_WRITES: &[(&str, &str)] = &[
    ("POST", "/api/v1/terminals"),
    ("POST", "/api/v1/terminals/{terminal_id}/revoke"),
    ("POST", "/api/v1/tokens/revoke"),
    ("POST", "/api/v1/tokens/revoke-all"),
    ("PUT", "/api/v1/tenants/{tenant_id}/plan"),
    ("PUT", "/api/v1/settings"),
];

/// AdminOnly protected writes with an in-handler admin factor
/// (`routes/users.rs`, `routes/memos.rs::require_tenant_write`): a
/// scoped credential is refused at the gate whatever it holds; a
/// legacy token needs the admin key, loopback mount only.
const ADMIN_FACTOR_WRITES: &[(&str, &str)] =
    &[("POST", "/api/v1/users"), ("POST", "/api/v1/memos/sync")];

/// One operation's generated auth annotation.
struct AuthAnnotation {
    class: &'static str,
    permissions: Vec<&'static str>,
    admin_key: bool,
    legacy: bool,
    security: Value,
}

/// Bearer security for a scoped-credential operation: JWT everywhere,
/// plus the `kasir_` API-key alternative on the local mount only.
fn scoped_security(mount: AuthMount) -> Value {
    if mount.is_local() {
        json!([{ "bearerAuth": [] }, { "apiKeyAuth": [] }])
    } else {
        json!([{ "bearerAuth": [] }])
    }
}

/// Classify one operation, or `None` when neither map nor census
/// covers it (the caller panics: undocumented auth is drift).
fn classify(method: &str, path: &str, mount: AuthMount) -> Option<AuthAnnotation> {
    let local = mount.is_local();
    // Scoped reads, straight from the read gate's map.
    if let Some(entry) = READ_KEY_MAP
        .iter()
        .find(|e| e.method == method && e.path == path)
    {
        // The topology pull is gated on `topology:write`, which the
        // mint allowlist deliberately excludes: no `kasir_` key can
        // hold it, so the local document must not advertise key auth
        // there even though the route is a scoped read.
        let security = if path == "/api/v1/topology/revisions/pull" {
            json!([{ "bearerAuth": [] }])
        } else {
            scoped_security(mount)
        };
        return Some(AuthAnnotation {
            class: "scoped-read",
            permissions: vec![entry.key],
            admin_key: false,
            legacy: true,
            security,
        });
    }
    // Mutating operations, straight from the write census.
    if let Some(entry) = WRITE_KEY_MAP
        .iter()
        .find(|e| e.method == method && e.path == path)
    {
        let annotation = match entry.class {
            WriteClass::Grantable if MASTER_DATA_WRITES.contains(&(method, path)) => {
                AuthAnnotation {
                    class: "grantable-master-data-write",
                    permissions: entry.keys.to_vec(),
                    admin_key: true,
                    legacy: local,
                    security: scoped_security(mount),
                }
            }
            WriteClass::Grantable => AuthAnnotation {
                class: "grantable-write",
                permissions: entry.keys.to_vec(),
                admin_key: false,
                legacy: local,
                security: scoped_security(mount),
            },
            WriteClass::ReadClass => AuthAnnotation {
                class: "read-class-write",
                permissions: entry.keys.to_vec(),
                admin_key: false,
                legacy: local,
                security: scoped_security(mount),
            },
            // Gate passes any scoped claim; the handler requires a
            // terminal identity, which neither a legacy token nor a
            // `kasir_` key carries.
            WriteClass::TerminalChannel => AuthAnnotation {
                class: "terminal-channel",
                permissions: Vec::new(),
                admin_key: false,
                legacy: false,
                security: json!([{ "bearerAuth": [] }]),
            },
            WriteClass::AdminOnly if (method, path) == ("POST", "/api/v1/tokens") => {
                AuthAnnotation {
                    class: "public-mint",
                    permissions: Vec::new(),
                    admin_key: true,
                    legacy: false,
                    // Admin-key path, or (cloud only) terminal client
                    // credentials in the body — the empty alternative.
                    // The local mount disables the terminal path.
                    security: if local {
                        json!([{ "adminKeyAuth": [] }])
                    } else {
                        json!([{ "adminKeyAuth": [] }, {}])
                    },
                }
            }
            WriteClass::AdminOnly if ADMIN_ROUTER_WRITES.contains(&(method, path)) => {
                AuthAnnotation {
                    class: "admin-key",
                    permissions: Vec::new(),
                    admin_key: true,
                    legacy: false,
                    security: json!([{ "adminKeyAuth": [] }]),
                }
            }
            WriteClass::AdminOnly if ADMIN_FACTOR_WRITES.contains(&(method, path)) => {
                AuthAnnotation {
                    class: "admin-only-write",
                    permissions: Vec::new(),
                    admin_key: true,
                    legacy: local,
                    security: json!([{ "bearerAuth": [], "adminKeyAuth": [] }]),
                }
            }
            // The remaining AdminOnly write, topology publish, has no
            // admin factor in its handler: scoped credentials are
            // refused at the gate, a legacy token is the operator
            // path, loopback mount only.
            WriteClass::AdminOnly if (method, path) == ("POST", "/api/v1/topology/publish") => {
                AuthAnnotation {
                    class: "operator-write",
                    permissions: Vec::new(),
                    admin_key: false,
                    legacy: local,
                    security: json!([{ "bearerAuth": [] }]),
                }
            }
            // An AdminOnly operation in none of the factor censuses:
            // unclassified, so the caller fails loudly instead of
            // guessing its handler behaviour.
            WriteClass::AdminOnly => return None,
        };
        return Some(annotation);
    }
    // Non-map census: the public surface and the admin-router read.
    match (method, path) {
        ("GET", "/api/v1/health") | ("GET", "/api/openapi.json") => Some(AuthAnnotation {
            class: "public",
            permissions: Vec::new(),
            admin_key: false,
            legacy: false,
            security: json!([]),
        }),
        ("GET", "/api/v1/settings") => Some(AuthAnnotation {
            class: "admin-key",
            permissions: Vec::new(),
            admin_key: true,
            legacy: false,
            security: json!([{ "adminKeyAuth": [] }]),
        }),
        _ => None,
    }
}

/// Stamp `x-auth-class`, `x-required-permissions`, `x-admin-key`,
/// `x-legacy-full-access` and the `security` requirement onto every
/// operation under `paths`, generated from the gate maps for `mount`.
///
/// # Panics
///
/// Panics naming the operation when it has no classification in
/// READ_KEY_MAP / WRITE_KEY_MAP / the census above — documenting a
/// route without stating its auth is exactly the drift ADR-87 D6
/// forbids. Cloud-only operations are not covered by these maps and
/// must extend the census before this is called over them.
pub fn annotate_auth(paths: &mut Value, mount: AuthMount) {
    let Some(items) = paths.as_object_mut() else {
        return;
    };
    for (path, item) in items.iter_mut() {
        let Some(op_map) = item.as_object_mut() else {
            continue;
        };
        for (verb, operation) in op_map.iter_mut() {
            if !super::is_operation_key(verb) {
                continue;
            }
            let method = verb.to_uppercase();
            let annotation = classify(&method, path, mount).unwrap_or_else(|| {
                panic!(
                    "{method} {path} has no auth classification: add it to \
                     READ_KEY_MAP / WRITE_KEY_MAP or the spec auth census"
                )
            });
            if let Some(op) = operation.as_object_mut() {
                op.insert("x-auth-class".to_string(), json!(annotation.class));
                op.insert(
                    "x-required-permissions".to_string(),
                    json!(annotation.permissions),
                );
                op.insert("x-admin-key".to_string(), json!(annotation.admin_key));
                op.insert("x-legacy-full-access".to_string(), json!(annotation.legacy));
                op.insert("security".to_string(), annotation.security);
            }
        }
    }
}

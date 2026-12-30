//! Machine-readable auth extensions for every operation — shared,
//! local, and the cloud-only operations the cloud server merges on
//! top (ADR-87 D6).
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
//!   `operator-write`, and on LAN `key-gated-spec` (the OpenAPI
//!   document itself, any valid key). Cloud-only operations add
//!   `tenant-bearer` (any valid tenant JWT; the sync/payment routers
//!   check no permission keys) and `provider-signature` (a payment
//!   provider's webhook signature; no bearer, no admin key), and
//!   reuse `public` / `admin-key` for health, docs, metrics, and the
//!   outbound webhook registry.
//! - `x-required-permissions` — permission-registry keys a SCOPED
//!   credential (JWT `permissions` claim or `kasir_` API key) must ALL
//!   hold; `[]` where no scoped credential is the authority (public,
//!   admin-key, terminal-channel, tenant-bearer, provider-signature,
//!   and the never-grantable writes a scoped credential cannot call
//!   at any key set).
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
//!   legacy writes on the SHARED surface pass only on the
//!   single-tenant loopback mount (ADR-75), so the base/cloud
//!   document stamps `false` for those writes and the local document
//!   stamps `true`. The cloud-only `tenant-bearer` operations are
//!   the stated exception: their routers validate the JWT and its
//!   tenant claim and check no permission keys, so a legacy JWT is
//!   accepted there even for writes and they stamp `true` on the
//!   cloud mount. `false` on `public` /
//!   `admin-key` / `public-mint` means a bearer token is not the
//!   authority at all; on `terminal-channel` it means a legacy token
//!   carries no terminal identity and the handler refuses it.

use serde_json::{Value, json};

use crate::read_tiers::{READ_KEY_MAP, WRITE_KEY_MAP, WriteClass};

/// The surface whose gate behaviour the annotations describe
/// (ADR-88 D4): the base document stamps Cloud, `local_spec`
/// re-stamps Loopback, `lan_spec` re-stamps Lan and subtracts
/// every operation a key cannot reach.
pub use crate::mount::MountSurface;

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

/// Cloud-only operations merged by the cloud server (ADR-87
/// residual), censused here so `annotate_auth` over the merged
/// document panics naming any cloud operation nobody classified.
/// They classify ONLY on the cloud mount: one leaking into the
/// local/LAN document is unclassified there and fails the same way.
///
/// Sync and payment routers (`apps/cloud-server/src/sync_api.rs`,
/// `payment_api.rs`) layer `auth_middleware` +
/// `require_tenant_claim_middleware` and check no permission keys:
/// any valid tenant JWT — legacy unscoped included, even for
/// writes — is the authority.
const CLOUD_TENANT_BEARER: &[(&str, &str)] = &[
    ("GET", "/api/sync/status"),
    ("POST", "/api/sync/push"),
    ("POST", "/api/sync/pull"),
    ("GET", "/api/sync/snapshot"),
    ("GET", "/api/sync/conflicts"),
    ("POST", "/api/sync/conflicts/{id}/resolve"),
    ("POST", "/api/payment/midtrans/qris"),
    ("GET", "/api/payment/midtrans/{order_id}/status"),
];

/// Provider webhook receivers (`apps/cloud-server/src/webhooks.rs`):
/// unauthenticated routers verified solely by the provider's
/// signature (Stripe/Square HMAC, Midtrans `signature_key` SHA512).
const CLOUD_PROVIDER_SIGNATURE: &[(&str, &str)] = &[
    ("POST", "/api/webhooks/stripe"),
    ("POST", "/api/webhooks/square"),
    ("POST", "/api/webhooks/midtrans"),
];

/// Cloud-only admin-key operations: `/metrics` (fails closed with
/// no key configured) and the outbound webhook registry (admin
/// middleware in `main.rs`, in-handler check as defence in depth).
const CLOUD_ADMIN_KEY: &[(&str, &str)] = &[
    ("GET", "/metrics"),
    ("GET", "/api/webhooks"),
    ("POST", "/api/webhooks"),
    ("DELETE", "/api/webhooks/{id}"),
];

/// Cloud-only public operations: host health and the docs UI.
const CLOUD_PUBLIC: &[(&str, &str)] = &[
    ("GET", "/health"),
    ("GET", "/api/health"),
    ("GET", "/api/docs"),
    ("GET", "/api/docs/scalar"),
];

/// One operation's generated auth annotation.
struct AuthAnnotation {
    class: &'static str,
    permissions: Vec<&'static str>,
    admin_key: bool,
    legacy: bool,
    security: Value,
}

/// Security requirement for a scoped-credential operation, by
/// surface: JWT on cloud, JWT or key on loopback, key only on
/// LAN (ADR-88 D1).
fn scoped_security(mount: MountSurface) -> Value {
    match mount {
        MountSurface::Cloud => json!([{ "bearerAuth": [] }]),
        MountSurface::Loopback => json!([{ "bearerAuth": [] }, { "apiKeyAuth": [] }]),
        MountSurface::Lan => json!([{ "apiKeyAuth": [] }]),
    }
}

/// Classify one operation, or `None` when neither map nor census
/// covers it (the caller panics: undocumented auth is drift).
fn classify(method: &str, path: &str, mount: MountSurface) -> Option<AuthAnnotation> {
    // `Some(None)` from a map helper means the operation IS in that
    // map but unreachable/unclassified on this mount: it must not
    // fall through to the next census.
    if let Some(result) = classify_scoped_read(method, path, mount) {
        return result;
    }
    if let Some(result) = classify_write(method, path, mount) {
        return result;
    }
    if let Some(result) = classify_cloud(method, path, mount) {
        return Some(result);
    }
    classify_non_map(method, path, mount)
}

fn classify_scoped_read(
    method: &str,
    path: &str,
    mount: MountSurface,
) -> Option<Option<AuthAnnotation>> {
    let lan = mount == MountSurface::Lan;
    // Scoped reads, straight from the read gate's map.
    if let Some(entry) = READ_KEY_MAP
        .iter()
        .find(|e| e.method == method && e.path == path)
    {
        // The topology pull is gated on `topology:write`, which the
        // mint allowlist deliberately excludes: no `kasir_` key can
        // hold it, so the local document must not advertise key auth
        // there even though the route is a scoped read.
        if lan && path == "/api/v1/topology/revisions/pull" {
            // Gated on `topology:write`, which no key may hold:
            // unreachable on LAN, subtracted from lan_spec.
            return Some(None);
        }
        let security = if path == "/api/v1/topology/revisions/pull" {
            json!([{ "bearerAuth": [] }])
        } else {
            scoped_security(mount)
        };
        return Some(Some(AuthAnnotation {
            class: "scoped-read",
            permissions: vec![entry.key],
            admin_key: false,
            legacy: !lan,
            security,
        }));
    }
    None
}

fn classify_write(method: &str, path: &str, mount: MountSurface) -> Option<Option<AuthAnnotation>> {
    let local = mount == MountSurface::Loopback;
    let lan = mount == MountSurface::Lan;
    // Mutating operations, straight from the write census.
    if let Some(entry) = WRITE_KEY_MAP
        .iter()
        .find(|e| e.method == method && e.path == path)
    {
        let annotation = match entry.class {
            WriteClass::Grantable if MASTER_DATA_WRITES.contains(&(method, path)) => {
                AuthAnnotation {
                    // On LAN scope is the only factor (ADR-88 D5):
                    // no admin key exists there to stamp.
                    class: if lan {
                        "grantable-write"
                    } else {
                        "grantable-master-data-write"
                    },
                    permissions: entry.keys.to_vec(),
                    admin_key: !lan,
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
            // A key carries no terminal identity and terminal
            // JWTs are refused at LAN auth: unreachable there.
            WriteClass::TerminalChannel if lan => return Some(None),
            WriteClass::TerminalChannel => AuthAnnotation {
                class: "terminal-channel",
                permissions: Vec::new(),
                admin_key: false,
                legacy: false,
                security: json!([{ "bearerAuth": [] }]),
            },
            // Never-grantable writes are subtracted from the LAN
            // contract entirely (admin router and mint absent by
            // construction; the protected remainder refuses every
            // key at the gate).
            WriteClass::AdminOnly if lan => return Some(None),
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
            WriteClass::AdminOnly => return Some(None),
        };
        return Some(Some(annotation));
    }
    None
}

/// Cloud-only census: classified on the cloud mount only, so a
/// cloud operation leaking into a local/LAN document panics as
/// unclassified instead of stamping cloud gate behaviour there.
/// `None` (non-cloud mount, or no census entry) falls through to
/// the non-map census, exactly as the inline census did.
fn classify_cloud(method: &str, path: &str, mount: MountSurface) -> Option<AuthAnnotation> {
    if mount != MountSurface::Cloud {
        return None;
    }
    if CLOUD_TENANT_BEARER.contains(&(method, path)) {
        Some(AuthAnnotation {
            class: "tenant-bearer",
            permissions: Vec::new(),
            admin_key: false,
            legacy: true,
            security: json!([{ "bearerAuth": [] }]),
        })
    } else if CLOUD_PROVIDER_SIGNATURE.contains(&(method, path)) {
        Some(AuthAnnotation {
            class: "provider-signature",
            permissions: Vec::new(),
            admin_key: false,
            legacy: false,
            security: json!([]),
        })
    } else if CLOUD_ADMIN_KEY.contains(&(method, path)) {
        Some(AuthAnnotation {
            class: "admin-key",
            permissions: Vec::new(),
            admin_key: true,
            legacy: false,
            security: json!([{ "adminKeyAuth": [] }]),
        })
    } else if CLOUD_PUBLIC.contains(&(method, path)) {
        Some(AuthAnnotation {
            class: "public",
            permissions: Vec::new(),
            admin_key: false,
            legacy: false,
            security: json!([]),
        })
    } else {
        None
    }
}

fn classify_non_map(method: &str, path: &str, mount: MountSurface) -> Option<AuthAnnotation> {
    let lan = mount == MountSurface::Lan;
    // Non-map census: the public surface and the admin-router read.
    match (method, path) {
        ("GET", "/api/openapi.json") if lan => Some(AuthAnnotation {
            // Key-gated spec (ADR-88 D5): any valid key, no
            // specific scope, no other credential class.
            class: "key-gated-spec",
            permissions: Vec::new(),
            admin_key: false,
            legacy: false,
            security: json!([{ "apiKeyAuth": [] }]),
        }),
        ("GET", "/api/v1/health") if lan => None,
        ("GET", "/api/v1/settings") if lan => None,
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
/// forbids. The cloud server calls this over its cloud-only paths
/// (`MountSurface::Cloud`) before merging them, so a new cloud route
/// without a census entry fails the same way.
pub fn annotate_auth(paths: &mut Value, mount: MountSurface) {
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

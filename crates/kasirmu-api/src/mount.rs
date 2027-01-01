//! Mount surface declaration (ADR-88 D4).
//!
//! The mount declares what it is, once, at router construction, and
//! every mount-dependent behaviour matches on this enum exhaustively:
//! tenancy, credential set, legacy write rights, `SCOPE_LOCAL`
//! registration, admin-router / public-surface presence, spec
//! stamping and the Host allowlist. This replaces the
//! `multi_tenant: bool` flag, whose three conflated meanings
//! (many tenants, legacy writes refused, no `SCOPE_LOCAL` routes)
//! had no honest value for a LAN mount — single-tenant like
//! loopback, network-facing like cloud, and stricter than either
//! about credentials (keys only, ADR-88 D1).
//!
//! No LAN listener exists yet (ADR-88 slice 4): [`MountSurface::Lan`](crate::mount::MountSurface::Lan)
//! is constructible so the subtraction and auth policy are pinned by
//! tests before any socket can reach them.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::read_tiers::{READ_KEY_MAP, WRITE_KEY_MAP, WriteClass};

/// Which surface a router mount serves (ADR-88 D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MountSurface {
    /// Desktop local API on `127.0.0.1`: JWTs and `kasir_` keys,
    /// legacy writes per ADR-75/ADR-87 D9, admin router and public
    /// mint present, `SCOPE_LOCAL` routes registered.
    Loopback,
    /// Shop-LAN integration listener (ADR-88): `kasir_` keys only,
    /// every JWT class refused before validation, admin router /
    /// public mint / health absent by construction, `SCOPE_LOCAL`
    /// routes registered (single-tenant), key-gated spec.
    Lan,
    /// Multi-tenant cloud mount (and the standalone door, which may
    /// bind past loopback): JWTs only, keys refused, legacy writes
    /// refused at the gate, no `SCOPE_LOCAL` routes.
    Cloud,
}

impl MountSurface {
    /// Whether the mount serves exactly one store, so "no tenant
    /// claim" means "the one store" and `SCOPE_LOCAL` routes
    /// register.
    #[must_use]
    pub fn is_single_tenant(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Lan => true,
            MountSurface::Cloud => false,
        }
    }

    /// Whether a legacy (unscoped) token may write on this mount
    /// (ADR-75: loopback only; on LAN the credential class is
    /// refused at authentication, so this is defence in depth).
    #[must_use]
    pub fn legacy_writes_allowed(self) -> bool {
        match self {
            MountSurface::Loopback => true,
            MountSurface::Lan | MountSurface::Cloud => false,
        }
    }

    /// Whether JWT bearer tokens are a credential on this mount.
    #[must_use]
    pub fn accepts_jwt(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Cloud => true,
            MountSurface::Lan => false,
        }
    }

    /// Whether named `kasir_` API keys are a credential on this
    /// mount. The surface decides, not whether the embedder
    /// happened to pass a verifier: a verifier configured on the
    /// cloud mount must not turn keys into a cloud credential.
    #[must_use]
    pub fn accepts_api_keys(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Lan => true,
            MountSurface::Cloud => false,
        }
    }

    /// Whether the admin sub-router (terminals, token revoke,
    /// tenant plan, settings) is registered. On LAN it is absent
    /// by construction (ADR-88 D5), so the `admin_key_authorised`
    /// dev-open trap is unreachable rather than backstopped.
    #[must_use]
    pub fn registers_admin_router(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Cloud => true,
            MountSurface::Lan => false,
        }
    }

    /// Whether the public surface (health probe, public token
    /// mint, public OpenAPI document) is registered. On LAN there
    /// is no public health route and no mint; the spec is served
    /// key-gated from the protected surface instead (ADR-88 D5).
    #[must_use]
    pub fn registers_public_surface(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Cloud => true,
            MountSurface::Lan => false,
        }
    }

    /// Whether `SCOPE_LOCAL` operations (the daily summary)
    /// register on this mount (ADR-87 D3, ADR-88 D4).
    #[must_use]
    pub fn registers_scope_local(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Lan => true,
            MountSurface::Cloud => false,
        }
    }

    /// Whether the `X-Admin-Key` factor may authorise anything on
    /// this mount. On LAN scope is the only factor: the admin key
    /// (the per-install secret on the local mounts) must never be
    /// a LAN-presentable credential, and `None` must never read as
    /// dev-open there.
    #[must_use]
    pub fn admin_factor_allowed(self) -> bool {
        match self {
            MountSurface::Loopback | MountSurface::Cloud => true,
            MountSurface::Lan => false,
        }
    }
}

/// Operations subtracted on the LAN surface beyond the admin
/// router / public surface: never-grantable protected writes, the
/// terminal ack channel (a key carries no terminal identity and
/// terminal JWTs are refused at auth), and the topology
/// replication pull (gated on `topology:write`, which no key may
/// hold). These stay registered in the protected router — the
/// scope gate refuses every key on them — but they are not part
/// of the LAN contract and must not be documented in `lan_spec`.
const LAN_SUBTRACTED: &[(&str, &str)] = &[
    ("POST", "/api/v1/users"),
    ("POST", "/api/v1/topology/publish"),
    ("POST", "/api/v1/memos/sync"),
    ("POST", "/api/v1/memos/{memo_id}/ack"),
    ("GET", "/api/v1/topology/revisions/pull"),
];

/// The operation set a surface serves, derived from the gate maps
/// plus the reasoned non-map census (health, settings read,
/// OpenAPI document). This is the per-surface route census
/// (ADR-88 D4): the spec documents are graded against it, so a
/// route documented on the wrong surface — or subtracted from
/// one document but not the census — fails the build.
#[must_use]
pub fn expected_operations(surface: MountSurface) -> BTreeSet<(String, String)> {
    let mut ops: BTreeSet<(String, String)> = BTreeSet::new();
    for entry in READ_KEY_MAP {
        ops.insert((entry.method.to_string(), entry.path.to_string()));
    }
    for entry in WRITE_KEY_MAP {
        ops.insert((entry.method.to_string(), entry.path.to_string()));
    }
    // Non-map census: the public surface and the admin-router read.
    ops.insert(("GET".into(), "/api/v1/health".into()));
    ops.insert(("GET".into(), "/api/v1/settings".into()));
    ops.insert(("GET".into(), "/api/openapi.json".into()));

    match surface {
        MountSurface::Loopback => ops,
        MountSurface::Cloud => {
            // SCOPE_LOCAL operations are absent on cloud (ADR-87 D3).
            for (method, path) in crate::spec::LOCAL_ONLY_OPERATIONS {
                ops.remove(&((*method).to_string(), (*path).to_string()));
            }
            ops
        }
        MountSurface::Lan => {
            // Admin router + public mint + health, absent by
            // construction (ADR-88 D5). The OpenAPI document stays,
            // key-gated; daily (SCOPE_LOCAL) stays, single-tenant.
            for entry in WRITE_KEY_MAP {
                if entry.class == WriteClass::AdminOnly {
                    ops.remove(&(entry.method.to_string(), entry.path.to_string()));
                }
            }
            ops.remove(&("GET".to_string(), "/api/v1/health".to_string()));
            ops.remove(&("GET".to_string(), "/api/v1/settings".to_string()));
            for (method, path) in LAN_SUBTRACTED {
                ops.remove(&((*method).to_string(), (*path).to_string()));
            }
            ops
        }
    }
}

/// Whether `(method, path)` names an operation some surface
/// registers but `surface` subtracts — the admin router, mint
/// and health on LAN; the daily summary on cloud. The auth and
/// gate middlewares fall through to the router's 404 for these
/// without examining a credential: absent by construction means
/// 404, not a refusal confirming the route exists elsewhere
/// (ADR-88 D5). A path no surface registers keeps the existing
/// auth/gate behaviour (401 without a credential, fail-closed
/// 403 for a scoped mutating request), so an unclassified future
/// route still cannot slip through the gate.
pub fn operation_subtracted(surface: MountSurface, method: &str, path: &str) -> bool {
    let registered = |candidate: MountSurface| {
        expected_operations(candidate)
            .iter()
            .any(|(verb, template)| verb == method && template_matches(template, path))
    };
    !registered(surface)
        && [
            MountSurface::Loopback,
            MountSurface::Lan,
            MountSurface::Cloud,
        ]
        .into_iter()
        .any(registered)
}

fn template_matches(template: &str, path: &str) -> bool {
    let mut template_segments = template.split('/');
    let mut path_segments = path.split('/');
    loop {
        match (template_segments.next(), path_segments.next()) {
            (None, None) => return true,
            (Some(expected), Some(actual)) => {
                let is_param = expected.starts_with('{') && expected.ends_with('}');
                if !is_param && expected != actual {
                    return false;
                }
                if is_param && actual.is_empty() {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// The host names the loopback surface answers to: the two literal
/// loopback addresses and the conventional name. Exact — a LAN
/// address, `0.0.0.0`, or a name merely containing one of these
/// is not a match (DNS-rebinding defence; the bind alone does not
/// stop a browser on this machine being steered at the socket).
#[must_use]
pub fn loopback_host_allowlist() -> Vec<String> {
    vec!["127.0.0.1".into(), "localhost".into(), "[::1]".into()]
}

/// The host names the LAN surface answers to (ADR-88 D5): the
/// entered bind IP literal (bracketed for IPv6, as `Host` spells
/// it) and `kasirmu.local`, the SAN pair the TLS identity carries.
#[must_use]
pub fn lan_host_allowlist(bind: IpAddr) -> Vec<String> {
    let bind_host = match bind {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    vec![bind_host, "kasirmu.local".into()]
}

/// Split an HTTP `Host` value into its name and optional port.
/// Returns `None` for a value that is not a well-formed host (a
/// bare unbracketed IPv6 literal, an unterminated bracket, or
/// trailing garbage after the closing bracket), so the caller's
/// allowlist decision stays fail-closed.
fn split_host_port(value: &str) -> Option<(&str, Option<&str>)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.starts_with('[') {
        let close = value.find(']')?;
        let name = &value[..=close];
        return match &value[close + 1..] {
            "" => Some((name, None)),
            rest => Some((name, Some(rest.strip_prefix(':')?))),
        };
    }
    match value.matches(':').count() {
        0 => Some((value, None)),
        1 => {
            let (name, port) = value.split_once(':')?;
            Some((name, Some(port)))
        }
        // RFC 3986 requires brackets around an IPv6 literal in a Host header.
        _ => None,
    }
}

/// True when `value` names a host on `allowlist`, optionally with
/// a port, compared case-insensitively. A single trailing dot
/// (`kasirmu.local.`) is the absolute-DNS spelling of the same
/// name and is accepted; matching stays exact, so
/// `kasirmu.local.evil.example` does not pass.
#[must_use]
pub fn host_allowed(allowlist: &[String], value: &str) -> bool {
    let Some((name, port)) = split_host_port(value) else {
        return false;
    };
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let lowered = name.to_ascii_lowercase();
    let name = lowered.strip_suffix('.').unwrap_or(&lowered);
    allowlist.iter().any(|allowed| allowed == name)
}

/// Refuse any request whose Host (or HTTP/2 `:authority`) is not
/// on the mount's allowlist, before routing: nothing downstream
/// (auth, CORS, handlers) sees a request carrying an attacker's
/// name. Missing Host is refused with its own error so an
/// operator can tell the two refusals apart. An empty allowlist
/// refuses every host — the LAN surface's fail-closed default
/// when the embedder did not parameterise one.
pub async fn host_allowlist_middleware(
    State(allowlist): State<Arc<Vec<String>>>,
    req: Request,
    next: Next,
) -> Response {
    let header_host = req
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok());
    let host = header_host.or_else(|| req.uri().authority().map(|a| a.as_str()));

    match host {
        Some(host) if host_allowed(&allowlist, host) => next.run(req).await,
        Some(host) => {
            tracing::warn!(
                host = %host,
                method = %req.method(),
                path = %req.uri().path(),
                "refused a request whose Host is not on this mount's allowlist - \
                 a browser can be steered at this socket by DNS rebinding, so only \
                 the names the service is for are accepted"
            );
            (
                StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "error": "invalid_host",
                    "message": "this API only answers to its configured host names",
                })),
            )
                .into_response()
        }
        None => {
            tracing::warn!(
                method = %req.method(),
                path = %req.uri().path(),
                "refused a request with no Host header and no :authority"
            );
            (
                StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "error": "missing_host",
                    "message": "this API requires a Host header naming this service",
                })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "mount_tests.rs"]
mod tests;

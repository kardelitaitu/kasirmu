//! License server verification and activation client for ADR #9.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice C5: license_verification deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: exemplary — RSA-2048 PKCS1v15/SHA-256 with build-embedded key; BOOTSTRAP_FREE sentinel honoured in every profile but ONLY for a Free-tier row, the policy living in TenantSubscription::verify_signature since 19-09-26 (this module's own debug short-circuit stays any-payload); every server response signature-verified BEFORE trust; credentials travel only in Authorization headers (documented body-log-leak rationale); timeouts on all 5 HTTP clients (10/30/15/15s); api_key persisted plaintext in tenant_subscription (local threat model, COR-17/30 family)
next: none | perf: N/A
*/
//!
//! This module handles:
//! - RSA-2048 PKCS1v15 signature verification of signed subscriptions
//! - HTTP client calls to the PocketBase license server for activation,
//!   renewal, and status checks.
//!
//! The public key is embedded at build time via `LICENSE_PUBLIC_KEY_PEM`.
//! The server URL is `LICENSE_SERVER_URL` with env var override.

use std::collections::HashMap;

use foundation::identity::classify_identity;
use foundation::time_verdict::{Boundary, deadline_verdict};
use serde::{Deserialize, Serialize};

// Tests build signed fixtures through `use super::*`.
#[cfg(test)]
pub(crate) use base64::Engine;
#[cfg(test)]
pub(crate) use rsa::PublicKey;
#[cfg(test)]
pub(crate) use rsa::pkcs1v15::VerifyingKey;
#[cfg(test)]
pub(crate) use rsa::signature::Verifier;
#[cfg(test)]
pub(crate) use sha2::Sha256;

/// Origin attestation — proving a server origin is really kasir.mu.
pub mod attestation;
/// Licence revocation list payload, verification and fetch.
pub mod crl;
/// Desktop device-link client (ADR #54 §2.5): PKCE plus the link calls
/// against the licence server. Extracted from kasirmu-core non-db;
/// kasirmu-core re-exports it so existing paths are unchanged.
pub mod desktop_link;
/// Server origin resolution (ADR #55).
pub mod server_origin;
/// Service health contracts and the license-server classifier.
pub mod service_health;

pub use error::LicenseError;
mod error;

/// The license server URL embedded at build time.
///
/// Points at the unified deployment (auth + sync on one host, ADR #11): the old
/// standalone `oz-pos-license-service` was folded into it. This is an alias for
/// [`crate::server_origin::MAIN_SERVER_ORIGIN`] — the single compiled definition
/// of the origin lives in `server_origin` (ADR #55).
pub const LICENSE_SERVER_URL: &str = crate::server_origin::MAIN_SERVER_ORIGIN;

/// The RSA-2048 public key in PEM format, embedded at build time.
///
/// This key corresponds to the private key held by the `PocketBase`
/// license server. It is generated once and embedded in every POS
/// binary release.
///
/// In development/test builds, this defaults to a placeholder key.
/// Replace with the production public key before release.
pub const LICENSE_PUBLIC_KEY_PEM: &str = include_str!("../oz-license.key.pub");

/// Return the license server URL, respecting the env var override.
///
/// Delegates to [`crate::server_origin::resolve_origin`] so the precedence table
/// has exactly one implementation. A blank or malformed override is ignored
/// rather than producing an empty base URL.
pub fn license_server_url() -> String {
    // One precedence implementation for the whole app: the settings surface
    // reports the same value through attestation::resolved_origin.
    crate::attestation::resolved_origin().url
}

/// The one builder every license-server HTTP client starts from: no
/// env/system proxy (a proxy would receive the bearer api key and the
/// license-key/fingerprint bodies, in cleartext on an http base) and
/// no redirects (reqwest's default follows up to 10 hops to any
/// target, stripping only its known sensitive headers — a
/// 307-preserved body would reach the redirect target). The resolved
/// license origin is the only origin a request may reach; a 3xx
/// answer surfaces to the caller as a refusal. Callers keep their
/// existing timeouts (builder- or request-level) and surface a
/// builder failure as an error — never a plain-client fallback,
/// which would restore proxy honouring and redirect following.
pub(crate) fn hardened_http_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
}

/// Result of pinging the license server's unauthenticated health endpoint.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicensePingResult {
    /// Whether the server answered with a 2xx. Deliberately unchanged by
    /// the addition of [`Self::state`]: existing callers render a connected
    /// pill from this field, and redefining it would silently recolour a
    /// degraded server as healthy everywhere at once. `ok` answers "did the
    /// HTTP call succeed"; `state` answers "is the service well". They
    /// disagree exactly when the server is up and reporting a broken
    /// subsystem, which is the case that used to be invisible.
    pub ok: bool,
    /// Status text (e.g. "Connected", "Connection refused", ...).
    pub status: String,
    /// Round-trip latency in milliseconds, if the ping succeeded.
    pub latency_ms: Option<u64>,
    /// The health state, from the payload rather than the status code.
    pub state: crate::service_health::HealthState,
    /// What is wrong, when [`Self::state`] is not
    /// [`HealthState::Operational`](crate::service_health::HealthState::Operational).
    pub cause: Option<String>,
}

/// Ping the license server's `/api/health` endpoint to verify reachability.
///
/// Unlike activation/renew/status, this needs NO credentials — the health
/// route returns `{"status":"ok"}` unauthenticated. The login/lock-screen
/// connection pill uses it so it shows green as soon as the auth server is
/// reachable, before any license is activated.
pub async fn ping_license_server() -> LicensePingResult {
    ping_license_server_at(&license_server_url()).await
}

/// `ping_license_server` against an explicit base URL — the seam tests
/// drive with a loopback stub; production always passes the resolved origin.
pub(crate) async fn ping_license_server_at(base_url: &str) -> LicensePingResult {
    use crate::service_health::{HealthState, classify_license_health};

    let health_url = format!("{}/api/health", base_url.trim_end_matches('/'));
    let start = std::time::Instant::now();
    let client = hardened_http_client_builder()
        .timeout(std::time::Duration::from_secs(10))
        .build();
    match client {
        Ok(client) => match client.get(&health_url).send().await {
            Ok(resp) => {
                // Measured before the body read, so latency stays a
                // round-trip figure and not a download figure.
                let latency = start.elapsed().as_millis() as u64;
                let code = resp.status().as_u16();
                let ok = resp.status().is_success();
                // Read the body on a failure too. The server answers 503
                // *with* its full health payload when its database is down,
                // and that body is the only thing distinguishing "up but
                // unhealthy" from "not there". Discarding it is what made
                // the two render identically.
                let parsed = resp
                    .text()
                    .await
                    .ok()
                    .and_then(|t| serde_json::from_str(&t).ok());
                let (state, cause) = classify_license_health(code, parsed.as_ref());
                let status = match state {
                    HealthState::Operational => format!("Connected ({latency}ms)"),
                    HealthState::Degraded => format!(
                        "Degraded: {} ({latency}ms)",
                        cause.clone().unwrap_or_else(|| "reported degraded".into())
                    ),
                    other => format!(
                        "{}: {}",
                        other.as_str(),
                        cause.clone().unwrap_or_else(|| format!("HTTP {code}"))
                    ),
                };
                LicensePingResult {
                    ok,
                    status,
                    latency_ms: Some(latency),
                    state,
                    cause,
                }
            }
            Err(e) => LicensePingResult {
                ok: false,
                status: format!("Connection failed: {e}"),
                latency_ms: None,
                state: HealthState::Unavailable,
                cause: Some("connection failed".into()),
            },
        },
        Err(e) => LicensePingResult {
            ok: false,
            status: format!("HTTP client init failed: {e}"),
            latency_ms: None,
            state: HealthState::Unavailable,
            cause: Some("http client init failed".into()),
        },
    }
}

/// Extract a human-readable error message from a JSON error body
/// returned by the license server.
///
/// The server returns errors as `{"error": "message"}`. This helper
/// extracts the `error` field so the user sees the clean message
/// (e.g. "Wrong email or phone number") instead of the raw JSON blob.
///
/// Falls back to the raw body string if parsing fails.
fn extract_server_error(body: &str) -> String {
    if let Ok(obj) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(msg) = obj.get("error").and_then(|v| v.as_str())
    {
        return msg.to_string();
    }
    body.to_string()
}

// ── Request/Response types ──────────────────────────────────────────

/// Request body for `POST /api/v1/license/activate`.
#[derive(Clone, Serialize)]
pub struct ActivateLicenseRequest {
    /// The license key purchased by the customer.
    pub key: String,
    /// The machine/hardware fingerprint.
    pub machine_id: String,
    /// The contact email (used as primary tenant identifier).
    pub email: String,
    /// The contact phone number for the licensee.
    pub phone: String,
    /// The segmented-trial vertical (C2.1, subscription-tiers.md §4). Only
    /// read by the server for trial keys: `None`/blank → 14-day Plus trial,
    /// `"restaurant"`/`"cafe"` → 14-day Pro trial, `"enterprise_referral"`
    /// → 30-day Pro trial. Paid keys ignore it — a client-supplied value
    /// never shortens or downgrades a paid license. Omitted from the body
    /// when unset so generic activations stay byte-identical.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub trial_vertical: Option<String>,
    /// The vertical-bundle id (C3.2, subscription-tiers.md §3).
    /// `restaurant_starter` unlocks the kds workspace type at the Plus
    /// tier. Mirrors `trial_vertical`'s trust boundary: the server only
    /// honors it for trial keys — a client-supplied bundle never widens a
    /// paid license. Omitted from the body when unset.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub bundle_id: Option<String>,
    /// The device-level hardware fingerprint (SPEC-2026-TRIAL-LOCK): the
    /// "hw_" + SHA-256 hex of the same hardware anchor `machine_id`
    /// derives from, stable across reinstalls. Unlike `machine_id` (the
    /// same digest truncated to 15 chars and persisted per-installation),
    /// the fingerprint is the full digest in the spec's canonical form, so
    /// the server's one-trial-per-device lock can key on it even after a
    /// wiped Settings table. The server falls back to `machine_id` when
    /// omitted and never gates PAID keys with the trial lock — sending it
    /// is always safe. Omitted from the body when unset.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub hardware_fingerprint: Option<String>,
    /// The `api_key` of an existing tenant, required when re-activating
    /// an installation whose tenant was previously activated (H1 audit
    /// fix). New tenants omit this on the first activation; the server
    /// issues a new `api_key` in the response which must be persisted
    /// locally and re-sent on every subsequent activation call.
    /// `None` for first activation; `Some(api_key)` for re-activation.
    ///
    /// The key is sent in the `Authorization: Bearer <api_key>` header
    /// (see [`activate_license`]) and is deliberately NEVER serialized
    /// into the request body — a body credential leaks into CDN /
    /// webserver access logs that capture request bodies.
    #[serde(skip_serializing, default)]
    pub api_key: Option<String>,
}
impl std::fmt::Debug for ActivateLicenseRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivateLicenseRequest")
            .field("key", &"<redacted>")
            .field("machine_id", &self.machine_id)
            .field("email", &self.email)
            .field("phone", &self.phone)
            .field("trial_vertical", &self.trial_vertical)
            .field("bundle_id", &self.bundle_id)
            .field("hardware_fingerprint", &self.hardware_fingerprint)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Response from `POST /api/v1/license/activate`.
#[derive(Clone, Deserialize)]
pub struct ActivateLicenseResponse {
    /// The signed subscription payload (JSON string).
    pub signed_payload: String,
    /// Base64-encoded RSA-2048 signature.
    pub signature: String,
    /// The Tenant ID returned by the server.
    #[serde(default)]
    pub tenant_id: String,
    /// The API key for subsequent renew/status calls.
    #[serde(default)]
    pub api_key: String,
}
impl std::fmt::Debug for ActivateLicenseResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivateLicenseResponse")
            .field("signed_payload", &"<redacted>")
            .field("signature", &"<redacted>")
            .field("tenant_id", &self.tenant_id)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Request body for `POST /api/v1/license/renew`.
#[derive(Serialize, Deserialize)]
pub struct RenewLicenseRequest {
    /// The tenant ID.
    pub tenant_id: String,
    /// The API key obtained during activation. Sent in the
    /// `Authorization: Bearer <api_key>` header (see [`renew_license`])
    /// and deliberately NEVER serialized into the request body — a body
    /// credential leaks into CDN / webserver access logs that capture
    /// request bodies.
    #[serde(default, skip_serializing)]
    pub api_key: String,
    /// The new license key.
    pub key: String,
    /// This installation’s machine fingerprint (ADR #57 §2.5).
    ///
    /// Sent so the server can refuse a renewal to a DEVICE whose build
    /// failed its fingerprint check, rather than refusing the whole
    /// TENANT — the distinction §2.5 turns on: a merchant with one
    /// tampered till must not lose the others.
    ///
    /// `#[serde(default)]` so an older client (which sends none) still
    /// parses server-side and is judged exactly as before — this field can
    /// only ever ADD a refusal, never remove one.
    #[serde(default)]
    pub machine_id: String,
}
impl std::fmt::Debug for RenewLicenseRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenewLicenseRequest")
            .field("tenant_id", &self.tenant_id)
            .field("api_key", &"<redacted>")
            .field("key", &"<redacted>")
            .field("machine_id", &self.machine_id)
            .finish()
    }
}

/// Response from `POST /api/v1/license/renew`.
#[derive(Clone, Deserialize)]
pub struct RenewLicenseResponse {
    /// The signed subscription payload (JSON string).
    pub signed_payload: String,
    /// Base64-encoded RSA-2048 signature.
    pub signature: String,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for RenewLicenseResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenewLicenseResponse")
            .field("signed_payload", &self.signed_payload)
            .field("signature", &"<redacted>")
            .finish()
    }
}

/// Response from `POST /api/v1/license/status`.
#[derive(Clone, Deserialize)]
pub struct LicenseStatusResponse {
    /// The tenant ID.
    pub tenant_id: String,
    /// The subscription status.
    pub status: String,
    /// The tier key (free, pro, premium, enterprise).
    pub tier: String,
    /// Whether the subscription is active.
    pub active: bool,
    /// Whether **this device** has been revoked by a tenant admin
    /// (ADR #58 §2.4a.2).
    ///
    /// Server-authored, from `tenant_machines.revoked_at` for the `machine_id`
    /// this client sent. `#[serde(default)]` so a server that predates the
    /// field parses as `false` — the pre-existing behaviour, never a lockout.
    ///
    /// The verdict is only meaningful when the client actually sent a
    /// non-empty `machine_id`; with no machine id the server cannot resolve a
    /// row and answers `false`. That is the fail-open direction §2.4 requires.
    #[serde(default)]
    pub device_revoked: bool,
    /// Whether the hardware fingerprint matched the registered machine record (ADR #58 §2.4).
    #[serde(default)]
    pub hardware_verified: Option<bool>,
    /// Rotated hardware token issued by the licence server upon attestation (ADR #58 §2.4).
    #[serde(default)]
    pub hardware_token: Option<String>,
    /// When the subscription expires (RFC 3339).
    #[serde(default)]
    pub expires_at: Option<String>,
    /// When the grace period ends (RFC 3339).
    #[serde(default)]
    pub grace_until: Option<String>,
    /// Tier location quota, primary wire name. The 1g rename made this
    /// the license-server wire name; the server dual-emits both names at
    /// the same value during the client rotation window, and pre-rename
    /// servers send only `max_stores`. Resolve with
    /// [`Self::effective_max_locations`] — a bare `serde(alias)` cannot
    /// be used here because serde rejects a document carrying BOTH
    /// names (duplicate field), which is exactly the dual-emit shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_locations: Option<i64>,
    /// Legacy pre-rename wire name (`max_stores`), kept so payloads from
    /// un-upgraded servers keep parsing; the server sends it alongside
    /// `max_locations` with the same value during the rotation window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stores: Option<i64>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for LicenseStatusResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LicenseStatusResponse")
            .field("tenant_id", &self.tenant_id)
            .field("status", &self.status)
            .field("tier", &self.tier)
            .field("active", &self.active)
            .field("device_revoked", &self.device_revoked)
            .field("hardware_verified", &self.hardware_verified)
            .field("hardware_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("grace_until", &self.grace_until)
            .field("max_locations", &self.max_locations)
            .field("max_stores", &self.max_stores)
            .finish()
    }
}

impl SignedSubscriptionPayload {
    /// The location quota regardless of which wire name carried it.
    /// 0 when neither name is present — the pre-1g `#[serde(default)]`
    /// behavior (0 reads as unlimited server-side).
    pub fn effective_max_locations(&self) -> i64 {
        self.max_locations.or(self.max_stores).unwrap_or(0)
    }
}

impl LicenseStatusResponse {
    /// The location quota regardless of which wire name carried it.
    /// 0 when neither name is present — the pre-1g `#[serde(default)]`
    /// behavior (0 reads as unlimited server-side).
    pub fn effective_max_locations(&self) -> i64 {
        self.max_locations.or(self.max_stores).unwrap_or(0)
    }
}

/// The subscription payload structure signed by the license server.
/// Matches the Go `SubscriptionPayload` struct in `apps/license-server/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedSubscriptionPayload {
    /// The tenant ID.
    pub tenant_id: String,
    /// The tier key (free, pro, premium, enterprise).
    pub tier_key: String,
    /// The subscription status.
    pub status: String,
    /// Tier location quota, primary 1g wire name
    /// (Go `SubscriptionPayload.MaxLocations`). See the field docs on
    /// [`LicenseStatusResponse`] for the dual-name compat shape; resolve
    /// with [`Self::effective_max_locations`] and persist into the local
    /// `max_locations` column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_locations: Option<i64>,
    /// Legacy pre-rename wire name, dual-emitted by the Go side with the
    /// same value during the rotation window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stores: Option<i64>,
    /// Maximum POS register instances allowed.
    #[serde(default)]
    pub max_pos_instances: i64,
    /// List of workspace types allowed.
    #[serde(default)]
    pub allowed_types: Vec<String>,
    /// C4.3: Add-on identifiers purchased with this license.
    /// Add-ons extend tier capabilities (e.g. `advanced_analytics`,
    /// `priority_support`). The list is additive to the base tier quotas.
    #[serde(default)]
    pub addons: Vec<String>,
    /// When the subscription becomes active.
    pub starts_at: String,
    /// When the subscription expires.
    pub expires_at: String,
    /// When the offline grace period ends (`expires_at` + 14 days).
    pub grace_until: String,
    /// When this payload was issued.
    pub issued_at: String,
    /// Phase C (todo-global-saas-2.md): whether this subscription period is
    /// a trial. Defaults to `false` when the field is absent, which is both
    /// a paid subscription and any payload signed before Phase C — the
    /// additive wire change needs no dual-read. The tier/quota answer is
    /// unaffected: a trial tier still resolves to Free.
    #[serde(default)]
    pub is_trial: bool,
    /// When the trial ends, RFC3339, from the signed payload. `None` when
    /// the field is absent or empty (i.e. not a trial, or a pre-Phase-C
    /// payload). Validated by `TenantSubscription` in kasirmu-core
    /// rather than here: an unparseable value fails closed to `None`.
    #[serde(default)]
    pub trial_ends_at: Option<String>,
    /// Phase D1 (todo-global-saas-2.md): the server's explicit
    /// per-feature instructions, keyed by the canonical
    /// `AvailabilityFeature` wire name (e.g.
    /// `"supports_analytics"`). `Some(false)` withholds where the tier
    /// would allow, `Some(true)` grants beyond tier, and a key that is
    /// simply absent leaves the tier's own answer in place.
    ///
    /// `serde(default)` so a payload signed before Phase D1 — or one the
    /// current server emits today, since authoring is not yet wired —
    /// deserializes to an empty map rather than failing.
    #[serde(default)]
    pub features: HashMap<String, bool>,
}

/// Local verdict class for a signature-verified payload. The bridge
/// maps this onto its IPC status enum; the classification itself is
/// licence domain logic and lives here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalPayloadVerdict {
    /// Active status, inside the paid window.
    Valid,
    /// Inside the bounded grace window.
    GracePeriod,
    /// Inactive: explicit verdict, unknown status, malformed dates,
    /// or past the grace bound.
    Expired,
}

/// Classify a verified payload at `now`, with the tier's offline
/// grace window supplied by the caller (the tier table lives in
/// core): `(is_active, verdict, message, debug_forgivable_lapse)`.
///
/// Fail-closed on every axis a date ladder alone ignores: the
/// payload's own `status` is a server verdict (`paused`/`canceled`/
/// `revoked`/`expired` inactive whatever the dates say, unknown
/// statuses inactive), a malformed `expires_at`/`grace_until` is
/// inactive (substituting `now` reported perpetual grace),
/// grace is bounded by the earlier of expiry plus `grace_days`
/// and the signed `grace_until` (the server's own statement of
/// when offline grace ends — a locally recomputed tier window
/// must never grant past it, and a longer signed grace never
/// extends the tier window), and a
/// parseable `starts_at` still in the future (beyond the same
/// five-minute clock-skew tolerance the CRL freshness door allows)
/// is not yet valid — a scheduled or pre-issued period grants
/// nothing before it begins. A parseable `issued_at` beyond the
/// same tolerance is likewise not yet valid: producers mint it at
/// signing time, so a future issuance instant means the local
/// clock sits before the payload was issued (a rolled-back clock
/// replaying a re-signed payload inside its period). An empty or
/// unparseable `starts_at`/`issued_at` carries no such bound:
/// producers sign an empty string for an unset record field, so
/// the status verdict governs there. The
/// fourth element is true only for a plain date lapse of a
/// grant-carrying status — the one case a debug build may forgive.
pub fn local_payload_verdict(
    payload: &SignedSubscriptionPayload,
    now: chrono::DateTime<chrono::Utc>,
    grace_days: i64,
) -> (bool, LocalPayloadVerdict, Option<String>, bool) {
    let status = payload.status.trim().to_ascii_lowercase();
    match status.as_str() {
        "active" | "grace_period" => {}
        "paused" | "canceled" | "revoked" | "expired" => {
            return (
                false,
                LocalPayloadVerdict::Expired,
                Some(format!("License status is {status}.")),
                false,
            );
        }
        _ => {
            return (
                false,
                LocalPayloadVerdict::Expired,
                Some(format!("Unrecognized license status: {status}.")),
                false,
            );
        }
    }
    let (Ok(expires_at), Ok(grace_until)) = (
        chrono::DateTime::parse_from_rfc3339(&payload.expires_at),
        chrono::DateTime::parse_from_rfc3339(&payload.grace_until),
    ) else {
        return (
            false,
            LocalPayloadVerdict::Expired,
            Some("License payload carries a malformed expiry date.".into()),
            false,
        );
    };
    // Live exactly when the skew-tolerated present is still before
    // the named instant: the instant lies beyond now + tolerance.
    let tolerated_now = now
        .checked_add_signed(chrono::Duration::seconds(
            crate::crl::CRL_FUTURE_SKEW_TOLERANCE_SECS,
        ))
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC);
    if let Ok(starts_at) = chrono::DateTime::parse_from_rfc3339(&payload.starts_at) {
        let starts_at = starts_at.with_timezone(&chrono::Utc);
        if deadline_verdict(tolerated_now, starts_at, Boundary::Exclusive).is_live() {
            return (
                false,
                LocalPayloadVerdict::Expired,
                Some(format!(
                    "License is not yet valid. It starts on {}.",
                    starts_at.format("%Y-%m-%d")
                )),
                false,
            );
        }
    }
    if let Ok(issued_at) = chrono::DateTime::parse_from_rfc3339(&payload.issued_at) {
        let issued_at = issued_at.with_timezone(&chrono::Utc);
        if deadline_verdict(tolerated_now, issued_at, Boundary::Exclusive).is_live() {
            return (
                false,
                LocalPayloadVerdict::Expired,
                Some(format!(
                    "License is not yet valid. It was issued on {}.",
                    issued_at.format("%Y-%m-%d")
                )),
                false,
            );
        }
    }
    let expires_at = expires_at.with_timezone(&chrono::Utc);
    // try_days, not days: an absurd window must fail closed to the
    // expiry instant, and Duration::days panics out of range before
    // checked_add_signed ever gets to refuse.
    let tier_deadline = chrono::Duration::try_days(grace_days)
        .and_then(|window| expires_at.checked_add_signed(window))
        .unwrap_or(expires_at);
    // The signed bound caps the tier window in both directions:
    // `min` also keeps the overflow fail-close above intact,
    // since a failed window already collapsed to `expires_at`.
    let grace_deadline = tier_deadline.min(grace_until.with_timezone(&chrono::Utc));
    if status == "active" && deadline_verdict(now, expires_at, Boundary::Exclusive).is_live() {
        (true, LocalPayloadVerdict::Valid, None, false)
    } else if deadline_verdict(now, grace_deadline, Boundary::Exclusive).is_live() {
        (
            true,
            LocalPayloadVerdict::GracePeriod,
            Some(format!(
                "License expired on {}. You are in the grace period until {}.",
                expires_at.format("%Y-%m-%d"),
                grace_deadline.format("%Y-%m-%d")
            )),
            false,
        )
    } else {
        (
            false,
            LocalPayloadVerdict::Expired,
            Some(format!(
                "License expired on {}. Grace period ended on {}.",
                expires_at.format("%Y-%m-%d"),
                grace_deadline.format("%Y-%m-%d")
            )),
            true,
        )
    }
}

pub use crl::{
    CRL_FUTURE_SKEW_TOLERANCE_SECS, CrlEntry, CrlPayload, CrlResponse, ParsedCrlSets,
    crl_cache_decision, fetch_license_crl, is_revoked_in_crl_payload, merge_crl_payloads,
    parsed_crl_cache_for, store_parsed_crl_cache, verify_crl_signature,
    verify_crl_signature_with_pem, verify_license_signature, verify_license_signature_with_pem,
};

// ── HTTP Client Functions ───────────────────────────────────────────

/// Bind a signature-verified payload to the tenant it will be
/// stored under. Verification proves the server signed *some*
/// payload; without this check a genuine payload for another
/// tenant — replayed by a hijacked origin or returned by a
/// server fault — is stored verbatim, granting that tenant's
/// tier/quota/expiry under our tenant id and api_key. The
/// payload must parse and name exactly `expected_tenant`, itself
/// a canonical identity under [`classify_identity`] (non-blank,
/// unpadded, control-free -- never trimmed into a tenant the
/// payload did not name): the request tenant on renew, where the
/// producer signs `TenantID: req.TenantID`, and the response
/// tenant on activate, so the unsigned response field and the
/// signed payload cannot disagree about whose licence this is.
fn verify_payload_tenant(
    signed_payload: &str,
    expected_tenant: &str,
    door: &str,
) -> Result<(), LicenseError> {
    let payload: SignedSubscriptionPayload = serde_json::from_str(signed_payload).map_err(|e| {
        LicenseError::InvalidSubscriptionSignature(format!(
            "{door} payload does not parse as a subscription: {e}"
        ))
    })?;
    if classify_identity(expected_tenant).is_err() || payload.tenant_id != expected_tenant {
        return Err(LicenseError::InvalidSubscriptionSignature(format!(
            "{door} payload names a different tenant than the one being bound"
        )));
    }
    Ok(())
}

/// Activate a license key with the `PocketBase` license server.
///
/// POSTs to `/api/v1/license/activate` with the license key, tenant ID,
/// and machine fingerprint. Returns the signed subscription and API key.
///
/// # Arguments
/// * `req` - The activation request with license key and tenant info.
///
/// # Returns
/// The activation response containing `signed_payload`, signature, and `api_key`.
pub async fn activate_license(
    req: &ActivateLicenseRequest,
) -> Result<ActivateLicenseResponse, LicenseError> {
    activate_license_at(&license_server_url(), req).await
}

/// `activate_license` against an explicit base URL (test seam).
pub(crate) async fn activate_license_at(
    base_url: &str,
    req: &ActivateLicenseRequest,
) -> Result<ActivateLicenseResponse, LicenseError> {
    let url = format!("{}/api/v1/license/activate", base_url.trim_end_matches('/'));
    let client = hardened_http_client_builder()
        .build()
        .map_err(|e| LicenseError::Internal(format!("activate client: {e}")))?;

    let mut request = client.post(&url);
    // The api_key authenticates the caller as the tenant admin on
    // re-activations; it travels in the Authorization header (never the
    // body, which access logs capture). First activations have no key yet.
    if let Some(api_key) = &req.api_key {
        request = request.bearer_auth(api_key);
    }
    let resp = request
        .json(req)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| {
            let msg = format!("license server unreachable: {e}");
            tracing::warn!("activation: {msg}");
            LicenseError::Internal(msg)
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let msg = extract_server_error(&body);
        let err = format!("activation failed ({status}): {msg}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    let result: ActivateLicenseResponse = resp.json().await.map_err(|e| {
        let msg = format!("failed to parse activation response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })?;

    // Verify the returned signature before trusting it.
    if let Err(e) = verify_license_signature(&result.signed_payload, &result.signature) {
        tracing::warn!("activation signature verification failed: {e}");
        return Err(e);
    }
    verify_payload_tenant(&result.signed_payload, &result.tenant_id, "activation")?;

    Ok(result)
}

/// Renew an existing subscription with the license server.
///
/// POSTs to `/api/v1/license/renew` with the tenant ID and API key.
pub async fn renew_license(
    req: &RenewLicenseRequest,
) -> Result<RenewLicenseResponse, LicenseError> {
    renew_license_at(&license_server_url(), req).await
}

/// `renew_license` against an explicit base URL (test seam).
pub(crate) async fn renew_license_at(
    base_url: &str,
    req: &RenewLicenseRequest,
) -> Result<RenewLicenseResponse, LicenseError> {
    let url = format!("{}/api/v1/license/renew", base_url.trim_end_matches('/'));
    let client = hardened_http_client_builder()
        .build()
        .map_err(|e| LicenseError::Internal(format!("renewal client: {e}")))?;

    let resp = client
        .post(&url)
        .bearer_auth(&req.api_key)
        .json(req)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| {
            let msg = format!("license server unreachable: {e}");
            tracing::warn!("renewal: {msg}");
            LicenseError::Internal(msg)
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let msg = extract_server_error(&body);
        let err = format!("renewal failed ({status}): {msg}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    let result: RenewLicenseResponse = resp.json().await.map_err(|e| {
        let msg = format!("failed to parse renewal response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })?;

    if let Err(e) = verify_license_signature(&result.signed_payload, &result.signature) {
        tracing::warn!("renewal signature verification failed: {e}");
        return Err(e);
    }
    verify_payload_tenant(&result.signed_payload, &req.tenant_id, "renewal")?;

    Ok(result)
}

/// Check the current license status from the license server.
///
/// POSTs to `/api/v1/license/status` with the `api_key` carried in an
/// `Authorization: Bearer <api_key>` header. The server authenticates the
/// caller by this header alone (no `tenant_id` path parameter). Moving
/// the credential out of the URL into a header prevents it from being
/// captured in webserver access logs, CDN logs, browser history, or
/// `Referer` request headers.
///
/// The body carries `machine_id`, which the server needs to resolve this
/// device's `tenant_machines` row and answer `device_revoked`
/// (ADR #58 §2.4a.2). Before that field was sent, the server's device lookup
/// never ran and the verdict was always `false` — a revocation capability
/// that existed at both endpoints and was never joined up.
///
/// An **empty** `machine_id` is sent as-is rather than omitted: the server
/// skips its lookup on an empty value and answers `device_revoked: false`,
/// which is the fail-open direction (no machine identity means no verdict,
/// never a lockout).
///
/// # Arguments
/// * `api_key` - The API key returned by the activation response, used
///   to authenticate this status check.
/// * `machine_id` - The persisted machine fingerprint (`keys::MACHINE_ID`),
///   used by the server to identify this device.
/// * `build_fingerprint` - Optional APK signing certificate fingerprint (Android).
/// * `hardware_fingerprint` - Optional hardware fingerprint (`keys::HARDWARE_FINGERPRINT`).
/// * `hardware_token` - Optional hardware token previously minted by server (`keys::HARDWARE_TOKEN`).
pub async fn check_license_status(
    api_key: &str,
    machine_id: &str,
    build_fingerprint: Option<&str>,
    hardware_fingerprint: Option<&str>,
    hardware_token: Option<&str>,
) -> Result<LicenseStatusResponse, LicenseError> {
    check_license_status_at(
        &license_server_url(),
        api_key,
        machine_id,
        build_fingerprint,
        hardware_fingerprint,
        hardware_token,
    )
    .await
}

/// `check_license_status` against an explicit base URL (test seam).
pub(crate) async fn check_license_status_at(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    build_fingerprint: Option<&str>,
    hardware_fingerprint: Option<&str>,
    hardware_token: Option<&str>,
) -> Result<LicenseStatusResponse, LicenseError> {
    let url = format!("{}/api/v1/license/status", base_url.trim_end_matches('/'));
    let client = hardened_http_client_builder()
        .build()
        .map_err(|e| LicenseError::Internal(format!("status check client: {e}")))?;

    // ADR #57 §2.1: the APK signing-certificate fingerprint rides this call.
    // `None` omits the field entirely rather than sending an empty string, so a
    // server can distinguish "this platform has no fingerprint" (desktop, or an
    // unpinnable install) from "a fingerprint existed and was blank".
    //
    // Sending it is always fail-open: the server classifies an absent or
    // malformed value as `unknown`, never `mismatch` (§2.2), so a device that
    // cannot produce one is never refused a renewal for it.
    let mut body = serde_json::json!({ "machine_id": machine_id });
    if let Some(fp) = build_fingerprint {
        body["build_fingerprint"] = serde_json::Value::String(fp.to_string());
    }
    if let Some(hw_fp) = hardware_fingerprint {
        body["hardware_fingerprint"] = serde_json::Value::String(hw_fp.to_string());
    }
    if let Some(hw_tok) = hardware_token {
        body["hardware_token"] = serde_json::Value::String(hw_tok.to_string());
    }

    let resp = client
        .post(&url)
        .bearer_auth(api_key)
        .json(&body)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| {
            let msg = format!("license server unreachable: {e}");
            tracing::warn!("status check: {msg}");
            LicenseError::Internal(msg)
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let msg = extract_server_error(&body);
        let err = format!("status check failed ({status}): {msg}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    resp.json().await.map_err(|e| {
        let msg = format!("failed to parse status response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })
}

/// Response from the pause/resume subscription endpoint.
#[derive(Debug, Deserialize)]
pub struct PauseResumeResponse {
    /// New subscription status ("paused" or "active").
    pub status: String,
    /// Tier key that was paused/resumed.
    pub tier_key: String,
    /// When the subscription was paused (only present on pause response).
    pub paused_at: Option<String>,
    /// When the pause expires (only present on pause response).
    pub paused_until: Option<String>,
}

/// Pause a subscription for 1–3 months.
///
/// Calls `POST /api/v1/license/pause` with `pause_months` in the body.
/// The subscription transitions to `paused` status with `paused_at` and
/// `paused_until` timestamps.
pub async fn pause_subscription(
    api_key: &str,
    pause_months: u8,
) -> Result<PauseResumeResponse, LicenseError> {
    pause_subscription_at(&license_server_url(), api_key, pause_months).await
}

/// `pause_subscription` against an explicit base URL (test seam).
pub(crate) async fn pause_subscription_at(
    base_url: &str,
    api_key: &str,
    pause_months: u8,
) -> Result<PauseResumeResponse, LicenseError> {
    let url = format!("{}/api/v1/license/pause", base_url.trim_end_matches('/'));
    let client = hardened_http_client_builder()
        .build()
        .map_err(|e| LicenseError::Internal(format!("pause client: {e}")))?;
    let body = serde_json::json!({ "pause_months": pause_months });

    let resp = client
        .post(&url)
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(15))
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            let msg = format!("license server unreachable: {e}");
            tracing::warn!("pause: {msg}");
            LicenseError::Internal(msg)
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let msg = extract_server_error(&body);
        let err = format!("pause failed ({status}): {msg}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    resp.json().await.map_err(|e| {
        let msg = format!("failed to parse pause response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })
}

/// Resume a paused subscription.
///
/// Calls `POST /api/v1/license/resume`. The subscription transitions
/// back to `active` and the pause fields are cleared.
pub async fn resume_subscription(api_key: &str) -> Result<PauseResumeResponse, LicenseError> {
    resume_subscription_at(&license_server_url(), api_key).await
}

/// `resume_subscription` against an explicit base URL (test seam).
pub(crate) async fn resume_subscription_at(
    base_url: &str,
    api_key: &str,
) -> Result<PauseResumeResponse, LicenseError> {
    let url = format!("{}/api/v1/license/resume", base_url.trim_end_matches('/'));
    let client = hardened_http_client_builder()
        .build()
        .map_err(|e| LicenseError::Internal(format!("resume client: {e}")))?;

    let resp = client
        .post(&url)
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| {
            let msg = format!("license server unreachable: {e}");
            tracing::warn!("resume: {msg}");
            LicenseError::Internal(msg)
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let msg = extract_server_error(&body);
        let err = format!("resume failed ({status}): {msg}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    resp.json().await.map_err(|e| {
        let msg = format!("failed to parse resume response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })
}

#[cfg(test)]
#[path = "license_verification_tests.rs"]
mod tests;

//! Licence revocation: the CRL payload, its verification, and the revocation cache.
//!
//! Split out of `license_verification.rs` on 2026-09-28. A revoked licence must stop
//! working even when the machine is OFFLINE, so the CRL is shipped as a SIGNED
//! payload that is verified with the same RSA public key as the subscription
//! itself - never with a key carried in the response it is verifying.
//!
//! Invariant: revocation is checked against the CACHED CRL as well as a fresh one,
//! and absence of an entry means NOT revoked (fail-open on the list, fail-closed
//! on the signature). The signature check is the trust boundary; the cache is
//! only a transport optimisation.

// `base64::Engine` is the TRAIT providing `.decode()`; importing only the value
// types gives `E0599: no method named 'decode'`.
use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use base64::Engine;
use rsa::PublicKey;
use rsa::pkcs1v15::VerifyingKey;

use rsa::signature::Verifier;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::LicenseError;

use super::{LICENSE_PUBLIC_KEY_PEM, license_server_url};

// ── In-Memory Parsed CRL Cache ──────────────────────────────────────

/// Pre-indexed sets for O(1) CRL membership checks without repeated deserialization.
#[derive(Debug, Clone, Default)]
pub struct ParsedCrlSets {
    /// Set of revoked tenant identifiers.
    pub revoked_tenants: HashSet<String>,
    /// Set of revoked machine/device identifiers.
    pub revoked_devices: HashSet<String>,
    /// Set of revoked license key SHA-256 hex digests.
    pub revoked_key_hashes: HashSet<String>,
}

impl From<&CrlPayload> for ParsedCrlSets {
    fn from(crl: &CrlPayload) -> Self {
        let revoked_tenants = crl.revoked_tenants.iter().cloned().collect();
        let revoked_devices = crl.revoked_devices.iter().cloned().collect();
        let mut revoked_key_hashes = HashSet::with_capacity(crl.entries.len());
        for entry in &crl.entries {
            if !entry.key_hash.is_empty() {
                revoked_key_hashes.insert(entry.key_hash.clone());
            } else if !entry.key.is_empty() {
                // Old-server payload: cleartext present, hash absent.
                // Derive the digest and drop the cleartext — it is
                // never stored or re-emitted.
                use sha2::Digest;
                revoked_key_hashes.insert(hex::encode(Sha256::digest(entry.key.as_bytes())));
            }
        }
        Self {
            revoked_tenants,
            revoked_devices,
            revoked_key_hashes,
        }
    }
}

impl ParsedCrlSets {
    /// Query revocation status against pre-indexed sets in O(1) time.
    pub fn is_revoked(
        &self,
        license_key: Option<&str>,
        tenant_id: Option<&str>,
        machine_id: Option<&str>,
    ) -> bool {
        // 1. Check tenant ID
        if let Some(tid) = tenant_id
            && self.revoked_tenants.contains(tid)
        {
            return true;
        }

        // 2. Check machine ID
        if let Some(mid) = machine_id
            && self.revoked_devices.contains(mid)
        {
            return true;
        }

        // 3. Check license key by SHA-256 hex digest (hash-only CRL)
        if let Some(key) = license_key {
            use sha2::Digest;
            let mut hasher = Sha256::new();
            hasher.update(key.as_bytes());
            let key_hash = hex::encode(hasher.finalize());
            if self.revoked_key_hashes.contains(&key_hash) {
                return true;
            }
        }

        false
    }
}

/// Global cache holding the raw JSON string and pre-indexed sets of the latest cached CRL.
static PARSED_CRL_CACHE: RwLock<Option<(String, Arc<ParsedCrlSets>)>> = RwLock::new(None);

// ── Certificate / Licence Revocation List (CRL) ───────────────────────

/// An entry in the Certificate/Licence Revocation List (ADR #58 §2.1/§2.2).
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrlEntry {
    /// Legacy cleartext key from old-server payloads. Parsed for
    /// backward compatibility (its digest is derived), never
    /// serialised: the public CRL and the local cache are hash-only.
    #[serde(default, skip_serializing)]
    pub key: String,
    /// SHA-256 hex digest of the key. Defaulted: a legacy entry may
    /// omit it entirely, in which case the digest is derived from
    /// the cleartext `key` instead of refusing the whole payload.
    #[serde(default)]
    pub key_hash: String,
    /// Tenant ID associated with the key if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// RFC 3339 timestamp when the key was revoked.
    pub revoked_at: String,
    /// Reason or notes associated with the revocation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Redacted: the legacy cleartext `key` never prints (check-secret-debug
/// gate); `key_hash` is the public handle and stays.
impl std::fmt::Debug for CrlEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrlEntry")
            .field(
                "key",
                &if self.key.is_empty() {
                    "<absent>"
                } else {
                    "<redacted>"
                },
            )
            .field("key_hash", &self.key_hash)
            .field("tenant_id", &self.tenant_id)
            .field("revoked_at", &self.revoked_at)
            .field("reason", &self.reason)
            .finish()
    }
}

/// The cryptographically signed CRL payload issued by the license server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrlPayload {
    /// Issuer identifier (e.g. "kasir.mu").
    pub issuer: String,
    /// RFC 3339 timestamp when this CRL was minted.
    pub issued_at: String,
    /// List of revoked license key entries.
    #[serde(default)]
    pub entries: Vec<CrlEntry>,
    /// List of revoked tenant IDs.
    #[serde(default)]
    pub revoked_tenants: Vec<String>,
    /// List of revoked machine IDs.
    #[serde(default)]
    pub revoked_devices: Vec<String>,
}

/// Response returned by GET /api/v1/license/crl.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrlResponse {
    /// Canonical JSON string of `CrlPayload`.
    pub payload: String,
    /// Base64 RSA-2048 `PKCS1v15` SHA-256 signature over payload.
    pub signature: String,
}

/// Redacted: neither the signature nor the raw payload prints — a legacy
/// payload embeds cleartext revoked keys (check-secret-debug gate).
impl std::fmt::Debug for CrlResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrlResponse")
            .field("payload", &"<redacted>")
            .field("signature", &"<redacted>")
            .finish()
    }
}

// ── Signature Verification ──────────────────────────────────────────

/// Verify an RSA-2048 `PKCS1v15` SHA-256 signature over a payload.
///
/// This is the core verification function used by the POS to validate
/// signed subscriptions from the license server.
///
/// # Arguments
/// * `payload` - The JSON payload that was signed.
/// * `signature_base64` - The base64-encoded RSA signature.
///
/// # Returns
/// `Ok(())` if the signature is valid, or `Err(LicenseError::InvalidSubscriptionSignature)`.
pub fn verify_license_signature(payload: &str, signature_base64: &str) -> Result<(), LicenseError> {
    // BOOTSTRAP_FREE is a sentinel for single-store deployments without a license server. It is seeded by
    // the INITIAL SCHEMA, not by a later migration: crates/kasirmu-core/migrations/20260813_init.sql:1514, whose
    // generated PostgreSQL twin repeats it at 20260813_init.pg.sql:2101 — edit the .sql and re-run
    // python3 scripts/db/generate-pg-migration.py; never hand-edit the .pg.sql. (The "(from migration 061)"
    // note above the seed, and the older copy of this comment, cite a pre-squash number: no file numbered 061
    // exists in crates/kasirmu-core/migrations.)
    //
    // This short-circuit is the DEBUG one, and it accepts the sentinel for any payload. The profile that
    // matters is release, and release no longer reaches this function carrying a sentinel: the policy now
    // lives in `TenantSubscription::verify_signature` (subscription.rs), which honours the sentinel in EVERY
    // profile but only for a Free-tier row. A sentinel-signed row claiming a paid tier therefore still falls
    // through to the base64 decode below and is rejected as an invalid symbol 95 at offset 9 — the '_' of
    // BOOTSTRAP_FREE — surfacing as LicenseError::InvalidSubscriptionSignature. Callers that hold nothing but a
    // payload and a signature string (this module's own tests) keep the permissive debug behaviour.
    #[cfg(debug_assertions)]
    if signature_base64 == "BOOTSTRAP_FREE" {
        return Ok(());
    }

    verify_license_signature_with_pem(payload, signature_base64, LICENSE_PUBLIC_KEY_PEM)
}

/// Verify an RSA-2048 PKCS1v15 SHA-256 signature over a payload with an
/// EXPLICIT public key PEM (ADR-81).
///
/// The embedded-key [`verify_license_signature`] is the production trust
/// anchor; this variant exists for the same reason
/// [`verify_crl_signature_with_pem`] does. A caller that holds its own public
/// key can verify without the repo key, which is what lets a test sign a
/// throwaway payload and then exercise the real verification path end to end.
/// Passing [`LICENSE_PUBLIC_KEY_PEM`] selects the cached embedded key, so this
/// is also the cheap path.
///
/// The signature covers `payload` EXACTLY as passed — no canonicalisation and
/// no re-serialisation before verification (ADR-81 §2).
pub fn verify_license_signature_with_pem(
    payload: &str,
    signature_base64: &str,
    public_key_pem: &str,
) -> Result<(), LicenseError> {
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_base64)
        .map_err(|e| {
            LicenseError::InvalidSubscriptionSignature(format!(
                "failed to decode base64 signature: {e}"
            ))
        })?;

    let signature = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice()).map_err(|e| {
        LicenseError::InvalidSubscriptionSignature(format!("invalid RSA signature format: {e}"))
    })?;

    if public_key_pem == LICENSE_PUBLIC_KEY_PEM {
        // Use cached VerifyingKey which handles SHA-256 hashing internally
        // (matching SigningKey, O-M09).
        get_embedded_verifying_key()?
            .verify(payload.as_bytes(), &signature)
            .map_err(|e| {
                LicenseError::InvalidSubscriptionSignature(format!(
                    "RSA signature verification failed: {e}"
                ))
            })?;
        return Ok(());
    }

    use rsa::pkcs8::DecodePublicKey;

    let public_key = PublicKey::from_public_key_pem(public_key_pem).map_err(|e| {
        LicenseError::InvalidSubscriptionSignature(format!("failed to load public key: {e}"))
    })?;
    VerifyingKey::<Sha256>::new(public_key)
        .verify(payload.as_bytes(), &signature)
        .map_err(|e| {
            LicenseError::InvalidSubscriptionSignature(format!(
                "RSA signature verification failed: {e}"
            ))
        })?;

    Ok(())
}

/// Return the cached RSA-2048 verifying key for the embedded public key PEM.
///
/// Parsing the PEM and constructing the `VerifyingKey` involves ASN.1 DER decoding
/// and big-integer modulus/exponent parsing. Caching it in a `OnceLock` eliminates
/// constant re-parsing on every subscription check and CRL validation (O-M09).
fn get_embedded_verifying_key() -> Result<&'static VerifyingKey<Sha256>, LicenseError> {
    static KEY: std::sync::OnceLock<Result<VerifyingKey<Sha256>, String>> =
        std::sync::OnceLock::new();
    let res = KEY.get_or_init(|| {
        use rsa::pkcs8::DecodePublicKey;
        PublicKey::from_public_key_pem(LICENSE_PUBLIC_KEY_PEM)
            .map(VerifyingKey::<Sha256>::new)
            .map_err(|e| format!("failed to load embedded public key: {e}"))
    });
    match res {
        Ok(vk) => Ok(vk),
        Err(e) => Err(LicenseError::InvalidSubscriptionSignature(e.clone())),
    }
}

/// Load the RSA-2048 public key from the embedded PEM, cached via `OnceLock` (O-M09).
#[allow(dead_code)]
pub fn load_public_key() -> Result<PublicKey, LicenseError> {
    static KEY: std::sync::OnceLock<Result<PublicKey, String>> = std::sync::OnceLock::new();
    let res = KEY.get_or_init(|| {
        use rsa::pkcs8::DecodePublicKey;
        PublicKey::from_public_key_pem(LICENSE_PUBLIC_KEY_PEM)
            .map_err(|e| format!("failed to load embedded public key: {e}"))
    });
    match res {
        Ok(pk) => Ok(pk.clone()),
        Err(e) => Err(LicenseError::InvalidSubscriptionSignature(e.clone())),
    }
}

/// Verify an RSA-2048 `PKCS1v15` SHA-256 signature over a CRL payload using the embedded public key.
///
/// Returns the verified and deserialized [`CrlPayload`].
pub fn verify_crl_signature(
    payload_json: &str,
    signature_base64: &str,
) -> Result<CrlPayload, LicenseError> {
    verify_crl_signature_with_pem(payload_json, signature_base64, LICENSE_PUBLIC_KEY_PEM)
}

/// Verify an RSA-2048 `PKCS1v15` SHA-256 signature over a CRL payload using an explicit public key PEM.
pub fn verify_crl_signature_with_pem(
    payload_json: &str,
    signature_base64: &str,
    public_key_pem: &str,
) -> Result<CrlPayload, LicenseError> {
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_base64)
        .map_err(|e| {
            LicenseError::InvalidSubscriptionSignature(format!(
                "failed to decode CRL base64 signature: {e}"
            ))
        })?;

    let signature = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice()).map_err(|e| {
        LicenseError::InvalidSubscriptionSignature(format!("invalid CRL RSA signature format: {e}"))
    })?;

    if public_key_pem == LICENSE_PUBLIC_KEY_PEM {
        let verifying_key = get_embedded_verifying_key()?;
        verifying_key
            .verify(payload_json.as_bytes(), &signature)
            .map_err(|e| {
                LicenseError::InvalidSubscriptionSignature(format!(
                    "CRL RSA signature verification failed: {e}"
                ))
            })?;
    } else {
        use rsa::pkcs8::DecodePublicKey;

        let public_key = PublicKey::from_public_key_pem(public_key_pem).map_err(|e| {
            LicenseError::InvalidSubscriptionSignature(format!("failed to load public key: {e}"))
        })?;
        let verifying_key = VerifyingKey::<Sha256>::new(public_key);
        verifying_key
            .verify(payload_json.as_bytes(), &signature)
            .map_err(|e| {
                LicenseError::InvalidSubscriptionSignature(format!(
                    "CRL RSA signature verification failed: {e}"
                ))
            })?;
    }

    let payload: CrlPayload = serde_json::from_str(payload_json).map_err(|e| {
        LicenseError::Internal(format!("failed to parse verified CRL payload JSON: {e}"))
    })?;

    Ok(payload)
}

/// How far ahead of the local clock a CRL's `issued_at` may sit before
/// it is treated as future-dated and refused as a cache floor. Server
/// and client clocks disagree by seconds in practice; five minutes
/// absorbs that without letting a poisoned list starve genuine ones.
pub const CRL_FUTURE_SKEW_TOLERANCE_SECS: i64 = 300;

/// Union of two CRLs' revocations, keeping `base`'s issuer/issued_at.
/// Revocation is monotone within a freshness instant: merging can only
/// add names, never drop one a verified list already named.
pub fn merge_crl_payloads(base: &CrlPayload, other: &CrlPayload) -> CrlPayload {
    // An entry revokes by one digest: the carried
    // `key_hash`, or — for a legacy cleartext entry, whose `key_hash`
    // is empty — the digest derived from `key`, exactly as
    // `ParsedCrlSets` derives it. Deduping on the raw `key_hash`
    // field collapsed every legacy entry onto the empty string, so
    // the union silently dropped distinct cleartext revocations.
    fn entry_revocation_digest(entry: &CrlEntry) -> String {
        if !entry.key_hash.is_empty() {
            entry.key_hash.clone()
        } else if !entry.key.is_empty() {
            use sha2::Digest;
            hex::encode(Sha256::digest(entry.key.as_bytes()))
        } else {
            String::new()
        }
    }
    let mut merged = base.clone();
    for entry in &other.entries {
        let digest = entry_revocation_digest(entry);
        if !merged
            .entries
            .iter()
            .any(|e| entry_revocation_digest(e) == digest)
        {
            merged.entries.push(entry.clone());
        }
    }
    for list in [
        (&mut merged.revoked_tenants, &other.revoked_tenants),
        (&mut merged.revoked_devices, &other.revoked_devices),
    ] {
        for item in list.1 {
            if !list.0.contains(item) {
                list.0.push(item.clone());
            }
        }
    }
    merged
}

/// Freshness decision for an incoming verified CRL: the payload whose
/// revocations must be enforced now, and whether it may replace the
/// cache. `issued_at` values are parsed as instants here; an
/// unparseable value has no instant and cannot prove freshness.
///
/// - Older than the cache: enforce the cached list, store nothing —
///   a replayed pre-revocation list must not un-revoke anyone.
/// - Same instant as the cache: enforce and store the UNION. The
///   server mints at second precision, so two different lists can
///   share an `issued_at`; replacing on equality let a same-second
///   replay drop a revocation the cached list named.
/// - Future-dated beyond [`CRL_FUTURE_SKEW_TOLERANCE_SECS`] or
///   unparseable: enforce the union with the cache for this call (a
///   signed list naming us still revokes), but store nothing — a
///   future `issued_at` cached as the floor would refuse every
///   genuine CRL minted before it, starving revocation updates.
/// - Cached list unusable as a floor (future-dated beyond the
///   tolerance, or unparseable): enforce the union and store it
///   under the incoming list's instant. Refusing to store a
///   future-dated list does not stop a floor becoming future-dated
///   after storage — correlated clock skew at mint/store time, an
///   older build without the guard — and from then on every
///   genuine list reads as older than the cache, starving new
///   revocations until real time passes the poisoned instant.
///   The union keeps revocation monotone (a replayed old list
///   cannot un-revoke through this door), and storing it under
///   the sane incoming instant lets the next genuine list replace
///   it normally.
/// - Otherwise (newer, or no cache): enforce and store it, so
///   a genuine un-revocation still lands.
pub fn crl_cache_decision(
    cached: Option<&CrlPayload>,
    incoming: &CrlPayload,
    now_unix: i64,
) -> (CrlPayload, bool) {
    let issued_unix = |c: &CrlPayload| {
        chrono::DateTime::parse_from_rfc3339(&c.issued_at)
            .map(|d| d.timestamp())
            .ok()
    };
    let cached_issued_unix = cached.and_then(issued_unix);
    let incoming_issued_unix = issued_unix(incoming);
    let union_with_cached = |incoming: &CrlPayload| match cached {
        Some(cached) => merge_crl_payloads(cached, incoming),
        None => incoming.clone(),
    };
    let future_bound = now_unix.saturating_add(CRL_FUTURE_SKEW_TOLERANCE_SECS);
    match incoming_issued_unix {
        None => (union_with_cached(incoming), false),
        Some(issued) if issued > future_bound => (union_with_cached(incoming), false),
        Some(issued) => match (cached, cached_issued_unix) {
            // The cached side is judged too: a floor that is
            // future-dated beyond tolerance or unparseable cannot
            // prove freshness, so it must not starve this genuine
            // list (older-than-cache) or drop its own revocations
            // (replace). Union, stored under the incoming instant.
            (Some(cached), cached_issued)
                if cached_issued.is_none_or(|floor| floor > future_bound) =>
            {
                (merge_crl_payloads(incoming, cached), true)
            }
            (Some(cached), Some(cached_issued)) if issued < cached_issued => {
                (cached.clone(), false)
            }
            (Some(_), Some(cached_issued)) if issued == cached_issued => {
                (union_with_cached(incoming), true)
            }
            _ => (incoming.clone(), true),
        },
    }
}

/// Fetch the Certificate/Licence Revocation List from the licence server.
///
/// Hits `GET /api/v1/license/crl` unauthenticated with a 15-second timeout.
pub async fn fetch_license_crl(base_url: Option<&str>) -> Result<CrlResponse, LicenseError> {
    let default_url = license_server_url();
    let base = base_url.unwrap_or(&default_url).trim_end_matches('/');
    let url = format!("{base}/api/v1/license/crl");
    let client = crate::hardened_http_client_builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| LicenseError::Internal(format!("failed to build HTTP client: {e}")))?;

    let resp = client.get(&url).send().await.map_err(|e| {
        let msg = format!("license server CRL unreachable: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let err = format!("CRL fetch failed ({status}): {body}");
        tracing::warn!("{err}");
        return Err(LicenseError::Internal(err));
    }

    resp.json().await.map_err(|e| {
        let msg = format!("failed to parse CRL response: {e}");
        tracing::warn!("{msg}");
        LicenseError::Internal(msg)
    })
}

/// Check whether a given license key, tenant, or machine is revoked in a [`CrlPayload`].
pub fn is_revoked_in_crl_payload(
    crl: &CrlPayload,
    license_key: Option<&str>,
    tenant_id: Option<&str>,
    machine_id: Option<&str>,
) -> bool {
    let sets = ParsedCrlSets::from(crl);
    sets.is_revoked(license_key, tenant_id, machine_id)
}

/// Store pre-indexed CRL sets under their raw JSON, for the core cache lane.
pub fn store_parsed_crl_cache(json: String, sets: Arc<ParsedCrlSets>) {
    if let Ok(mut write_guard) = PARSED_CRL_CACHE.write() {
        *write_guard = Some((json, sets));
    }
}

/// The pre-indexed sets for `json`, when the in-memory cache holds that
/// exact payload.
pub fn parsed_crl_cache_for(json: &str) -> Option<Arc<ParsedCrlSets>> {
    let read_guard = PARSED_CRL_CACHE.read().ok()?;
    match &*read_guard {
        Some((cached_raw, sets)) if cached_raw == json => Some(Arc::clone(sets)),
        _ => None,
    }
}

#[cfg(test)]
#[path = "crl_tests.rs"]
mod tests;

//! Subscription tier definitions, signature verification, quota
//! enforcement, clock rollback detection, and offline grace period
//! for ADR #5 (Subscription Tier & Entitlement Architecture).
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice C5: subscription deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: exemplary — RSA verification delegated to license_verification; 30s clock-skew tolerance (tightened from M1 audit finding, documented); ledger-based rollback detection (MAX over sales+audit_log); canceled never in grace, entitlement reverts to Free out-of-grace; from_db unknown -> Free (fail-closed for entitlements); typed QuotaError with actionable upgrade messaging; signature field verified before use by callers
next: none | perf: N/A
*/
//!
//! The `tenant_subscription` table lives in the global database. This
//! module provides the Rust types and logic for reading that table,
//! verifying its cryptographic signature, and enforcing tier limits
//! when creating stores and workspace instances.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use foundation::time_verdict::{Boundary, deadline_verdict};

use crate::error::CoreError;

/// Maximum clock skew tolerance before detecting tampering (30 seconds).
///
/// Tightened from the previous 5-minute window (M1 audit finding) to
/// catch clock-rollback bypass attempts sooner. 30s is the smallest
/// value that still absorbs typical RTC drift on consumer hardware
/// without producing false positives on slow or paused devices.
const CLOCK_SKEW_TOLERANCE_SECONDS: i64 = 30;

/// The signature the initial schema seeds for an install that has never
/// consulted a licence server.
///
/// Seeded at `crates/kasirmu-core/migrations/20260813_init.sql:1514` — whose
/// generated PostgreSQL twin repeats it at `20260813_init.pg.sql:2101`, so
/// edit the `.sql` and re-run `scripts/db/generate-pg-migration.py` — which means
/// it is present on every fresh install, desktop and tablet alike.
///
/// It is not a signature. It is a marker meaning "no licence has been
/// activated here yet", and [`TenantSubscription::verify_signature`] is the
/// only place that gives it any meaning.
pub const BOOTSTRAP_FREE_SIGNATURE: &str = "BOOTSTRAP_FREE";

// ── Instance Status ─────────────────────────────────────────────────

/// Three-state status for workspace instances, replacing the old
/// `is_active` boolean (ADR #4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceStatus {
    /// Normal operating register — fully functional.
    Active,
    /// Suspended automatically by subscription downgrade or offline
    /// grace expiration. Historical data preserved; register cannot
    /// accept new sales until restored.
    QuotaSuspended,
    /// Manually deleted/deactivated by an admin.
    Archived,
}

impl InstanceStatus {
    /// Parse from the database TEXT column.
    pub fn from_db(s: &str) -> Self {
        match s {
            "active" => Self::Active,
            "quota_suspended" => Self::QuotaSuspended,
            "archived" => Self::Archived,
            _ => Self::Active, // Default for unknown values
        }
    }

    /// Return the database representation.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::QuotaSuspended => "quota_suspended",
            Self::Archived => "archived",
        }
    }
}

// ── Subscription Tier ────────────────────────────────────────────────

/// Tier definitions live in `foundation` since 2026-12-31
/// (core-ceiling extraction); re-exported so
/// `kasirmu_core::subscription::tier::…` paths are unchanged.
pub use foundation::subscription_tier as tier;
pub use tier::SubscriptionTier;

// ── Subscription Row ──────────────────────────────────────────────────

/// A row from the `tenant_subscription` table.
///
/// `Debug` is implemented by hand below — not derived — because three of
/// these fields are credential material.
#[derive(Clone)]
pub struct TenantSubscription {
    /// The unique identifier of the tenant.
    pub tenant_id: String,
    /// The subscription tier (Free, Plus, Pro, Premium, Enterprise).
    pub tier: SubscriptionTier,
    /// The subscription status (e.g. "active", "canceled").
    pub status: String,
    /// The optional expiration timestamp in RFC 3339 format.
    pub expires_at: Option<String>,
    /// The maximum number of locations allowed for this tenant. Rust field
    /// aligned with the `max_locations` column (renamed from `max_stores`
    /// by migration 20260906); the SIGNED payload keeps its own wire names.
    pub max_locations: i64,
    /// The maximum number of POS instances allowed for this tenant.
    pub max_pos_instances: i64,
    /// A JSON string listing the workspace types allowed on this tier.
    pub allowed_types_json: String,
    /// The cryptographic signature verifying the subscription.
    pub signature: String,
    /// The signed subscription payload from the license server (JSON).
    pub signed_payload: String,
    /// The API key for subsequent renew/status calls.
    pub api_key: String,
    /// The timestamp of the last update in RFC 3339 format.
    pub updated_at: String,
}

/// Hand-written `std::fmt::Debug` that redacts the three secret fields:
/// `api_key`, `signature` and `signed_payload`.
///
/// The derived impl printed all three. `api_key` used to be the worst of
/// them: `crates/kasirmu-bridge/src/license.rs` once stored the RAW server
/// response value on this struct while the settings row held the
/// machine-bound ciphertext, so the row carried the weaker of two copies of
/// one credential. It no longer does — since `5e054714e` both call sites
/// (`crates/kasirmu-bridge/src/license.rs:197` on activate, `crates/kasirmu-bridge/src/license.rs:466` on renew) hand
/// `store_subscription` four arguments and no key, so this struct never
/// receives one. That makes `signature` and `signed_payload` the live
/// secrets on this row and `api_key` the least of the three; all three stay
/// redacted. Those two are redacted for the
/// reason the tree already records at
/// `platform/core/src/settings/keys.rs` (`LICENSE_PAYLOAD`): replaying the
/// signed grant into another install re-binds a license, so it never
/// leaves the backend — and a `Debug` line is the backend's own exit.
///
/// Nothing formats this row today, so this commit prevents rather than
/// repairs: the idiomatic future log line for this value is
/// `tracing::debug!(?sub)`, and once the credential is in a log file no
/// front-end redaction can scrub it. Every other field stays printed so
/// the row remains debuggable for quota and sync work. The impl — rather
/// than no impl at all — is what `Debug` is needed for, but NOT because
/// tests compare this type: `TenantSubscription` derives `Clone` only and
/// implements no `PartialEq`, so no `assert_eq!` in the tree can name it
/// (the roughly forty `TenantSubscription { .. }` literals in the tests
/// CONSTRUCT rows, they do not assert against one). What actually depends
/// on `Debug` is the tests and callers that `unwrap()` / `expect` a loaded
/// row, which need it to panic WITH. A derived `Debug` would still satisfy
/// them, which is exactly why this hand-written one exists.
///
/// House precedent: `foundation/src/loyalty.rs` (`impl Debug for
/// GiftCard`, which redacted its `pin` until that field was removed on
/// 2026-09-29; the hand-written `Debug` there is the pattern, minus the
/// redaction arm the removal retired).
impl std::fmt::Debug for TenantSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TenantSubscription")
            .field("tenant_id", &self.tenant_id)
            .field("tier", &self.tier)
            .field("status", &self.status)
            .field("expires_at", &self.expires_at)
            .field("max_locations", &self.max_locations)
            .field("max_pos_instances", &self.max_pos_instances)
            .field("allowed_types_json", &self.allowed_types_json)
            .field("signature", &"<redacted>")
            .field("signed_payload", &"<redacted>")
            .field("api_key", &"<redacted>")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// The entitlement a signature-verified licence payload actually authorises
/// (ADR-81).
///
/// Built only from bytes whose RSA signature has just been checked, never from
/// a `tenant_subscription` column: this type is the single answer to "what did
/// the vendor sign for this tenant?". Its fields are the ones the payload
/// carries; the row's `status` is deliberately NOT here, because ADR-81 D4
/// keeps the server's unsigned lifecycle verdict writable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenceClaims {
    /// The tier the signed payload names (`free`, `pro`, `premium`, ...).
    pub tier_key: String,
    /// The expiry the signed payload names (RFC 3339; required on the wire).
    pub expires_at: String,
    /// Signed location allowance (`max_locations`, legacy `max_stores` fallback).
    pub max_locations: i64,
    /// Signed POS-register allowance.
    pub max_pos_instances: i64,
    /// Signed workspace-type allow-list, JSON-encoded as the column stores it.
    pub allowed_types_json: String,
}

impl LicenceClaims {
    /// Derive claims from a payload that has ALREADY been signature-verified.
    fn from_payload(payload: &kasirmu_license::SignedSubscriptionPayload) -> Self {
        Self {
            tier_key: payload.tier_key.clone(),
            expires_at: payload.expires_at.clone(),
            max_locations: payload.effective_max_locations(),
            max_pos_instances: payload.max_pos_instances,
            allowed_types_json: serde_json::to_string(&payload.allowed_types)
                .unwrap_or_else(|_| "[]".into()),
        }
    }

    /// The tier these claims authorise.
    pub fn tier(&self) -> SubscriptionTier {
        SubscriptionTier::from_db(&self.tier_key)
    }

    /// Whether `row`'s entitlement columns state something the payload does not.
    ///
    /// Only the signed fields are compared; `status` is excluded on purpose
    /// (ADR-81 D4).
    fn disagrees_with(&self, row: &TenantSubscription) -> bool {
        row.tier.tier_key() != self.tier_key.as_str()
            || row.expires_at.as_deref() != Some(self.expires_at.as_str())
            || row.max_locations != self.max_locations
            || row.max_pos_instances != self.max_pos_instances
            || row.allowed_types_json != self.allowed_types_json
    }
}

/// The one `tenant_subscription` row mapper, shared by the primary lookup
/// and the `default`-tenant fallback in [`TenantSubscription::load_with_public_key`]
/// so the two doors cannot drift apart on column order.
fn subscription_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TenantSubscription> {
    Ok(TenantSubscription {
        tenant_id: row.get(0)?,
        tier: SubscriptionTier::from_db(&row.get::<_, String>(1)?),
        status: row.get(2)?,
        expires_at: row.get(3)?,
        max_locations: row.get(4)?,
        max_pos_instances: row.get(5)?,
        allowed_types_json: row.get(6)?,
        signature: row.get(7)?,
        signed_payload: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        api_key: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        updated_at: row.get(10)?,
    })
}

impl TenantSubscription {
    /// Load the subscription for a tenant from the global database.
    ///
    /// The entitlement is re-derived from the row's signature-verified payload
    /// before it is returned (ADR-81 D1): see [`Self::verified_claims`]. A row
    /// whose columns disagree with its payload comes back AS THE PAYLOAD, and a
    /// row whose payload does not verify comes back as the FREE tier — the
    /// documented choice ADR-81 D2/D3 requires.
    pub fn load(conn: &rusqlite::Connection, tenant_id: &str) -> Result<Option<Self>, CoreError> {
        Self::load_with_public_key(conn, tenant_id, None)
    }

    /// [`Self::load`] verified against an explicit public key PEM (ADR-81).
    ///
    /// `None` selects the embedded vendor key - the production trust anchor.
    /// An explicit PEM exists for the same reason
    /// `kasirmu_license::verify_crl_signature_with_pem` does: a unit or
    /// integration test can sign with a throwaway keypair whose private half
    /// never leaves the test. Verification still covers the STORED bytes and
    /// the parse reads those same bytes, so an injected key cannot make a
    /// re-serialised document verify.
    pub fn load_with_public_key(
        conn: &rusqlite::Connection,
        tenant_id: &str,
        public_key_pem: Option<&str>,
    ) -> Result<Option<Self>, CoreError> {
        let mut stmt = conn.prepare(
            "SELECT tenant_id, tier_key, status, expires_at, max_locations,
                    max_pos_instances, allowed_types_json, signature, signed_payload,
                    api_key, updated_at
             FROM tenant_subscription
             WHERE tenant_id = ?1",
        )?;

        let result = stmt.query_row(params![tenant_id], subscription_from_row);

        match result {
            Ok(sub) => Ok(Some(sub.normalise_entitlement(public_key_pem))),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                if tenant_id == "default" {
                    // Fallback for provisioned linked terminals where the row was written
                    // under args.tenant_id (or server-assigned ID) instead of "default":
                    let mut fallback_stmt = conn.prepare(
                        "SELECT tenant_id, tier_key, status, expires_at, max_locations,
                                max_pos_instances, allowed_types_json, signature, signed_payload,
                                api_key, updated_at
                         FROM tenant_subscription
                         ORDER BY (CASE WHEN tenant_id = 'default' THEN 0 ELSE 1 END), updated_at DESC
                         LIMIT 1",
                    )?;
                    let fallback_result = fallback_stmt.query_row([], subscription_from_row);
                    match fallback_result {
                        Ok(sub) => Ok(Some(sub.normalise_entitlement(public_key_pem))),
                        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                        Err(e) => Err(CoreError::from(e)),
                    }
                } else {
                    Ok(None)
                }
            }
            Err(e) => Err(CoreError::from(e)),
        }
    }

    /// Verify the subscription signature using RSA-2048 PKCS1v15.
    ///
    /// The schema-seeded sentinel [`BOOTSTRAP_FREE_SIGNATURE`] is honoured in
    /// **every** build profile, because an unlicensed install is not an
    /// unlicensed *release*: shipping the sentinel in the schema and then
    /// refusing it in release left the app unable to reach a session at all.
    /// A release build now runs the seeded row as Free.
    ///
    /// The free-tier guard is what keeps the sentinel from becoming a
    /// signature that mints entitlements. A row claiming Plus/Pro/Premium/
    /// Enterprise while carrying the sentinel is not the row the schema
    /// seeded, so it falls through to RSA verification and is rejected in
    /// release. Granting Free is also granting nothing new: `from_db` maps
    /// unknown tiers to Free and `entitlements::build_entitlements` fails
    /// closed to Free, so the sentinel's ceiling is already the floor.
    ///
    /// The guard asks [`tier_key`](SubscriptionTier::tier_key) rather than
    /// comparing `tier` directly, because `tier_key` is where this module already
    /// decides what "free" means: it reports the deprecated `OneTime` variant
    /// as `free`, which is how its rows have always been treated. Comparing
    /// the enum instead would leave a sentinel-signed `one_time` row
    /// unloadable in release, and an unloadable row is *not* the safe
    /// direction here — `db::audit_security::record_security_event` records
    /// when `ent.loaded` is false, so refusing the row makes it record more,
    /// not less (see the asymmetry documented on that function).
    ///
    /// Debug behaviour is deliberately unchanged — the short-circuit in
    /// `verify_license_signature` still accepts the sentinel for *any*
    /// payload under `debug_assertions`, which is what keeps the
    /// sentinel-with-paid-tier fixtures in the test suites passing there.
    pub fn verify_signature(&self) -> Result<(), CoreError> {
        // INVARIANT, not a convenience (ADR #57 §2.6): the sentinel is accepted
        // WITHOUT cryptography, so the `tier_key() == "free"` half is the only
        // thing keeping it from being a downgrade-to-anything oracle. Any edit
        // that lets a NON-free tier reach this return is a full licence bypass —
        // a forged row could then claim Premium by writing 14 bytes.
        //
        // The invariant is pinned by `bootstrap_free_sentinel_never_verifies_a_
        // paid_tier`, and it must be tested HERE rather than against
        // `verify_license_signature`: that function carries a
        // `#[cfg(debug_assertions)]` short-circuit accepting the sentinel for
        // ANY payload, so a test written there would assert something the debug
        // build violates by design.
        //
        // The Free half is harmless rather than generous: a Free row confers
        // Free entitlements, which the caller already has, so accepting it
        // grants nothing.
        if self.signature == BOOTSTRAP_FREE_SIGNATURE && self.tier.tier_key() == "free" {
            return Ok(());
        }
        crate::license_verification::verify_license_signature(&self.signed_payload, &self.signature)
    }

    /// The entitlement a signed licence payload authorises (ADR-81).
    ///
    /// [`Self::verified_claims_with_key`] checks the RSA signature over the
    /// EXACT bytes stored in `signed_payload` and then parses THOSE bytes -
    /// never a re-serialisation of the parsed struct - so the claims returned
    /// are the claims that were signed.
    ///
    /// The three outcomes are deliberately distinct:
    ///
    /// * `Ok(None)` - the row carries no signed claim at all: it is the seeded
    ///   [`BOOTSTRAP_FREE_SIGNATURE`] row (every install starts here) or a
    ///   pre-payload row. Columns are the only record such a row has, and the
    ///   sentinel already caps it at Free ([`Self::verify_signature`]).
    /// * `Ok(Some(claims))` - the payload verified; these claims OUTRANK the
    ///   columns (ADR-81 D1).
    /// * `Err(..)` - a payload is present and does NOT verify (tampered, or a
    ///   signature issued for different bytes). Callers must fail to Free,
    ///   never to the columns and never to a block (ADR-81 D3).
    pub fn verified_claims(&self) -> Result<Option<LicenceClaims>, CoreError> {
        self.verified_claims_with_key(None)
    }

    /// [`Self::verified_claims`] against an explicit public key PEM.
    ///
    /// See [`Self::load_with_public_key`] for why the seam exists.
    pub fn verified_claims_with_key(
        &self,
        public_key_pem: Option<&str>,
    ) -> Result<Option<LicenceClaims>, CoreError> {
        // The schema sentinel is not a signature: it means "no licence has been
        // activated here". It authorises no claims, and the row it names is the
        // one shape that legitimately has no payload to read (D6).
        if self.signature == BOOTSTRAP_FREE_SIGNATURE {
            return Ok(None);
        }
        // Pre-payload rows (and rows written by a tool that kept only columns)
        // carry nothing to verify; there is no signed claim to disagree with.
        if self.signed_payload.trim().is_empty() {
            return Ok(None);
        }

        match public_key_pem {
            Some(pem) => crate::license_verification::verify_license_signature_with_pem(
                &self.signed_payload,
                &self.signature,
                pem,
            )?,
            None => crate::license_verification::verify_license_signature(
                &self.signed_payload,
                &self.signature,
            )?,
        }

        // Same bytes that were just verified: parsing the stored string, not a
        // re-serialised struct (ADR-81 section 2: canonicalisation is the contract).
        let payload: kasirmu_license::SignedSubscriptionPayload =
            serde_json::from_str(&self.signed_payload).map_err(|e| {
                CoreError::InvalidSubscriptionSignature(format!(
                    "verified payload is not a subscription payload: {e}"
                ))
            })?;

        Ok(Some(LicenceClaims::from_payload(&payload)))
    }

    /// Re-derive this row's entitlement from its signed payload (ADR-81 D1/D2).
    ///
    /// Payload wins, columns are reported, free is the floor:
    ///
    /// * verified claims -> those claims are applied over the columns; a
    ///   disagreement is logged as a security-relevant event (D2) and the row
    ///   still loads, because refusing to load buys no safety and costs the
    ///   revalidation path its row;
    /// * unverifiable payload -> FREE (D3), with tier/quota flattened and the
    ///   signature and payload left in place so the row stays visibly
    ///   unverifiable rather than looking freshly activated;
    /// * no signed claim at all -> untouched (sentinel / legacy shape).
    ///
    /// This runs on a READ path, so it never writes: recording "why" is the
    /// caller's job (the entitlement loader already surfaces
    /// `Entitlements::loaded == false` and the POS reports free). Writing an
    /// audit row here would recurse, because `record_security_event` builds
    /// entitlements, which load.
    fn normalise_entitlement(self, public_key_pem: Option<&str>) -> Self {
        match self.verified_claims_with_key(public_key_pem) {
            Ok(None) => self,
            Ok(Some(claims)) => {
                if claims.disagrees_with(&self) {
                    tracing::warn!(
                        tenant_id = %self.tenant_id,
                        signed_tier = %claims.tier_key,
                        column_tier = %self.tier.tier_key(),
                        "licence columns disagree with the verified payload; payload wins (ADR-81 D2)"
                    );
                }
                self.apply_claims(&claims)
            }
            Err(err) => {
                tracing::warn!(
                    tenant_id = %self.tenant_id,
                    error = %err,
                    "licence payload failed verification; entitlement is FREE (ADR-81 D3)"
                );
                self.degrade_to_free()
            }
        }
    }

    /// Overwrite the signed fields from verified claims.
    ///
    /// `status` is left alone: ADR-81 D4 keeps the server's unsigned lifecycle
    /// verdict writable, and it can only ever narrow the entitlement there
    /// (`effective_tier` downgrades canceled/revoked/paused/expired to Free).
    fn apply_claims(mut self, claims: &LicenceClaims) -> Self {
        self.tier = claims.tier();
        self.expires_at = Some(claims.expires_at.clone());
        self.max_locations = claims.max_locations;
        self.max_pos_instances = claims.max_pos_instances;
        self.allowed_types_json
            .clone_from(&claims.allowed_types_json);
        self
    }

    /// Fail to FREE (ADR-81 D3), keeping the signature and payload so the row
    /// stays visibly unverifiable.
    fn degrade_to_free(mut self) -> Self {
        self.tier = SubscriptionTier::Free;
        self.max_locations = 1;
        self.max_pos_instances = 1;
        self.allowed_types_json = "[]".into();
        self
    }

    /// The subscription POS write-gating should enforce against (ADR-81 D3).
    ///
    /// A MISSING row and an UNVERIFIABLE one both resolve to the free
    /// entitlement: an unverifiable licence is not a revoked one, and ADR-81
    /// forbids turning either into a hard block on selling. A row whose
    /// signature verifies is returned UNCHANGED, so a signed revocation, pause
    /// or out-of-grace expiry keeps the read-only bite it has today.
    ///
    /// A database read error never reaches this function - callers propagate it
    /// from [`Self::load`] - so a transient read fault cannot become an
    /// entitlement grant (ADR-81 D3).
    pub fn pos_entitlement_or_free(sub: Option<Self>) -> Self {
        match sub {
            Some(row) if row.verify_signature().is_ok() => row,
            _ => Self::bootstrap_free(),
        }
    }

    /// The server tenant a cached CRL is matched against for this row.
    ///
    /// Never `self.tenant_id`: that is the `tenant_subscription` ROW
    /// KEY, which activation always stores as `"default"` whatever
    /// tenant the server assigned, so matching a CRL against it meant
    /// a tenant revocation naming the real server tenant could never
    /// fire through [`Self::verify_signature_with_crl`] — the same
    /// conflation the bridge refresh door carried until slice24d.
    /// This mirrors that door's identity exactly: the stored
    /// `license.tenant_id` setting wins, the signed payload's tenant
    /// is the fallback for a half-seeded install whose tenant setting
    /// was never written, both are trimmed (a padded tenant would
    /// never match the server form), and when neither names a tenant
    /// the answer is `None` — no identity is invented, so an
    /// unactivated device matches no tenant revocation.
    ///
    /// The payload tenant is read before signature verification, as
    /// in the bridge: it only chooses which CRL entry can refuse
    /// this row, and a payload tampered to name a clean tenant still
    /// fails [`Self::verify_signature`] in the caller, so the
    /// unverified read cannot mint an entitlement.
    fn crl_tenant_identity(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<Option<String>, CoreError> {
        let stored_tenant =
            crate::settings::Settings::get(conn, crate::settings::keys::LICENSE_TENANT_ID)?
                .map(|tid| tid.trim().to_string())
                .filter(|tid| !tid.is_empty());
        if stored_tenant.is_some() {
            return Ok(stored_tenant);
        }
        Ok(
            serde_json::from_str::<serde_json::Value>(&self.signed_payload)
                .ok()
                .and_then(|v| v.get("tenant_id")?.as_str().map(String::from))
                .map(|tid| tid.trim().to_string())
                .filter(|tid| !tid.is_empty()),
        )
    }

    /// Verify the subscription signature and ensure neither tenant nor device is revoked in the CRL.
    ///
    /// Checks the cached Certificate/Licence Revocation List (ADR #58 §2.1/§2.2),
    /// matched against the SERVER tenant — the stored `license.tenant_id`
    /// setting, falling back to the signed payload's tenant — never the
    /// `tenant_subscription` row key. If the tenant or device is present
    /// in the CRL, or
    /// if the subscription status is already `"revoked"`, returns
    /// [`CoreError::LicenseRevoked`].
    pub fn verify_signature_with_crl(
        &self,
        conn: &rusqlite::Connection,
        machine_id: Option<&str>,
    ) -> Result<(), CoreError> {
        if self.status.trim().eq_ignore_ascii_case("revoked") {
            return Err(CoreError::LicenseRevoked(format!(
                "Tenant {} is marked revoked",
                self.tenant_id
            )));
        }

        let server_tenant = self.crl_tenant_identity(conn)?;
        if crate::license_verification::is_revoked_in_cached_crl(
            conn,
            None,
            server_tenant.as_deref(),
            machine_id,
        )? {
            return Err(CoreError::LicenseRevoked(format!(
                "Tenant {} or device is present in revoked list (CRL)",
                server_tenant.as_deref().unwrap_or(&self.tenant_id)
            )));
        }

        self.verify_signature()
    }

    /// Maximum ledger timestamp across `sales` and `audit_log`, as a
    /// canonical RFC3339 UTC string (`Utc::now()` if both are empty).
    /// This is the anti-rollback floor for subscription expiry, and
    /// it is an INSTANT maximum, not a string maximum: `created_at`
    /// spellings (offset, space, `Z`) rank differently as strings
    /// than as instants. Parsing and candidate choice live in
    /// `foundation::ledger_stamp`; the SQL stays here.
    pub fn compute_max_ledger_timestamp(conn: &rusqlite::Connection) -> Result<String, CoreError> {
        // MSL-32: both reads propagate. `.unwrap_or(None)` mapped every
        // `rusqlite::Error` to `None`, and `(None, None)` below is defined as
        // "the ledger is empty" -- so a failure to READ the ledger was
        // indistinguishable from an empty one and answered with `Utc::now()`.
        // That is the wall clock: the guard would then compare the OS clock
        // against itself and pass, and the fail-closed grace/tier callers would
        // credit the subscription rather than degrade it. A failed read is not
        // an empty ledger.
        let sales = Self::ledger_table_max(conn, "sales")?;
        let audit = Self::ledger_table_max(conn, "audit_log")?;
        Ok(foundation::ledger_stamp::choose_ledger_max(sales, audit)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()))
    }

    /// One table's ledger candidate. `table` is an internal
    /// constant, never caller input.
    fn ledger_table_max(
        conn: &rusqlite::Connection,
        table: &str,
    ) -> Result<Option<foundation::ledger_stamp::LedgerCandidate>, CoreError> {
        use foundation::ledger_stamp::{ledger_window_threshold, parse_ledger_stamp};
        let string_max: Option<String> =
            conn.query_row(&format!("SELECT MAX(created_at) FROM {table}"), [], |row| {
                row.get(0)
            })?;
        let Some(string_max) = string_max else {
            return Ok(None);
        };
        let Some(string_max_instant) = parse_ledger_stamp(&string_max) else {
            // Newest-spelled row unparseable: surface raw, fail closed.
            return Ok(Some((None, string_max)));
        };
        // The instant maximum can hide below the string maximum (an
        // offset spelling), but only within the window
        // `ledger_window_threshold` proves; scan it through the
        // `created_at` index instead of sorting the whole table on
        // every licence door. `unixepoch` parses these spellings;
        // garbage yields NULL and sorts last.
        let Some(threshold) = ledger_window_threshold(&string_max) else {
            return Ok(Some((Some(string_max_instant), string_max)));
        };
        let window_max: Option<String> = conn.query_row(
            &format!("SELECT created_at FROM {table} WHERE created_at >= ?1 ORDER BY unixepoch(created_at, 'subsec') DESC LIMIT 1"),
            params![threshold],
            |row| row.get(0),
        )?;
        // `unixepoch` and `parse_ledger_stamp` accept slightly
        // different spellings, so trust neither alone: take the
        // later parsed instant of the two candidates.
        let best = window_max
            .and_then(|raw| parse_ledger_stamp(&raw).map(|i| (i, raw)))
            .filter(|(i, _)| *i > string_max_instant);
        Ok(Some(
            best.map(|(i, raw)| (Some(i), raw))
                .unwrap_or((Some(string_max_instant), string_max)),
        ))
    }

    /// Validate that the system clock has not been rolled back.
    ///
    /// Compares the maximum ledger timestamp against `Utc::now()`.
    /// If the ledger has timestamps more than `CLOCK_SKEW_TOLERANCE`
    /// in the future relative to the wall clock, the system detects
    /// clock tampering and returns `CoreError::SystemClockTampered`.
    pub fn validate_clock_rollback(conn: &rusqlite::Connection) -> Result<(), CoreError> {
        let ledger_ts = Self::compute_max_ledger_timestamp(conn)?;
        let ledger_dt = chrono::DateTime::parse_from_rfc3339(&ledger_ts).map_err(|e| {
            CoreError::Internal(format!(
                "failed to parse ledger timestamp '{ledger_ts}': {e}"
            ))
        })?;
        let now_naive = chrono::Utc::now().naive_utc();
        let ledger_naive = ledger_dt.naive_utc();

        // If the ledger timestamp is further in the future than our
        // tolerance window, the clock has been rolled back.
        let delta = ledger_naive.signed_duration_since(now_naive).num_seconds();

        if delta > CLOCK_SKEW_TOLERANCE_SECONDS {
            return Err(CoreError::SystemClockTampered(format!(
                "Ledger timestamp {ledger_ts} is {delta}s ahead of system clock. \
                 Clock rollback detected — register locked until online cloud sync."
            )));
        }

        Ok(())
    }

    /// Check if the subscription is within the offline grace period.
    ///
    /// Free tier has no grace period (always "within grace" since it's free).
    /// Paid tiers get a per-tier offline grace (`offline_grace_days()`, see
    /// subscription-tiers.md §3 Support table) before quotas revert to Free.
    ///
    /// A canceled subscription is never within grace.
    ///
    /// Returns `true` if the subscription is still valid (not expired or
    /// within grace period).
    pub fn is_within_grace_period(&self) -> bool {
        self.is_within_grace_period_at(chrono::Utc::now())
    }

    /// Effective "now" for licence verdicts: the LATER of the wall clock
    /// and the maximum ledger timestamp.
    ///
    /// The ledger is a floor, not a freeze. Taking the ledger alone
    /// (the previous reading) held time at the last sale/audit row: a
    /// till idle since before expiry stayed "within grace" — paid tier,
    /// POS writable — indefinitely past the grace deadline, until some
    /// write happened to advance the ledger. Taking the wall clock
    /// alone would reopen the rollback bypass the ledger exists to
    /// close. The maximum keeps both directions honest: a rolled-back
    /// clock cannot go below the ledger, and a stale ledger cannot
    /// hold back a clock that has honestly moved on.
    ///
    /// `None` when the ledger cannot be read or parsed — callers fail
    /// closed, never substitute the wall clock alone (MSL-32).
    /// [`Self::validate_clock_rollback`] deliberately does NOT use
    /// this: it needs the raw ledger value to compare against the wall.
    fn effective_now(conn: &rusqlite::Connection) -> Option<chrono::DateTime<chrono::Utc>> {
        let ts = Self::compute_max_ledger_timestamp(conn).ok()?;
        let ledger = chrono::DateTime::parse_from_rfc3339(&ts)
            .ok()?
            .with_timezone(&chrono::Utc);
        Some(ledger.max(chrono::Utc::now()))
    }

    /// Check if the subscription is within grace evaluated against the
    /// effective licence time (see `effective_now`):
    /// max(wall clock, monotonic ledger time), protecting against local
    /// clock rollback or tampering while offline without freezing
    /// grace at the last ledger write.
    pub fn is_within_grace_period_for_connection(&self, conn: &rusqlite::Connection) -> bool {
        Self::effective_now(conn).is_some_and(|now| self.is_within_grace_period_at(now))
    }

    /// Check if the subscription is within grace evaluated against a specific RFC3339 timestamp.
    ///
    /// Useful for validating grace against a monotonic ledger timestamp (e.g. `compute_max_ledger_timestamp`)
    /// to detect and resist local system clock tampering/rollback.
    /// Fails closed to `false` if `reference_timestamp` cannot be parsed.
    pub fn is_within_grace_period_with_timestamp(&self, reference_timestamp: &str) -> bool {
        match chrono::DateTime::parse_from_rfc3339(reference_timestamp) {
            Ok(dt) => self.is_within_grace_period_at(dt.with_timezone(&chrono::Utc)),
            Err(_) => false,
        }
    }

    /// Check if the subscription is within grace evaluated at a specific UTC datetime.
    pub fn is_within_grace_period_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        // Canceled AND revoked are never within grace, for different reasons:
        //
        // - `canceled` is a billing outcome, and grace exists to keep a
        //   lapsed-but-paying merchant trading while they settle up. A canceled
        //   subscription has already been given its answer about the tier.
        // - `revoked` is an ABUSE verdict (ADR #58 §2.1). Grace would keep a
        //   banned register operating for the tier's whole offline window,
        //   which is precisely the sale the ban exists to stop.
        //
        // Both were one arm before ADR #58, and neither is a grace case — but
        // they are separate arms because the STATES they feed differ.
        //
        // MSL-13 adds `expired` and `paused` to this family. An EXPLICIT
        // server-written verdict about the grant must beat the date arithmetic:
        // the engine below derives a verdict from `expires_at`, while these four
        // statuses ARE the verdict. (`grace_period` is deliberately absent — it
        // is the server TELLING us the row is in grace, not out of it.)
        //
        // Before this arm, a row the server had marked `expired` while its
        // `expires_at` was still in the future was "within grace", so
        // `effective_tier` returned the PAID tier — and the quota gate
        // (`quota_gate::resolve_tier_fail_closed`), `/api/v1` product routes and
        // every `effective_tier()` reader granted full paid limits to a
        // subscription the server had already ended. `lifecycle_state` reported
        // `Expired` for the same row, which is what made the disagreement
        // visible.
        // `status` is written verbatim from an unsigned server response,
        // so match its spelling-normalised form: exact-lowercase matching
        // let a verdict spelled `Expired` keep the paid tier, while the
        // revoked checks already read the same verdict case-insensitively.
        // Only the two grant-carrying statuses reach the date engine.
        // Every other spelling — the four verdicts above, a tenant-axis
        // value (`suspended`) conflated into this column, or anything
        // unrecognised — fails closed, matching `lifecycle_state_at`'s
        // `Unavailable`. Answering on the date alone let an unknown
        // status with a future expiry keep the paid tier.
        let status = self.status.trim().to_ascii_lowercase();
        if !matches!(status.as_str(), "active" | "grace_period") {
            return false;
        }

        // Free tier — always within grace.
        if self.tier == SubscriptionTier::Free {
            return true;
        }

        if self.trial_lapsed_or_unreadable_at(now) {
            return false;
        }
        // No expiry — lifetime/perpetual license, but only for an
        // `active` row. A `grace_period` row with no expiry cannot be
        // bounded, so it must not read as perpetual grace.
        let Some(expires_at) = &self.expires_at else {
            return status == "active";
        };
        let expiry = match chrono::DateTime::parse_from_rfc3339(expires_at) {
            Ok(dt) => dt.with_timezone(&chrono::Utc),
            Err(_) => return false, // Unparseable expiry → assume expired
        };

        // Saturating: a max-adjacent expiry must not panic the verdict
        // (LICENCE-GRACE-ADD-OVERFLOW-01). Inclusive: grace runs
        // through the grace deadline instant itself.
        let grace_deadline =
            foundation::timezone::saturating_add_days(expiry, self.tier.offline_grace_days());
        deadline_verdict(now, grace_deadline, Boundary::Inclusive).is_live()
    }

    /// A defensive default for tenants without a subscription row — Free
    /// tier with an empty quota block (workspace types fall back to the
    /// tier defaults). Mirrors the bootstrap row the migration seeds.
    pub fn bootstrap_free() -> Self {
        Self {
            tenant_id: "default".into(),
            tier: SubscriptionTier::Free,
            status: "active".into(),
            expires_at: None,
            max_locations: 1,
            max_pos_instances: 1,
            allowed_types_json: "[]".into(),
            signature: BOOTSTRAP_FREE_SIGNATURE.into(),
            signed_payload: String::default(),
            api_key: String::default(),
            updated_at: String::default(),
        }
    }

    /// Whether the subscription currently allows the given workspace type.
    ///
    /// Honors the signed payload's quota block (`allowed_types_json` — e.g.
    /// a Plus + restaurant_starter bundle lists `kds`, C3.2), falling back
    /// to the tier's static defaults when the list is empty or unparseable
    /// (bootstrap `[]`, legacy rows). A grace-expired or canceled
    /// subscription reverts to the Free defaults regardless of the stored
    /// list — the entitlement the server granted no longer applies.
    pub fn allows_workspace_type(&self, type_key: &str) -> bool {
        self.allows_type_within(type_key, self.is_within_grace_period())
    }

    /// Ledger-time twin: rollback must not re-allow a lapsed bundle type.
    pub fn allows_workspace_type_for_connection(&self, conn: &Connection, type_key: &str) -> bool {
        self.allows_type_within(type_key, self.is_within_grace_period_for_connection(conn))
    }

    fn allows_type_within(&self, type_key: &str, within_grace: bool) -> bool {
        if !within_grace {
            return SubscriptionTier::Free.allows_workspace_type(type_key);
        }
        // Empty/`[]`/unparseable all fall back to tier defaults below.
        match serde_json::from_str::<Vec<std::borrow::Cow<'_, str>>>(&self.allowed_types_json) {
            Ok(types) if !types.is_empty() => types.iter().any(|t| t == type_key),
            _ => self.tier.allows_workspace_type(type_key),
        }
    }

    /// Parse the add-on identifiers from the signed subscription payload.
    ///
    /// Add-ons are stored as a JSON array of strings in the signed payload
    /// (e.g. `["advanced_analytics", "priority_support"]`). They are additive
    /// to the base tier quotas — a Plus subscriber with `advanced_analytics`
    /// gains analytics without upgrading to Pro.
    ///
    /// Returns an empty vec if the payload is empty or unparseable.
    pub fn addons(&self) -> Vec<String> {
        if self.signed_payload.is_empty() {
            return Vec::new();
        }
        // Direct deserialization extracting the "addons" array (O-M15).
        #[derive(serde::Deserialize)]
        struct AddonsOnly {
            addons: Option<Vec<String>>,
        }
        serde_json::from_str::<AddonsOnly>(&self.signed_payload)
            .ok()
            .and_then(|a| a.addons)
            .unwrap_or_default()
    }

    /// Check if the subscription has a specific add-on.
    ///
    /// Case-insensitive comparison against the `addons` list in the signed
    /// payload. Returns `false` for empty/unparseable payloads.
    pub fn has_addon(&self, addon: &str) -> bool {
        self.addons().iter().any(|a| a.eq_ignore_ascii_case(addon))
    }

    /// Trial deadline verdict: 0 grace days post-trial, and a trial
    /// flag with no usable deadline fails closed (the producer always
    /// emits `trial_ends_at` for a trial) instead of falling back to
    /// contract expiry plus tier grace.
    fn trial_lapsed_or_unreadable_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.is_trial() && self.trial_ends_at_datetime().is_none_or(|end| now > end)
    }

    /// Trial state carried by the signed payload (Phase C), parsed in one
    /// pass: `(is_trial, trial_ends_at)`.
    ///
    /// Read from the signed payload rather than a column — Phase C is
    /// deliberately JSON-only with no schema migration, and the payload is
    /// the signature-covered source of truth, so a tampered row cannot
    /// invent a trial. Everything that cannot be trusted fails closed to
    /// `(false, None)`: an empty or unparseable payload, an absent or
    /// wrongly-typed `is_trial`, an absent or empty `trial_ends_at` — and,
    /// the interesting case, a `trial_ends_at` that is not valid RFC3339.
    /// A trial whose end date cannot be parsed is not a trial we can warn
    /// about, so it reports as not-a-trial rather than as a trial with no
    /// deadline.
    fn parsed_trial(&self) -> (bool, Option<String>) {
        if self.signed_payload.is_empty() {
            return (false, None);
        }
        #[derive(serde::Deserialize)]
        struct TrialOnly {
            is_trial: Option<serde_json::Value>,
            trial_ends_at: Option<serde_json::Value>,
        }
        let Ok(trial) = serde_json::from_str::<TrialOnly>(&self.signed_payload) else {
            return (false, None);
        };
        let is_trial = trial.is_trial.and_then(|v| v.as_bool()).unwrap_or(false);
        if !is_trial {
            // A date without the flag is not a trial deadline: surfacing
            // it would put a trial end on a paid subscription in the
            // entitlements projection, which copies this verbatim.
            return (false, None);
        }
        let ends_at = trial
            .trial_ends_at
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|s| !s.is_empty())
            .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok());
        (is_trial, ends_at)
    }

    /// Whether the signed payload marks this period as a trial.
    ///
    /// Orthogonal to the tier on purpose: `SubscriptionTier::from_db("trial")`
    /// keeps resolving to Free, so this flag is the only thing that survives
    /// the collapse. See `Self::parsed_trial` for the fail-closed contract.
    #[must_use]
    pub fn is_trial(&self) -> bool {
        self.parsed_trial().0
    }

    /// When the trial ends, from the signed payload (`None` when this is
    /// not a trial, or when the date is absent or unparseable).
    ///
    /// Returned owned because it is parsed per call, like [`Self::addons`].
    #[must_use]
    pub fn trial_ends_at(&self) -> Option<String> {
        self.parsed_trial().1
    }

    /// When the trial ends, parsed as a UTC `DateTime` (`None` when this is
    /// not a trial, or when the date is absent or unparseable).
    #[must_use]
    pub fn trial_ends_at_datetime(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        // `trial_ends_at` already gates on the flag and RFC3339 validity.
        self.trial_ends_at()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
            .map(|dt| dt.with_timezone(&chrono::Utc))
    }

    /// The signed payload's explicit per-feature instructions (Phase D1).
    ///
    /// Keyed by the canonical [`crate::availability::AvailabilityFeature`]
    /// wire name. An absent `features` block, an empty one, an unparseable
    /// payload and a wrongly-typed value all yield NO override, leaving the
    /// tier's own answer in place. That direction is deliberate: an
    /// unreadable block must not hand out a feature nobody signed, and it
    /// must not withhold one either — silence is the only safe reading of
    /// data that cannot be trusted.
    ///
    /// Unknown keys are returned as-is but are inert, because every caller
    /// looks up by `AvailabilityFeature::as_str()`. The enum therefore stays
    /// the single source of the key vocabulary: a shortened alias such as
    /// `"analytics"` is not a recognised key and silently does nothing.
    ///
    /// Parsed from the signed payload like [`Self::addons`] and
    /// `Self::parsed_trial`, so the signature covers it and no migration
    /// is needed.
    #[must_use]
    pub fn payload_features(&self) -> std::collections::HashMap<String, bool> {
        if self.signed_payload.is_empty() {
            return std::collections::HashMap::new();
        }
        #[derive(serde::Deserialize)]
        struct FeaturesOnly {
            features: Option<std::collections::HashMap<String, bool>>,
        }
        serde_json::from_str::<FeaturesOnly>(&self.signed_payload)
            .ok()
            .and_then(|f| f.features)
            .unwrap_or_default()
    }

    /// The payload's instruction for one feature, or `None` when it has no
    /// opinion and the tier's answer stands.
    ///
    /// Pass `AvailabilityFeature::as_str()` — anything else is a lookup miss
    /// by design, not an error. A whole-block type error (e.g. `features`
    /// being a string) drops every entry rather than partially trusting the
    /// block.
    #[must_use]
    pub fn payload_feature_grant(&self, key: &str) -> Option<bool> {
        self.payload_features().get(key).copied()
    }

    /// Whether the subscription supports analytics, accounting for add-ons.
    ///
    /// Pro+ natively supports analytics. Plus gains analytics via the
    /// `advanced_analytics` add-on. Other tiers do not support analytics
    /// regardless of add-ons.
    pub fn supports_analytics_with_addons(&self) -> bool {
        if self.tier.supports_analytics() {
            return true;
        }
        matches!(self.tier, SubscriptionTier::Plus) && self.has_addon("advanced_analytics")
    }

    /// Determine the effective subscription tier after applying
    /// offline grace rules.
    ///
    /// - If the subscription has not expired (or is within the 14-day
    ///   grace period), returns the actual tier.
    /// - If the grace period has elapsed and the register is still
    ///   offline, returns `Free` (downgraded).
    pub fn effective_tier(&self) -> SubscriptionTier {
        self.effective_tier_at(chrono::Utc::now())
    }

    /// Determine the effective subscription tier evaluated against the
    /// effective licence time (max of wall clock and monotonic ledger
    /// time; see `effective_now`).
    pub fn effective_tier_for_connection(&self, conn: &rusqlite::Connection) -> SubscriptionTier {
        Self::effective_now(conn).map_or(SubscriptionTier::Free, |now| self.effective_tier_at(now))
    }

    /// Determine the effective subscription tier evaluated against a specific RFC3339 timestamp.
    pub fn effective_tier_with_timestamp(&self, reference_timestamp: &str) -> SubscriptionTier {
        match chrono::DateTime::parse_from_rfc3339(reference_timestamp) {
            Ok(dt) => self.effective_tier_at(dt.with_timezone(&chrono::Utc)),
            Err(_) => SubscriptionTier::Free,
        }
    }

    /// Determine the effective subscription tier evaluated at a specific UTC datetime.
    pub fn effective_tier_at(&self, now: chrono::DateTime<chrono::Utc>) -> SubscriptionTier {
        if self.is_within_grace_period_at(now) {
            self.tier.clone()
        } else {
            tracing::warn!(
                tier = %self.tier.name(),
                expires_at = ?self.expires_at,
                "subscription grace period expired — reverting to Free tier"
            );
            SubscriptionTier::Free
        }
    }

    /// Normalize the row into the shared lifecycle state contract
    /// (todo-global-saas-1.md §B: loading/active/grace/expired/canceled/
    /// paused/unavailable — `loading` is the UI's fetch phase, the rest
    /// live here).
    ///
    /// Status strings the license server writes (`active`, `grace_period`,
    /// `paused`, `canceled`, `revoked`, `expired`) map first; anything else
    /// is [`SubscriptionLifecycleState::Unavailable`] — unrecognized data
    /// must fail closed, not guess. An `active` row is then refined by
    /// date with the same arithmetic as [`Self::is_within_grace_period`], so
    /// the two agree on every row EXCEPT where a status carries its own state.
    /// This paragraph used to claim the two "can never disagree with
    /// `effective_tier`"; they did, and
    /// `lifecycle_state_and_grace_period_agree_except_for_the_documented_carve_outs`
    /// measures it. The contract after MSL-13 is: Free is active forever, a
    /// missing expiry is a perpetual license, an unparseable expiry fails
    /// closed as expired, and a paid row past its expiry reports `Grace` until
    /// the tier's offline grace window ends. The one remaining divergence is
    /// `grace_period` is bounded by the same expiry-plus-grace deadline
    /// as an `active` row: the server saying "in grace" never extends
    /// the grant past that date, and a paid grace row with no parseable
    /// expiry is `Expired`, not Grace forever. Unknown statuses fail
    /// closed in both engines. Prefer this lifecycle state for
    /// anything user-facing.
    pub fn lifecycle_state(&self) -> SubscriptionLifecycleState {
        self.lifecycle_state_at(chrono::Utc::now())
    }

    /// Lifecycle state at the effective licence time (see
    /// `effective_now`): state and tier are one verdict, so pairing
    /// `effective_tier_for_connection` with the wall-clock
    /// [`Self::lifecycle_state`] let a rolled-back clock report
    /// `Grace` (add-on grants flowing) past the ledger-proven grace
    /// deadline. Unreadable ledger fails closed to `Expired`,
    /// mirroring `pos_read_only_for_connection`.
    pub fn lifecycle_state_for_connection(&self, conn: &Connection) -> SubscriptionLifecycleState {
        Self::effective_now(conn).map_or(SubscriptionLifecycleState::Expired, |now| {
            self.lifecycle_state_at(now)
        })
    }

    /// Normalize the row into the shared lifecycle state contract evaluated against a specific RFC3339 timestamp.
    ///
    /// Fails closed to `SubscriptionLifecycleState::Expired` if `reference_timestamp` cannot be parsed.
    pub fn lifecycle_state_with_timestamp(
        &self,
        reference_timestamp: &str,
    ) -> SubscriptionLifecycleState {
        match chrono::DateTime::parse_from_rfc3339(reference_timestamp) {
            Ok(dt) => self.lifecycle_state_at(dt.with_timezone(&chrono::Utc)),
            Err(_) => SubscriptionLifecycleState::Expired,
        }
    }

    /// Normalize the row into the shared lifecycle state contract evaluated at a specific UTC datetime.
    pub fn lifecycle_state_at(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> SubscriptionLifecycleState {
        // ADR #58 §2.1: `canceled` is a billing outcome (degrades to Free,
        // still sells); `revoked` is an abuse verdict (register locked).
        match self.status.trim().to_ascii_lowercase().as_str() {
            "canceled" => return SubscriptionLifecycleState::Canceled,
            "revoked" => return SubscriptionLifecycleState::Revoked,
            "paused" => return SubscriptionLifecycleState::Paused,
            "expired" => return SubscriptionLifecycleState::Expired,
            "grace_period" | "active" => {}
            _ => return SubscriptionLifecycleState::Unavailable,
        }
        // Free is active forever - but only while the row SAYS active. A Free
        // row carrying grace_period is not a Free subscriber: it is a LAPSED
        // PAID row, whose tier projects down to Free (ADR-81 D4) while the
        // server grace verdict still stands. Reading that pairing as Active
        // let a temporary lapse authorise free-tier retention rules - the
        // audit sweep would purge the whole log under the "Free keeps nothing"
        // entitlement. Grace is the operational state (add-ons still flow);
        // Active is the only state a retention window may rest on.
        if self.tier == SubscriptionTier::Free {
            return if self.status.trim().eq_ignore_ascii_case("active") {
                SubscriptionLifecycleState::Active
            } else {
                SubscriptionLifecycleState::Grace
            };
        }
        if self.trial_lapsed_or_unreadable_at(now) {
            return SubscriptionLifecycleState::Expired;
        }
        let Some(expires_at) = &self.expires_at else {
            // Perpetual / lifetime is an `active` claim. A paid
            // `grace_period` row without an expiry has no bound to
            // measure grace against — fail closed, never Grace forever.
            return if self.status.trim().eq_ignore_ascii_case("active") {
                SubscriptionLifecycleState::Active
            } else {
                SubscriptionLifecycleState::Expired
            };
        };
        let Ok(expiry) = chrono::DateTime::parse_from_rfc3339(expires_at) else {
            // Unparseable expiry — is_within_grace_period fails closed here.
            return SubscriptionLifecycleState::Expired;
        };
        let expiry = expiry.with_timezone(&chrono::Utc);
        if deadline_verdict(now, expiry, Boundary::Inclusive).is_live() {
            // The server's `grace_period` verdict stands even before the
            // date lapses (payment retry), bounded by the same deadline
            // below — it is a state, not an indefinite grant.
            return if self.status.trim().eq_ignore_ascii_case("grace_period") {
                SubscriptionLifecycleState::Grace
            } else {
                SubscriptionLifecycleState::Active
            };
        }
        let grace_deadline =
            foundation::timezone::saturating_add_days(expiry, self.tier.offline_grace_days());
        if deadline_verdict(now, grace_deadline, Boundary::Inclusive).is_live() {
            return SubscriptionLifecycleState::Grace;
        }
        SubscriptionLifecycleState::Expired
    }

    /// Whether POS runtime is locked to a read-only state (§B).
    ///
    /// True ONLY when the offline grace window has fully lapsed
    /// ([`SubscriptionLifecycleState::Expired`]): no new sales, order
    /// mutations, or sync queueing — viewing, data export, and sign-out
    /// remain available, and the register reopens automatically once
    /// connectivity returns and a valid subscription is verified.
    ///
    /// Deliberately narrow: `Canceled`/`Paused` revert entitlements to
    /// Free (Free can still sell), and missing/tampered data degrades to
    /// Free-tier operations rather than bricking a register — the §B
    /// fail-closed rule targets administrative features, not the
    /// operational sale path. Data-integrity responses live in the
    /// capabilities command and the admin gate.
    pub fn pos_read_only(&self) -> bool {
        self.pos_read_only_at(chrono::Utc::now())
    }

    /// Whether POS runtime is locked to a read-only state evaluated
    /// against the effective licence time (max of wall clock and
    /// monotonic ledger time; see `effective_now`).
    pub fn pos_read_only_for_connection(&self, conn: &rusqlite::Connection) -> bool {
        Self::effective_now(conn).is_none_or(|now| self.pos_read_only_at(now))
    }

    /// Whether POS runtime is locked to a read-only state evaluated against a specific RFC3339 timestamp.
    pub fn pos_read_only_with_timestamp(&self, reference_timestamp: &str) -> bool {
        self.lifecycle_state_with_timestamp(reference_timestamp)
            == SubscriptionLifecycleState::Expired
    }

    /// Whether POS runtime is locked to a read-only state evaluated at a specific UTC datetime.
    pub fn pos_read_only_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.lifecycle_state_at(now) == SubscriptionLifecycleState::Expired
    }

    /// Enforce [`Self::pos_read_only`] — returns
    /// [`CoreError::SubscriptionReadOnly`] when the register is locked.
    pub fn enforce_pos_writable(&self) -> Result<(), CoreError> {
        Self::enforce_pos_writable_when(self.pos_read_only())
    }

    /// Enforce [`Self::pos_read_only_for_connection`] — returns
    /// [`CoreError::SubscriptionReadOnly`] when the register is locked
    /// against the effective licence time.
    pub fn enforce_pos_writable_for_connection(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<(), CoreError> {
        Self::enforce_pos_writable_when(self.pos_read_only_for_connection(conn))
    }

    fn enforce_pos_writable_when(read_only: bool) -> Result<(), CoreError> {
        if read_only {
            return Err(CoreError::SubscriptionReadOnly(
                "The offline grace window has expired. This register is read-only: ".to_string()
                    + "sales and order changes are locked until the subscription is verified online. "
                    + "Data export and viewing remain available.",
            ));
        }
        Ok(())
    }
}

/// Normalized subscription lifecycle state shared by the license server,
/// the local snapshot, and the UI (todo-global-saas-1.md §B).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionLifecycleState {
    /// Paid period valid (`now <= expires_at`, or no expiry, or Free).
    Active,
    /// Paid period elapsed but still inside the tier's offline grace
    /// window. Operational entitlements continue; grace never grants new
    /// access.
    Grace,
    /// Expired and outside grace (or the server marked the row expired).
    Expired,
    /// Canceled or revoked server-side — never within grace.
    Canceled,
    /// Revoked by an administrator — an abuse verdict, not a billing outcome.
    ///
    /// Never within grace, never downgraded: the register is LOCKED. Separate
    /// from [`Self::Canceled`] because a canceled tenant still trades (degraded
    /// to Free) while a revoked one does not trade at all. See ADR #58 §2.1.
    Revoked,
    /// Paused by the server (pause window / billing hold).
    Paused,
    /// Missing, tampered, or unrecognized subscription data — fail closed
    /// for tier-gated features.
    Unavailable,
}

impl SubscriptionLifecycleState {
    /// Whether this state keeps the subscription's entitlements flowing.
    ///
    /// The whole point of this method is that the set `{Active, Grace}` was
    /// written out THREE times — `entitlements::addon_grant_flows`,
    /// `availability::explain_availability`'s `lifecycle_denies`, and the
    /// verdict test — and three copies of one predicate are three chances for
    /// them to drift. Every one of those sites now asks this question instead.
    ///
    /// `Grace` counts as flowing on purpose: it is the payment-retry window,
    /// and the tier is still the paid one (`is_within_grace_period_at`), so a
    /// merchant settling an invoice keeps working. The other five states —
    /// `Expired`, `Canceled`, `Revoked`, `Paused`, `Unavailable` — do not:
    /// `Paused`/`Canceled` are deliberately register-reverting (see
    /// `pos_read_only`), `Revoked` is an abuse verdict, and `Unavailable` is the
    /// fail-closed answer for a row that did not parse.
    ///
    /// Note this is the LIFECYCLE axis, not the quota axis: a flowing state can
    /// still have its quota reached, and a caller wanting the tier's limits asks
    /// `TenantSubscription::effective_tier` for them separately.
    #[must_use]
    pub fn grants_entitlements(&self) -> bool {
        matches!(self, Self::Active | Self::Grace)
    }

    /// Database/wire representation (snake_case, matches the serde form).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Grace => "grace",
            Self::Expired => "expired",
            Self::Canceled => "canceled",
            Self::Revoked => "revoked",
            Self::Paused => "paused",
            Self::Unavailable => "unavailable",
        }
    }
}

// ── Quota Enforcement ─────────────────────────────────────────────────
pub mod quota;
pub use quota::QuotaError;

#[cfg(test)]
#[path = "subscription_tests.rs"]
mod tests;

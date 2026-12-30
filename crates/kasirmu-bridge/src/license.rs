//! License activation and status command bodies (Wave E / E3) - the tauri-free half
//! of apps/desktop-tauri/src/commands/license.rs.
//!
//! Key functions: the activation, renewal, pause and resume round-trips to the license
//! server, the locally-derived verdict, the server-authoritative status probe, the
//! unauthenticated health probe, the machine-id / hardware-fingerprint generators, and
//! the session-scoped counterpart of every command.
//!
//! Gate order, Settings keys, error strings, log messages and the cfg(debug_assertions)
//! verdict branches are verbatim ports of the command bodies; AppError becomes
//! BridgeError variant-for-variant. Every read or write of the global database goes
//! through BridgeCtx::lock_global - the same single connection the shell locked through
//! state.db. The five session-validating scoped variants keep validating the token and
//! nothing more; the three F-017 scoped gates keep the scope-aware
//! require_permission_for_session check through
//! BridgeCtx::require_session_permission, in the same order (resolve, gate, call).
//! get_system_uuid is ported unchanged: same process invocations, same argument vectors,
//! same Linux/macOS machine-id file fallback, same per-process fallback cache.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use chrono::{DateTime, Utc};
use foundation::validate_identity;
use kasirmu_core::Settings;
use kasirmu_core::crypto::{
    decrypt_license_api_key, encrypt_license_api_key, has_ciphertext_shape,
    is_current_license_api_key_seal,
};
use kasirmu_core::license_verification::{
    ActivateLicenseRequest, CrlPayload, RenewLicenseRequest, SignedSubscriptionPayload,
    activate_license as core_activate_license, apply_crl_to_cache, apply_license_verdict_to_cache,
    check_license_status as core_check_license_status, fetch_license_crl,
    pause_subscription as core_pause_subscription, refresh_subscription_status_from_server,
    renew_license as core_renew_license, resume_subscription as core_resume_subscription,
    store_subscription, verify_crl_signature, verify_license_signature,
};
use kasirmu_core::subscription::{SubscriptionTier, TenantSubscription};
use platform_core::settings::keys;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Represents the front-end state of a license.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LicenseVerificationStatus {
    /// License is active and within the expiry window.
    Valid,
    /// License is past expiry and past the grace period limit.
    Expired,
    /// License is past expiry but remains active within the 14-day grace window.
    GracePeriod,
    /// Signature verification failed, indicating possible tampering or corruption.
    InvalidSignature,
    /// System clock tampering detected via ledger timestamps.
    ClockTampered,
    /// No license has been activated for this installation.
    Missing,
}

/// Data transfer object representing the current state of the local license.
#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LicenseStatusDto {
    /// Whether the license is currently active and usable.
    pub is_active: bool,
    /// Categorized verification status of the license.
    pub status: LicenseVerificationStatus,
    /// The subscription tier (free, standard, pro, enterprise).
    /// Available immediately from local data — no network call required.
    pub tier: Option<String>,
    /// Raw JSON payload of the signed license, if available.
    pub payload: Option<String>,
    /// Human-readable message explaining the status or providing error details.
    pub message: Option<String>,
}

/// Activates a license key for the given email, phone, and machine ID.
///
/// `trial_vertical` is the optional segmented-trial vertical (C2.1): the
/// server only reads it for trial keys and mints a 14-day Plus / 14-day
/// Pro / 30-day Pro license per subscription-tiers.md §4. Paid keys ignore
/// it entirely, so omitting it is always safe.
///
/// `bundle_id` is the optional vertical-bundle id (C3.2): "restaurant_starter"
/// unlocks the kds workspace type at the Plus tier. The server honors it for
/// trial keys only, so omitting it is always safe.
///
/// `hardware_fingerprint` is the device-level fingerprint (SPEC-2026-TRIAL-
/// LOCK) — the "hw_" + SHA-256 of the hardware anchor, stable across
/// reinstalls. The server's one-trial-per-device lock keys on it; it falls
/// back to machine_id when omitted and never gates paid keys, so sending it
/// is always safe.
#[allow(clippy::too_many_arguments)]
pub async fn activate_license(
    ctx: &BridgeCtx<'_>,
    key: String,
    email: String,
    machine_id: String,
    phone: String,
    trial_vertical: Option<String>,
    bundle_id: Option<String>,
    hardware_fingerprint: Option<String>,
) -> Result<bool, BridgeError> {
    // Minted identities, matched verbatim server-side: machine_id keys
    // the device registration (and the legacy seal candidate below),
    // hardware_fingerprint the trial lock, trial_vertical/bundle_id the
    // trial grant. A blank/padded spelling is a shared or phantom
    // device, so refuse locally before any seal read or server call.
    // Key/email/phone stay operator-typed and server-judged.
    validate_identity("machine_id", &machine_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    for (field, value) in [
        ("trial_vertical", trial_vertical.as_deref()),
        ("bundle_id", bundle_id.as_deref()),
        ("hardware_fingerprint", hardware_fingerprint.as_deref()),
    ] {
        if let Some(value) = value {
            validate_identity(field, value).map_err(|e| BridgeError::Invalid(e.to_string()))?;
        }
    }
    // H1 audit fix: read the previously-stored (now encrypted) api_key
    // so the server can authenticate the caller as the legitimate tenant
    // admin on re-activations. On first activation this returns None and a
    // new api_key is issued in the response which we encrypt before storing.
    //
    // `machine_id` is the persisted machine fingerprint (the front-end calls
    // get_machine_id before activate_license) and still rides the REQUEST, where
    // the server keys its device registration on it. It is no longer the sealing
    // key: M3c moved the at-rest seal to the install/master family, because a
    // machine id is reconstructible from the host. This read also re-seals a
    // pre-M3c row, so activation is one of the write-side migration points.
    let stored_api_key: Option<String> = {
        let conn = ctx.lock_global().await;
        sealed_api_key(&conn, &machine_id)?
    };

    let phone_clone = phone.clone();

    let req = ActivateLicenseRequest {
        key,
        email,
        machine_id,
        phone,
        trial_vertical,
        bundle_id,
        hardware_fingerprint,
        api_key: stored_api_key,
    };

    let resp = core_activate_license(&req)
        .await
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    // Seal the api_key before storing it in Settings. M3c: the seal goes under
    // the install/master key family through the CHECKED writer, so a master key
    // that is present but malformed refuses the activation instead of quietly
    // producing ciphertext derived from the machine id.
    let encrypted_api_key = encrypt_license_api_key(&resp.api_key)
        .map_err(|e| BridgeError::Internal(format!("failed to encrypt api_key: {e}")))?;

    // ── Update tenant_subscription for quota enforcement ──────
    // The activate_license response includes a signed_payload with
    // tier, max_locations (1g wire name; the max_stores alias covers
    // pre-rename payloads), max_pos_instances, etc. We persist this to
    // the tenant_subscription table keyed as "default" (NOT the
    // server-assigned tenant_id from resp.tenant_id) so workspace
    // commands like create_workspace_instance_scoped pick it up via
    // TenantSubscription::load("default"). Without this write, the
    // quota system would remain stuck on the bootstrap Free tier
    // (seeded by migration 061) regardless of what tier the user
    // activated.
    //
    // This write comes BEFORE Settings::set_batch so a partial
    // failure here doesn't leave the system in an inconsistent state
    // where Settings reflect the new tier but tenant_subscription
    // still has the old Free tier.
    let conn = ctx.lock_global().await;
    // tenant_subscription carries quota facts only. The live key is sealed
    // into `license.api_key` below and nowhere else — passing it here would
    // write a second, cleartext copy for no reader.
    //
    // ONE TRANSACTION, and that is the whole point of this block. The write
    // order below was already chosen to keep the two stores consistent ("this
    // write comes BEFORE Settings::set_batch so a partial failure doesn't leave
    // the system in an inconsistent state"), but ordering alone cannot deliver
    // that: `store_subscription` runs its INSERT in AUTOCOMMIT and
    // `Settings::set_batch` opens its OWN transaction, so a failure in the
    // second one left the FIRST already durable. The state the comment set out
    // to prevent is precisely what a mid-way failure produced — a Pro
    // `tenant_subscription` row enforcing Pro quotas beside the old Free
    // payload, which `get_subscription_capabilities` and every tier gate read.
    // Joining both writers to one transaction makes the ordering claim true
    // instead of merely stated.
    let tx = conn.unchecked_transaction()?;
    store_subscription(&tx, "default", &resp.signed_payload, &resp.signature)
        .map_err(|e| BridgeError::Internal(format!("failed to persist subscription: {e}")))?;

    // Store in settings table — same transaction, so activation is all-or-nothing.
    // Per-row `set`, NOT `set_batch`: set_batch opens its own transaction
    // unconditionally, so handing it `&tx` failed every activation with
    // "cannot start a transaction within a transaction" and rolled the
    // whole lane back (slice17 stub test). `set` joins this transaction.
    // An empty response tenant must not clobber the known tenant row:
    // the signed payload names the tenant authoritatively, and when
    // neither names one the existing row is left alone rather than
    // overwritten empty (the next renewal would refuse as unactivated).
    // Stored trimmed: a padded tenant row would never match the
    // server form on the next renewal or CRL check, so the padding
    // must not survive into Settings even when the server sent it.
    let payload_tenant_id: Option<String> =
        serde_json::from_str::<serde_json::Value>(&resp.signed_payload)
            .ok()
            .and_then(|v| v.get("tenant_id")?.as_str().map(String::from))
            .map(|tid| tid.trim().to_string())
            .filter(|tid| !tid.is_empty());
    let effective_tenant_id = if resp.tenant_id.trim().is_empty() {
        payload_tenant_id
    } else {
        Some(resp.tenant_id.trim().to_string())
    };
    let mut settings_entries = vec![
        (keys::LICENSE_PAYLOAD, resp.signed_payload),
        (keys::LICENSE_SIGNATURE, resp.signature),
    ];
    if let Some(tid) = effective_tenant_id {
        settings_entries.push((keys::LICENSE_TENANT_ID, tid));
    }
    settings_entries.push((keys::LICENSE_API_KEY, encrypted_api_key));
    settings_entries.push((keys::LICENSE_PHONE, phone_clone));
    for (key, value) in settings_entries {
        Settings::set(&tx, key, &value)?;
    }
    tx.commit()?;

    Ok(true)
}

/// Reads the stored api_key, unseals it, and re-seals a stale row on the way
/// through.
///
/// One rule, one place: activation writes this row and every licence lane
/// (activation, renewal, status, pause, resume, the device link) reads it
/// through here, and a second copy of "decrypt or fall back to plaintext" is
/// exactly the kind of thing that drifts out of agreement in the less-exercised
/// copy.
///
/// `machine_id` selects the LEGACY read candidate only: rows sealed before M3c
/// were bound to it, rows sealed from M3c on derive from the install/master key
/// family. A pre-M3c row — sealed or cleartext — is re-sealed here, so the stale
/// form disappears at the first read after the upgrade rather than waiting for
/// the next activation.
fn sealed_api_key(conn: &Connection, machine_id: &str) -> Result<Option<String>, BridgeError> {
    let Some(stored) = Settings::get(conn, keys::LICENSE_API_KEY)?.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let plaintext = unseal_api_key(&stored, machine_id)?;
    reseal_license_api_key(conn, &stored, &plaintext)?;
    Ok(Some(plaintext))
}

/// Re-seal one stored api_key when it is not yet under the current writer's key.
///
/// The re-seal trigger is the READ that just opened the value, deliberately: a
/// whole-database sweep would rewrite rows nobody touched, while the rows that
/// matter are exactly the ones a licence lane is already holding in plaintext.
/// The write is a single `INSERT … ON CONFLICT` statement (atomic), and every
/// caller of this module reads on the shared global connection outside any
/// transaction, so there is no partial-write window to guard.
///
/// A REFUSED write must NOT fail the read. The row already decrypted, and turning
/// a working licence into an error would be worse than leaving the stale form for
/// a later boot that has the key source fixed; the refusal is logged with the
/// error, which names the variable and never echoes key material. That is
/// where a malformed master key lands, and equally a settings store that
/// refuses the migration write: reads stay tolerant, writes refuse.
fn reseal_license_api_key(
    conn: &Connection,
    stored: &str,
    plaintext: &str,
) -> Result<(), BridgeError> {
    if plaintext.is_empty() || is_current_license_api_key_seal(stored) {
        return Ok(());
    }
    match encrypt_license_api_key(plaintext) {
        Ok(sealed) => {
            if let Err(e) = Settings::set(conn, keys::LICENSE_API_KEY, &sealed) {
                tracing::warn!(
                    error = %e,
                    "license.api_key was read but could not be re-sealed; the existing row stays in place"
                );
            }
            Ok(())
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "license.api_key was read but could not be re-sealed; the existing row stays in place"
            );
            Ok(())
        }
    }
}

/// Unseal one stored api_key value. Legacy plaintext (no ciphertext shape)
/// passes through so this read can re-seal it; anything ciphertext-shaped that
/// fails decryption fails CLOSED -- sending ciphertext as a Bearer token (the
/// old fallback) both breaks auth confusingly and leaks the sealed form to the
/// server (G5.1 follow-up).
///
/// Both ciphertext families are accepted: the M3c install/master seal and the
/// retired machine-id derivation, which the reader tries as its last candidate.
fn unseal_api_key(value: &str, machine_id: &str) -> Result<String, BridgeError> {
    match decrypt_license_api_key(value, machine_id) {
        Ok(key) => Ok(key),
        Err(e) if has_ciphertext_shape(value) => Err(BridgeError::Invalid(format!(
            "stored license api_key cannot be decrypted by this installation's at-rest key ({e}); re-activate to restore it"
        ))),
        Err(e) => {
            tracing::warn!("license.api_key is legacy plaintext, treating as-is: {e}");
            Ok(value.to_string())
        }
    }
}

/// The device's own licence credentials: `(api_key, machine_id)`.
///
/// Read from the sealed Settings row exactly as activation stores it — the M3c
/// install/master key family, with a pre-M3c machine-bound row still readable —
/// which is why no caller and no renderer ever has to hold the key.
///
/// # Errors
///
/// `BridgeError::Invalid` when the device has not been activated: linking binds an identity
/// to a tenant, and before activation there is no tenant to bind it to.
pub async fn stored_credentials(ctx: &BridgeCtx<'_>) -> Result<(String, String), BridgeError> {
    let machine_id = get_machine_id(ctx).await?;
    let api_key = {
        let conn = ctx.lock_global().await;
        sealed_api_key(&conn, &machine_id)?
    };
    match api_key {
        Some(key) if !key.is_empty() => Ok((key, machine_id)),
        _ => Err(BridgeError::Invalid(
            "this device is not activated yet".to_string(),
        )),
    }
}

/// Retrieves the unique hardware identifier for this installation.
pub async fn get_machine_id(ctx: &BridgeCtx<'_>) -> Result<String, BridgeError> {
    let conn = ctx.lock_global().await;
    // Return the persisted machine ID if one already exists.
    if let Some(existing) = Settings::get(&conn, keys::MACHINE_ID)?
        && !existing.is_empty()
    {
        return Ok(existing);
    }
    // Generate a new one and persist it.
    let id = generate_machine_id();
    Settings::set_batch(&conn, &[(keys::MACHINE_ID.to_string(), id.clone())])?;
    Ok(id)
}

/// Retrieves the device-level hardware fingerprint (SPEC-2026-TRIAL-LOCK).
///
/// The fingerprint is `hw_` + the full SHA-256 hex of the hardware anchor
/// (`get_system_uuid`), stable across app reinstalls — unlike `machine_id`
/// (the same digest truncated to 15 chars), the fingerprint is recomputed
/// from the anchor rather than read from a persisted per-installation
/// setting, so a wiped Settings table still yields the same value on the
/// same physical device. The license server's one-trial-per-device lock
/// keys on it: a reinstall under a fresh email cannot reset the trial clock.
/// The value is cached in Settings so the underlying process spawns
/// (wmic/reg) happen once per installation.
pub async fn get_hardware_fingerprint(ctx: &BridgeCtx<'_>) -> Result<String, BridgeError> {
    let conn = ctx.lock_global().await;
    // Return the persisted fingerprint if one already exists.
    if let Some(existing) = Settings::get(&conn, keys::HARDWARE_FINGERPRINT)?
        && !existing.is_empty()
    {
        return Ok(existing);
    }
    // Generate a new one and persist it.
    let fp = generate_hardware_fingerprint();
    Settings::set_batch(
        &conn,
        &[(keys::HARDWARE_FINGERPRINT.to_string(), fp.clone())],
    )?;
    Ok(fp)
}

/// Renews an existing license subscription with a new license key.
///
/// Calls the server's `/api/v1/license/renew` endpoint with the
/// stored tenant_id, api_key, and the new key. On success, updates
/// both the Settings table and the tenant_subscription table with
/// the fresh signed_payload from the server.
pub async fn renew_license(ctx: &BridgeCtx<'_>, new_key: String) -> Result<bool, BridgeError> {
    if new_key.trim().is_empty() {
        return Err(BridgeError::Invalid("new license key is required".into()));
    }

    // Read tenant_id and api_key from Settings. The key comes through the shared
    // reader, so a pre-M3c row is re-sealed on this write lane too.
    let (tenant_id, api_key, machine_id) = {
        let conn = ctx.lock_global().await;
        // Stored identities ride the renewal verbatim and are matched
        // verbatim server-side: a padded/control tenant names no
        // tenant the server minted, and a padded/control machine is
        // a phantom device the per-device refusal can never name.
        // Refuse locally before the seal read or the server call. A
        // blank tenant row is still simply unactivated, and an empty
        // machine_id stays allowed: it is the deliberate old-client
        // spelling the server reads as undecidable, never a refusal.
        let tid = Settings::get(&conn, "license.tenant_id")?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| BridgeError::Invalid("No license activated. Activate first.".into()))?;
        validate_identity("tenant_id", &tid).map_err(|e| BridgeError::Invalid(e.to_string()))?;
        let mid = Settings::get(&conn, keys::MACHINE_ID)?.unwrap_or_default();
        if !mid.is_empty() {
            validate_identity("machine_id", &mid)
                .map_err(|e| BridgeError::Invalid(e.to_string()))?;
        }
        let api_key = sealed_api_key(&conn, &mid)?;
        (tid, api_key, mid)
    };

    let Some(api_key) = api_key else {
        return Err(BridgeError::Invalid(
            "No license activated. Activate first.".into(),
        ));
    };

    let req = RenewLicenseRequest {
        tenant_id,
        api_key: api_key.clone(),
        key: new_key,
        // ADR #57 §2.5: loaded above for the read, and sent so the server can
        // refuse the renewal to THIS device rather than to every terminal the
        // tenant owns. Not the sealing key since M3c — the at-rest family is the
        // install/master key.
        machine_id,
    };

    let resp = core_renew_license(&req)
        .await
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    // Persist the renewed subscription to both stores, in ONE transaction.
    //
    // The same all-or-nothing requirement as the activate lane, and for the
    // same reason: `store_subscription` runs its INSERT in autocommit while
    // `Settings::set_batch` opens its own transaction, so without this
    // wrapper a failure between them left the renewed `tenant_subscription`
    // durable beside the PREVIOUS payload and signature. That state is worse
    // than a failed renewal: the quota gates read Pro while the licence
    // status check reads the old expiry, and nothing ever reconciles the two.
    let conn = ctx.lock_global().await;
    let tx = conn.unchecked_transaction()?;

    // tenant_subscription (quota enforcement) — no key argument, same rule as
    // the activate lane: `api_key` above exists to call the server, not to be
    // copied into a second table in the clear.
    store_subscription(&tx, "default", &resp.signed_payload, &resp.signature).map_err(|e| {
        BridgeError::Internal(format!("failed to persist renewed subscription: {e}"))
    })?;

    // Settings (license status checks)
    // Parse the tenant_id from the renewed payload so Settings stays
    // in sync — if the server issued the renewal for a different
    // tenant (edge case like merged accounts), the stored tenant_id
    // is now correct for subsequent renew/status calls.
    // Only an exact tenant in the renewed payload overwrites the
    // known tenant row: an empty or inexact spelling is never
    // trimmed into Settings (the trimmed form is an identity the
    // payload did not name), and it never fails a renewal the
    // server already completed — the known row simply stays.
    let renewed_tenant_id: Option<String> =
        serde_json::from_str::<serde_json::Value>(&resp.signed_payload)
            .ok()
            .and_then(|v| v.get("tenant_id")?.as_str().map(String::from))
            .filter(|tid| validate_identity("tenant_id", tid).is_ok());

    let mut settings_entries = vec![
        (keys::LICENSE_PAYLOAD.to_string(), resp.signed_payload),
        (keys::LICENSE_SIGNATURE.to_string(), resp.signature),
    ];
    if let Some(tid) = renewed_tenant_id {
        settings_entries.push((keys::LICENSE_TENANT_ID.to_string(), tid));
    }

    // Same transaction, then commit: a renewal lands in full or not at all.
    // Per-row `set` for the same reason as the activate lane: `set_batch`
    // would try to open a nested transaction and fail every renewal.
    for (key, value) in &settings_entries {
        Settings::set(&tx, key, value)?;
    }
    tx.commit()?;

    Ok(true)
}

pub mod machine;
pub use machine::{generate_hardware_fingerprint, generate_machine_id};

/// Data transfer object for server-authoritative license status.
/// Mirrors `kasirmu_core::LicenseStatusResponse` but lives in this crate
/// so Tauri can serialize it over IPC.
#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerLicenseStatusDto {
    /// The tenant ID.
    pub tenant_id: String,
    /// The subscription status.
    pub status: String,
    /// The tier key (free, pro, premium, enterprise).
    pub tier: String,
    /// Whether the subscription is active.
    pub active: bool,
    /// Whether **this device** has been revoked by a tenant admin
    /// (ADR #58 §2.4a.2). Server-authored; the session gate refuses when the
    /// cached verdict is set.
    pub device_revoked: bool,
    /// Whether the hardware fingerprint matched the registered machine record (ADR #58 §2.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_verified: Option<bool>,
    /// When the subscription expires (RFC 3339).
    pub expires_at: Option<String>,
    /// When the grace period ends (RFC 3339).
    pub grace_until: Option<String>,
    /// Tier location quota. The license-server wire is now `max_locations`
    /// (1g done); this IPC DTO carried the historical `max_stores` name
    /// until the settings UI consumed it — renamed in the same lockstep
    /// commit as its UI consumer (the §B staged-migration completion).
    pub max_locations: i64,
}

/// Checks the license status against the PocketBase license server.
///
/// Unlike [`get_license_status`] which reads locally-stored data, this
/// command calls the server's `/api/v1/license/status` endpoint to get
/// the authoritative current status (e.g. whether the license has been
/// revoked or downgraded since last activation).
///
/// The stored API key is decrypted and sent as a Bearer token for
/// authentication. Returns the server's response directly.
pub async fn check_license_status(
    ctx: &BridgeCtx<'_>,
) -> Result<ServerLicenseStatusDto, BridgeError> {
    let (api_key, machine_id) = {
        let conn = ctx.lock_global().await;
        let mid = Settings::get(&conn, keys::MACHINE_ID)?.unwrap_or_default();
        let api_key = sealed_api_key(&conn, &mid)?;
        (api_key, mid)
    };

    // Refuse before minting anything: this door needs an activated
    // licence, and minting (and persisting) a hardware fingerprint on
    // the way to the unactivated refusal writes identity state for a
    // device that never activated — and lets a fingerprint-write
    // failure mask the activate-first remedy with a store error.
    let Some(api_key) = api_key else {
        return Err(BridgeError::Invalid(
            "No license activated. Activate first.".into(),
        ));
    };

    let (hardware_fingerprint, hardware_token) = {
        let conn = ctx.lock_global().await;
        let hw_fp = match Settings::get(&conn, keys::HARDWARE_FINGERPRINT)? {
            Some(fp) if !fp.is_empty() => Some(fp),
            _ => {
                let fp = generate_hardware_fingerprint();
                // BRIDGE-2: propagate the write. This used to be
                // `let _ = Settings::set(...)`, discarding the error while still
                // returning the freshly generated value. When
                // `get_system_uuid` fails the generator falls back to a
                // per-PROCESS random UUID (FALLBACK_MACHINE_ID is a OnceLock), so
                // a failed persist means every launch derives a DIFFERENT
                // fingerprint — and the license server's one-trial-per-device
                // lock keys on this value. `get_hardware_fingerprint` above
                // already persists with `?`; this path now matches it.
                Settings::set(&conn, keys::HARDWARE_FINGERPRINT, &fp)?;
                Some(fp)
            }
        };
        let hw_tok = Settings::get(&conn, keys::HARDWARE_TOKEN)?.filter(|s| !s.is_empty());
        (hw_fp, hw_tok)
    };

    // ADR #57 §2.1: attach this installation’s APK signing-certificate
    // fingerprint when the platform can produce one. Android-only; every other
    // platform, and every failure inside the Android path, yields `None` —
    // which the server reads as `unknown`, never `mismatch` (§2.2), so a
    // device that cannot be fingerprinted is never refused a renewal for it.
    let build_fingerprint = crate::build_integrity::apk_signing_fingerprint();

    let resp = match core_check_license_status(
        &api_key,
        &machine_id,
        build_fingerprint.as_deref(),
        hardware_fingerprint.as_deref(),
        hardware_token.as_deref(),
    )
    .await
    {
        Ok(resp) => resp,
        Err(e) => {
            // A revoked/suspended tenant is refused by /status with a
            // generic 401 (the server never confirms which), so the
            // success-path CRL refresh below never ran for exactly the
            // tenants the CRL names — revocation starved behind the
            // error and the cached row stayed `active` forever. The CRL
            // endpoint is unauthenticated and signed, so fetch and apply
            // it on the error path too, matched against the stored
            // identity, then return the original error unchanged.
            refresh_crl_opportunistically(ctx, None, &machine_id).await;
            return Err(BridgeError::Internal(e.to_string()));
        }
    };

    // Refresh local capability cache upon successful license-server response,
    // and learn whether the tenant verdict is a revocation.
    //
    // The three local effects live in ONE core function so the daemon's
    // ride-along (ADR #58 option C) and this screen-driven path cannot drift
    // apart. The write-then-sweep ordering §2.5 depends on is that function's
    // contract, not this call site's.
    let tenant_revoked = {
        let conn = ctx.lock_global().await;
        apply_license_verdict_to_cache(&conn, &resp)
    };

    // §2.4a.2's per-device verdict drops live sessions too, for the same reason
    // the tenant sweep exists: refusing the NEXT session does not stop the one
    // already open on a stolen tablet.
    if resp.device_revoked || resp.hardware_verified == Some(false) {
        let dropped = crate::auth::invalidate_all_sessions(ctx);
        tracing::warn!(
            dropped,
            "device revoked or hardware mismatch — invalidated every live session (ADR #58 §2.4)"
        );
    }

    // ADR #58 §2.5: a REVOKED verdict invalidates every live session AT ONCE.
    //
    // Refusing only NEW sessions would leave the tenant selling until the
    // current session's TTL expired — up to 24 hours after an abuse verdict.
    // This is the chokepoint where the server's answer actually arrives, so it
    // is where the lock has to land.
    //
    // Order matters and is deliberate: the cache is written BEFORE this, so a
    // session created in the window between the two reads fails closed on the
    // cached verdict rather than slipping through. Sweeping first would leave a
    // gap where the row said `active` and the store was already empty.
    if tenant_revoked {
        let dropped = crate::auth::invalidate_all_sessions(ctx);
        tracing::warn!(
            dropped,
            "tenant revoked — invalidated every live session (ADR #58 §2.5)"
        );
    }

    // Opportunistically refresh CRL on status check (ADR #58 §2.1/§2.2).
    // Opportunistic means every failure is swallowed: a CRL fetch,
    // verification or cache failure must never fail the status read
    // the operator asked for. The refresh door below propagates the
    // same failures, because there the CRL is the whole request.
    // Only a payload that verified against the embedded key reaches
    // the apply half; a fetch or verification failure is `None`.
    refresh_crl_opportunistically(ctx, Some(&resp.tenant_id), &machine_id).await;

    let max_locations = resp.effective_max_locations();

    Ok(ServerLicenseStatusDto {
        tenant_id: resp.tenant_id,
        status: resp.status,
        tier: resp.tier,
        active: resp.active,
        device_revoked: resp.device_revoked,
        hardware_verified: resp.hardware_verified,
        expires_at: resp.expires_at,
        grace_until: resp.grace_until,
        max_locations,
    })
}

/// Fetch, cryptographically verify, and apply the latest Certificate/Licence Revocation List (ADR #58 §2.1/§2.2).
///
/// Returns `true` if this tenant or device is revoked in the CRL.
///
/// The verified half of this door is unreachable in tests BY DESIGN:
/// `verify_crl_signature` checks against the embedded public key
/// whose private half is absent from this checkout, so no fixture
/// can mint a payload it accepts, and no verification seam may be
/// added to the trust path to change that. Everything past the
/// verification — identity resolution and the propagate-don't-
/// swallow apply policy — is pinned through `finish_crl_refresh`
/// and `apply_verified_crl` instead; the one line joining them
/// here stays uncovered rather than forced.
pub async fn refresh_license_crl(ctx: &BridgeCtx<'_>) -> Result<bool, BridgeError> {
    let crl_resp = fetch_license_crl(None)
        .await
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    let crl_payload = verify_crl_signature(&crl_resp.payload, &crl_resp.signature)
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    finish_crl_refresh(ctx, &crl_payload).await
}

/// The post-verification half of [`refresh_license_crl`]: resolve the
/// identity this device is matched against and apply the verified
/// list, propagating every failure — on the refresh door the CRL is
/// the whole request, so a cache or identity fault must not read as
/// "not revoked".
///
/// Private, with exactly one production caller, which verifies the
/// signature against the embedded key before calling — this
/// extraction is not a verification seam and adds no substitution
/// point to the trust path. It exists so the identity resolution and
/// the propagate-don't-swallow policy are pinned by tests, which
/// cannot mint a signature the embedded key accepts (the private
/// half is absent from this checkout by design).
async fn finish_crl_refresh(
    ctx: &BridgeCtx<'_>,
    crl_payload: &CrlPayload,
) -> Result<bool, BridgeError> {
    let (tenant_id, machine_id) = {
        let conn = ctx.lock_global().await;
        crl_identity(&conn)?
    };

    apply_verified_crl(ctx, crl_payload, tenant_id.as_deref(), &machine_id).await
}

/// Fetch, verify and opportunistically apply the CRL, swallowing every
/// failure. `tenant_id` is the status response's tenant on the success
/// path; on the error path there is no response, so the stored identity
/// (`crl_identity`) is resolved instead — that is what lets a revoked
/// tenant's 401 still land the revocation locally.
async fn refresh_crl_opportunistically(
    ctx: &BridgeCtx<'_>,
    tenant_id: Option<&str>,
    machine_id: &str,
) {
    let verified_crl = match fetch_license_crl(None).await {
        Ok(crl_resp) => verify_crl_signature(&crl_resp.payload, &crl_resp.signature).ok(),
        Err(_) => None,
    };
    let Some(crl_payload) = verified_crl else {
        return;
    };
    let tenant_id = match tenant_id {
        Some(tid) => Some(tid.to_string()),
        None => {
            let conn = ctx.lock_global().await;
            crl_identity(&conn).ok().and_then(|(tid, _)| tid)
        }
    };
    match tenant_id.as_deref() {
        Some(tid) => {
            apply_crl_opportunistically(ctx, Some(&crl_payload), tid, machine_id).await;
        }
        None => {
            let _ = apply_verified_crl(ctx, &crl_payload, None, machine_id).await;
        }
    }
}

/// The status door's opportunistic CRL apply: a verified list is
/// applied against the tenant the status response named, and every
/// failure — including the cache write inside the apply — is
/// swallowed, because the operator asked for a status read and a
/// CRL fault must never fail it. `None` is a fetch or verification
/// failure upstream and applies nothing: an unverified list must
/// never reach the cache or the session sweep.
///
/// Private, with exactly one production caller, which verifies the
/// signature against the embedded key before passing `Some` — the
/// same no-substitution-point rule as [`finish_crl_refresh`]. The
/// two helpers are the two error policies, named so neither door
/// can drift into the other's.
async fn apply_crl_opportunistically(
    ctx: &BridgeCtx<'_>,
    verified_crl: Option<&CrlPayload>,
    tenant_id: &str,
    machine_id: &str,
) {
    if let Some(crl_payload) = verified_crl {
        let _ = apply_verified_crl(ctx, crl_payload, Some(tenant_id), machine_id).await;
    }
}

/// The identity a verified CRL is matched against on this device:
/// `(server tenant, machine id)`.
///
/// The tenant is the SERVER tenant, never the `tenant_subscription`
/// row key: activation stores that row under `"default"` whatever
/// tenant the server assigned, so matching a CRL against the row key
/// meant a tenant revocation naming the real tenant could never fire
/// through the refresh door (the status door and the sync daemon both
/// match against the status response tenant). The stored tenant row
/// wins; the signed payload is the fallback for a half-seeded install
/// whose tenant row was never written; and when neither names a
/// tenant the answer is `None` — no identity is invented, so an
/// unactivated device matches no tenant revocation. Both sources are
/// trimmed, because a padded tenant would never match the server
/// form either.
fn crl_identity(conn: &Connection) -> Result<(Option<String>, String), BridgeError> {
    let stored_tenant = Settings::get(conn, keys::LICENSE_TENANT_ID)?
        .map(|tid| tid.trim().to_string())
        .filter(|tid| !tid.is_empty());
    let tenant_id = match stored_tenant {
        Some(tid) => Some(tid),
        None => TenantSubscription::load(conn, "default")?
            .and_then(|sub| {
                serde_json::from_str::<serde_json::Value>(&sub.signed_payload)
                    .ok()
                    .and_then(|v| v.get("tenant_id")?.as_str().map(String::from))
            })
            .map(|tid| tid.trim().to_string())
            .filter(|tid| !tid.is_empty()),
    };
    let machine_id = Settings::get(conn, keys::MACHINE_ID)?.unwrap_or_default();
    Ok((tenant_id, machine_id))
}

/// Apply an ALREADY-VERIFIED CRL: cache it, and drop every live
/// session at once when this tenant or device is revoked.
///
/// Private, with exactly two callers, and both verify the signature
/// against the embedded key before calling — this extraction is not a
/// verification seam and adds no substitution point to the trust
/// path. It exists because the two doors had drifted: the status door
/// matched the CRL against the response tenant while the refresh door
/// matched it against the `"default"` row key. One application path,
/// with the error policy left to the caller (status swallows,
/// refresh propagates), is what keeps them from drifting again.
/// Refusing only NEW sessions would leave a revoked tenant selling
/// until the current session TTL expired, so the sweep is immediate.
async fn apply_verified_crl(
    ctx: &BridgeCtx<'_>,
    crl_payload: &CrlPayload,
    tenant_id: Option<&str>,
    machine_id: &str,
) -> Result<bool, BridgeError> {
    let is_revoked = {
        let conn = ctx.lock_global().await;
        apply_crl_to_cache(&conn, crl_payload, tenant_id, None, Some(machine_id))
            .map_err(|e| BridgeError::Internal(e.to_string()))?
    };

    if is_revoked {
        let dropped = crate::auth::invalidate_all_sessions(ctx);
        tracing::warn!(
            dropped,
            "tenant or device revoked via CRL — invalidated all live sessions (ADR #58 §2.1/§2.2)"
        );
    }

    Ok(is_revoked)
}

/// Data transfer object for the auth-server reachability probe.
///
/// Mirrors the shape the sync probe returns so the UI can render both
/// connection pills uniformly.
#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AuthPingResult {
    /// Whether the auth server responded with a 2xx.
    pub ok: bool,
    /// Status text (e.g. "Connected", "Connection refused", ...).
    pub status: String,
    /// Round-trip latency in milliseconds, if the ping succeeded.
    pub latency_ms: Option<u64>,
    /// Health state read from the server's own payload — see
    /// [`kasirmu_core::service_health::HealthState`]. This is not the same question
    /// as `ok`: a degraded server is answering, and saying what is broken.
    pub state: kasirmu_core::service_health::HealthState,
    /// The named cause when `state` is not `operational`.
    pub cause: Option<String>,
}

/// Ping the license server's `/api/health` endpoint to verify reachability.
///
/// Unlike [`check_license_status`], this probe needs NO stored license key —
/// so the login/lock-screen connection pill can report the auth server before
/// any license is activated. The endpoint is unauthenticated.
///
/// It answers two questions, not one. `ok` is reachability; `state` is health,
/// read from the payload the server sends even with a 503. Collapsing the two
/// is what used to make "up, database down" render identically to "no server".
pub async fn test_auth_connection() -> Result<AuthPingResult, BridgeError> {
    let result = kasirmu_core::license_verification::ping_license_server().await;
    Ok(AuthPingResult {
        ok: result.ok,
        status: result.status,
        latency_ms: result.latency_ms,
        state: result.state,
        cause: result.cause,
    })
}

/// Grace deadline for the local license verdict: expires_at + the tier's
/// published offline-grace window (§B: 7/14/14/30/60 —
/// [`SubscriptionTier::offline_grace_days`]). Deliberately NOT derived
/// from the payload's `grace_until`, which servers before the per-tier
/// fix signed as a flat 14 days; this keeps the license-status verdict
/// aligned with `TenantSubscription::lifecycle_state()` (the
/// capabilities path) even for stale payloads. Unknown tier keys parse
/// as Free (7 days) — fail-closed, never over-credit.
pub fn grace_deadline_for(tier_key: &str, expires_at: DateTime<Utc>) -> DateTime<Utc> {
    // Saturating shared arithmetic (LICENCE-GRACE-ADD-OVERFLOW-01):
    // a max-adjacent expiry must not panic the status verdict.
    foundation::timezone::saturating_add_days(
        expires_at,
        SubscriptionTier::from_db(tier_key).offline_grace_days(),
    )
}

/// Bridge wrapper over `kasirmu_license::local_payload_verdict`:
/// supplies the tier's grace window and maps the verdict class onto
/// the IPC status enum. The classification (status verdicts,
/// malformed dates, bounded grace) lives in kasirmu-license.
fn local_payload_verdict(
    payload: &SignedSubscriptionPayload,
    now: DateTime<Utc>,
) -> (bool, LicenseVerificationStatus, Option<String>, bool) {
    let grace_days = SubscriptionTier::from_db(&payload.tier_key).offline_grace_days();
    let (active, verdict, message, forgivable) =
        kasirmu_core::license_verification::local_payload_verdict(payload, now, grace_days);
    let status = match verdict {
        kasirmu_core::license_verification::LocalPayloadVerdict::Valid => {
            LicenseVerificationStatus::Valid
        }
        kasirmu_core::license_verification::LocalPayloadVerdict::GracePeriod => {
            LicenseVerificationStatus::GracePeriod
        }
        kasirmu_core::license_verification::LocalPayloadVerdict::Expired => {
            LicenseVerificationStatus::Expired
        }
    };
    (active, status, message, forgivable)
}

/// Analyzes the local license state and returns a comprehensive status response.
pub async fn get_license_status(ctx: &BridgeCtx<'_>) -> Result<LicenseStatusDto, BridgeError> {
    let conn = ctx.lock_global().await;

    // ── Clock rollback check (H1 audit gap fix) ─────────────
    // validate_clock_rollback compares the max ledger timestamp
    // against Utc::now(). If the OS clock was rolled back, return
    // ClockTampered so the UI can display a warning before the user
    // makes sales that would have future timestamps.
    if let Err(e) = TenantSubscription::validate_clock_rollback(&conn) {
        return Ok(LicenseStatusDto {
            is_active: false,
            status: LicenseVerificationStatus::ClockTampered,
            tier: None,
            payload: None,
            message: Some(e.to_string()),
        });
    }

    let payload_str = Settings::get(&conn, "license.payload")?;
    let signature = Settings::get(&conn, "license.signature")?;

    if let (Some(p), Some(s)) = (payload_str, signature) {
        if let Err(e) = verify_license_signature(&p, &s) {
            return Ok(LicenseStatusDto {
                is_active: false,
                status: LicenseVerificationStatus::InvalidSignature,
                tier: None,
                payload: None,
                message: Some(format!("Invalid signature: {e}")),
            });
        }

        // Parse payload
        let payload: SignedSubscriptionPayload = match serde_json::from_str(&p) {
            Ok(parsed) => parsed,
            Err(e) => {
                return Ok(LicenseStatusDto {
                    is_active: false,
                    status: LicenseVerificationStatus::InvalidSignature,
                    tier: None,
                    payload: None,
                    message: Some(format!("Failed to parse payload: {e}")),
                });
            }
        };

        let (is_active, status, message, debug_forgivable_lapse) =
            local_payload_verdict(&payload, Utc::now());
        // Debug forgives a plain date lapse (and a missing payload,
        // below) so development is never blocked by an expired dev
        // licence. It does NOT forgive an explicit server verdict
        // (paused/canceled/revoked/expired), an unknown status, or a
        // malformed date — those are the fail-closed answers in every
        // profile.
        #[cfg(debug_assertions)]
        if debug_forgivable_lapse {
            tracing::debug!("License expired in debug mode — returning Valid with payload");
            return Ok(LicenseStatusDto {
                is_active: true,
                status: LicenseVerificationStatus::Valid,
                tier: Some(payload.tier_key),
                payload: Some(p),
                message: None,
            });
        }
        let _ = debug_forgivable_lapse;
        Ok(LicenseStatusDto {
            is_active,
            status,
            tier: Some(payload.tier_key),
            payload: Some(p),
            message,
        })
    } else {
        // ── No stored payload/signature ─────────────────────
        #[cfg(debug_assertions)]
        {
            tracing::debug!("No license payload found in debug mode — returning Valid (free tier)");
            Ok(LicenseStatusDto {
                is_active: true,
                status: LicenseVerificationStatus::Valid,
                tier: Some("free".to_string()),
                payload: None,
                message: None,
            })
        }
        #[cfg(not(debug_assertions))]
        {
            return Ok(LicenseStatusDto {
                is_active: false,
                status: LicenseVerificationStatus::Missing,
                tier: None,
                payload: None,
                message: Some("No license found. Please activate.".to_string()),
            });
        }
    }
}

/// Persist a pause/resume server verdict locally: these doors used
/// to write nothing, so the cached row stayed `active` after a pause
/// and every local entitlement door kept granting the paid tier until
/// some later status check resynced it. Written verbatim (ADR-81 D4
/// lifecycle lane); an unrecognised spelling fails closed in the
/// subscription engines.
async fn persist_pause_resume_verdict(
    ctx: &BridgeCtx<'_>,
    status: &str,
    verb: &str,
) -> Result<(), BridgeError> {
    let conn = ctx.lock_global().await;
    refresh_subscription_status_from_server(&conn, "default", status, None)
        .map_err(|e| BridgeError::Internal(format!("persist {verb} verdict: {e}")))
}

/// Pause the current subscription for 1–3 months.
///
/// Reads the stored API key, calls the license server's pause endpoint,
/// and returns the new paused status.
pub async fn pause_subscription(
    ctx: &BridgeCtx<'_>,
    pause_months: u8,
) -> Result<PauseResumeDto, BridgeError> {
    let api_key = {
        let conn = ctx.lock_global().await;
        let mid = Settings::get(&conn, keys::MACHINE_ID)?.unwrap_or_default();
        sealed_api_key(&conn, &mid)?
    };
    let Some(api_key) = api_key else {
        return Err(BridgeError::Invalid(
            "No license activated. Activate first.".into(),
        ));
    };

    let resp = core_pause_subscription(&api_key, pause_months)
        .await
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    persist_pause_resume_verdict(ctx, &resp.status, "pause").await?;

    Ok(PauseResumeDto {
        status: resp.status,
        tier_key: resp.tier_key,
        paused_at: resp.paused_at,
        paused_until: resp.paused_until,
    })
}

/// Resume a paused subscription.
///
/// Reads the stored API key and calls the license server's resume endpoint.
pub async fn resume_subscription(ctx: &BridgeCtx<'_>) -> Result<PauseResumeDto, BridgeError> {
    let api_key = {
        let conn = ctx.lock_global().await;
        let mid = Settings::get(&conn, keys::MACHINE_ID)?.unwrap_or_default();
        sealed_api_key(&conn, &mid)?
    };
    let Some(api_key) = api_key else {
        return Err(BridgeError::Invalid(
            "No license activated. Activate first.".into(),
        ));
    };

    let resp = core_resume_subscription(&api_key)
        .await
        .map_err(|e| BridgeError::Internal(e.to_string()))?;

    persist_pause_resume_verdict(ctx, &resp.status, "resume").await?;

    Ok(PauseResumeDto {
        status: resp.status,
        tier_key: resp.tier_key,
        paused_at: resp.paused_at,
        paused_until: resp.paused_until,
    })
}

/// DTO for pause/resume subscription response.
#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PauseResumeDto {
    /// New subscription status ("paused" or "active").
    pub status: String,
    /// Tier key that was paused/resumed.
    pub tier_key: String,
    /// When the subscription was paused (only on pause response).
    pub paused_at: Option<String>,
    /// When the pause expires (only on pause response).
    pub paused_until: Option<String>,
}

pub mod scoped;
pub use scoped::{
    check_license_status_scoped, get_hardware_fingerprint_scoped, get_license_status_scoped,
    get_machine_id_scoped, pause_subscription_scoped, renew_license_scoped,
    resume_subscription_scoped,
};

#[cfg(test)]
#[path = "license_tests.rs"]
mod license_tests;

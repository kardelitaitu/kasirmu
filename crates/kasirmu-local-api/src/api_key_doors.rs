//! IPC door service layer for named API keys (ADR-87 D4/D5,
//! sub-slice 4C).
//!
//! Everything the desktop commands need that is not session or
//! branch authorization: the wire DTOs, preset/explicit permission
//! resolution, the 365-day default expiry (explicit never-expire
//! only), store-scoped list/revoke-all, and the audit-row writer
//! for the bound store's `audit_log`. The desktop shell stays thin
//! (session + `settings:read`/`settings:edit` + branch-scope gate,
//! then one call here) because its commands tree is ceiling-bound;
//! this module is where the logic can be tested without Tauri.
//!
//! Operations take the caller's global-DB connection — the
//! authoritative `api_keys` home (D4) — rather than opening a
//! second connection to the same file. Audit rows go to the BOUND
//! store's database, so a key's lifecycle appears in that branch's
//! audit review next to its `api.write` rows. Details carry
//! `key_id` + name + store + permissions, never the plaintext or
//! hash, and never a literal `token` key (AUD-06 redacts that
//! name). There is no HTTP door here or anywhere: mint/list/revoke
//! are IPC-only (D4), so a script holding the admin key cannot
//! create a persistent credential.

use std::fmt;

use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde::Serialize;

use crate::api_keys::{self, ApiKeyError, ApiKeyMetadata, CreateApiKey};

/// Audit action for key creation in the bound store's `audit_log`.
pub const ACTION_KEY_CREATE: &str = "local_api.key.create";
/// Audit action for single-key revocation.
pub const ACTION_KEY_REVOKE: &str = "local_api.key.revoke";
/// Audit action for store-scoped revoke-all.
pub const ACTION_KEY_REVOKE_ALL: &str = "local_api.key.revoke_all";

/// Presets the key door accepts: every name in
/// [`kasirmu_api::read_tiers::PRESET_NAMES`] — the three read
/// presets plus the four ADR-87 D8 integration presets
/// (`accounting` is PII-bearing). Derived, not restated, so the key
/// door and the token mint can never disagree on the vocabulary.
const KEY_PRESETS: [&str; 7] = kasirmu_api::read_tiers::PRESET_NAMES;

/// Why a key-door operation was refused or failed. `Invalid` is
/// the caller's argument (mapped to the IPC `Invalid` kind);
/// `Internal` is the store/database. Neither ever carries a
/// plaintext or a hash.
#[derive(Debug)]
pub enum KeyDoorError {
    /// Caller-supplied argument refused.
    Invalid(String),
    /// Backend failure.
    Internal(String),
}

impl fmt::Display for KeyDoorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(m) | Self::Internal(m) => write!(f, "{m}"),
        }
    }
}

impl From<ApiKeyError> for KeyDoorError {
    fn from(e: ApiKeyError) -> Self {
        match e {
            ApiKeyError::InvalidName(_)
            | ApiKeyError::InvalidStoreId
            | ApiKeyError::InvalidCreatedBy
            | ApiKeyError::InvalidExpiry
            | ApiKeyError::EmptyPermissions
            | ApiKeyError::RejectedPermissions(_) => Self::Invalid(e.to_string()),
            ApiKeyError::DuplicateHash
            | ApiKeyError::CorruptPermissions
            | ApiKeyError::CorruptIdentity
            | ApiKeyError::Database(_) => Self::Internal(e.to_string()),
        }
    }
}

/// A key's metadata on the IPC wire (camelCase). By construction
/// it cannot carry the plaintext or the hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyDto {
    /// Key id (UUID v4); the audit handle.
    pub id: String,
    /// Display label.
    pub name: String,
    /// The store the key is bound to.
    pub store_id: String,
    /// First characters of the plaintext, for telling keys apart.
    pub key_prefix: String,
    /// Granted permission keys.
    pub permissions: Vec<String>,
    /// Creation timestamp.
    pub created_at: String,
    /// Expiry timestamp, or `None` for never-expire.
    pub expires_at: Option<String>,
    /// Revocation timestamp, or `None` while live.
    pub revoked_at: Option<String>,
    /// Last throttled use touch, or `None` if never used.
    pub last_used_at: Option<String>,
    /// Who minted the key.
    pub created_by: String,
}

impl From<ApiKeyMetadata> for ApiKeyDto {
    fn from(m: ApiKeyMetadata) -> Self {
        Self {
            id: m.id,
            name: m.name,
            store_id: m.store_id,
            key_prefix: m.key_prefix,
            permissions: m.permissions,
            created_at: m.created_at,
            expires_at: m.expires_at,
            revoked_at: m.revoked_at,
            last_used_at: m.last_used_at,
            created_by: m.created_by,
        }
    }
}

/// The create response: metadata plus the plaintext, shown exactly
/// once. `Debug` is manual so a stray log line cannot leak it.
#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreatedApiKeyDto {
    /// The new key's metadata.
    pub key: ApiKeyDto,
    /// The full `kasir_...` plaintext. The only copy that will
    /// ever exist outside the caller's hands.
    pub plaintext: String,
}

impl fmt::Debug for CreatedApiKeyDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedApiKeyDto")
            .field("key", &self.key)
            .field("plaintext", &"<redacted>")
            .finish()
    }
}

/// Resolve the door's permission choice: exactly one of a named
/// preset or an explicit list (ADR-87 D9 Stage A: key creation
/// requires an explicit scope choice; there is no scopeless key).
/// Explicit keys are validated against the D8 mint allowlist by
/// the store, so never-grantable keys (`sales:void`, …) refuse
/// there and are named in the error.
fn resolve_permissions(
    preset: Option<&str>,
    permissions: Option<Vec<String>>,
) -> Result<Vec<String>, KeyDoorError> {
    match (preset, permissions) {
        (Some(_), Some(_)) => Err(KeyDoorError::Invalid(
            "choose a preset or an explicit permission list, not both".into(),
        )),
        (None, None) => Err(KeyDoorError::Invalid(
            "choose a preset or an explicit permission list".into(),
        )),
        (Some(name), None) => {
            let name = name.trim();
            if !KEY_PRESETS.contains(&name) {
                return Err(KeyDoorError::Invalid(format!(
                    "unknown API key preset: {name} (expected one of {})",
                    KEY_PRESETS.join(", ")
                )));
            }
            kasirmu_api::read_tiers::resolve_preset(name)
                .map(|keys| keys.iter().map(|k| k.to_string()).collect())
                .ok_or_else(|| KeyDoorError::Internal(format!("preset {name} did not resolve")))
        }
        (None, Some(keys)) => Ok(keys),
    }
}

/// Longest operator-chosen key lifetime, in days (ADR-87 slice
/// 6): ten years. Longer than that is never-expire with extra
/// steps — the explicit opt-out stays the only way there.
pub const MAX_EXPIRY_DAYS: u32 = 3650;

/// Resolve the door's expiry choice: `never_expires` alone is the
/// explicit opt-out, `expires_in_days` alone is a chosen lifetime
/// of 1..=[`MAX_EXPIRY_DAYS`] days, neither is the 365-day
/// default, and both together is a caller error — silently
/// preferring one would mint a credential that lives longer (or
/// shorter) than the operator asked for.
fn resolve_expiry(
    never_expires: bool,
    expires_in_days: Option<u32>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, KeyDoorError> {
    match (never_expires, expires_in_days) {
        (true, Some(_)) => Err(KeyDoorError::Invalid(
            "choose never-expire or an expiry in days, not both".into(),
        )),
        (true, None) => Ok(None),
        (false, Some(days)) if (1..=MAX_EXPIRY_DAYS).contains(&days) => {
            Ok(Some(now + Duration::days(i64::from(days))))
        }
        (false, Some(days)) => Err(KeyDoorError::Invalid(format!(
            "expires_in_days must be between 1 and {MAX_EXPIRY_DAYS}, got {days}"
        ))),
        (false, None) => Ok(Some(api_keys::default_expires_at(now))),
    }
}

/// Mint a key bound to `store_id`. Expiry defaults to 365 days;
/// `expires_in_days` chooses a lifetime and `never_expires` is
/// the explicit opt-out (D4, warning copy is the UI slice's).
/// `created_by` is the session user, supplied by the shell —
/// never caller input.
#[allow(clippy::too_many_arguments)]
pub fn create_key(
    global: &Connection,
    name: &str,
    store_id: &str,
    preset: Option<&str>,
    permissions: Option<Vec<String>>,
    never_expires: bool,
    expires_in_days: Option<u32>,
    created_by: &str,
    now: DateTime<Utc>,
) -> Result<CreatedApiKeyDto, KeyDoorError> {
    let permissions = resolve_permissions(preset, permissions)?;
    let expires_at = resolve_expiry(never_expires, expires_in_days, now)?;
    let created = api_keys::create_on(
        global,
        CreateApiKey {
            name: name.to_string(),
            store_id: store_id.to_string(),
            permissions,
            expires_at,
            created_by: created_by.to_string(),
            now,
        },
    )?;
    Ok(CreatedApiKeyDto {
        key: created.metadata.into(),
        plaintext: created.plaintext,
    })
}

/// Resolve a door's store argument the way creation bound it:
/// padding is paste noise (creation trims), blank or
/// control-carrying is refused rather than answered as an empty
/// store — a revoke-all against a blank spelling must never report
/// success while the bound keys stay live.
fn normalize_store_id(store_id: &str) -> Result<String, KeyDoorError> {
    foundation::identity::trimmed_identity_strict_control(Some(store_id.to_string()))
        .ok_or_else(|| KeyDoorError::Invalid("invalid API key store_id".into()))
}

/// Metadata for every key bound to `store_id`, oldest first.
/// Store-scoped so a branch-scoped reader never enumerates another
/// branch's keys.
pub fn list_keys(global: &Connection, store_id: &str) -> Result<Vec<ApiKeyDto>, KeyDoorError> {
    let store_id = normalize_store_id(store_id)?;
    Ok(api_keys::list_on(global)?
        .into_iter()
        .filter(|m| m.store_id == store_id)
        .map(ApiKeyDto::from)
        .collect())
}

/// One key's metadata by id, or `None` when unknown. The revoke
/// door reads this to authorize against the bound store first.
pub fn get_key(global: &Connection, id: &str) -> Result<Option<ApiKeyDto>, KeyDoorError> {
    Ok(api_keys::get_on(global, id)?.map(ApiKeyDto::from))
}

/// Revoke one key; `true` when this call transitioned a live key.
pub fn revoke_key(global: &Connection, id: &str, now: DateTime<Utc>) -> Result<bool, KeyDoorError> {
    Ok(api_keys::revoke_on(global, id, now)?)
}

/// Revoke every live key bound to `store_id`; returns how many
/// transitioned. Store-scoped, unlike secret rotation's global
/// revoke-all.
pub fn revoke_all_keys(
    global: &Connection,
    store_id: &str,
    now: DateTime<Utc>,
) -> Result<u32, KeyDoorError> {
    let store_id = normalize_store_id(store_id)?;
    let changed = api_keys::revoke_all_for_store_on(global, &store_id, now)?;
    Ok(u32::try_from(changed).unwrap_or(u32::MAX))
}

/// Write one key-lifecycle audit row into the bound store's
/// `audit_log` (D5). `key` is the affected key (`None` for
/// revoke-all, where `revoked_count` carries the scale and
/// `store_id` in details names the branch). The actor is the
/// session user. Details never carry plaintext or hash.
pub fn write_key_audit(
    store: &Connection,
    actor: &str,
    action: &str,
    key: Option<&ApiKeyDto>,
    revoked_count: Option<u32>,
) -> Result<(), String> {
    let mut details = serde_json::json!({
        "store_id": key.map(|k| k.store_id.as_str()),
    });
    if let Some(key) = key {
        details["key_id"] = serde_json::json!(key.id);
        details["name"] = serde_json::json!(key.name);
        details["key_prefix"] = serde_json::json!(key.key_prefix);
        details["permissions"] = serde_json::json!(key.permissions);
    }
    if let Some(count) = revoked_count {
        details["revoked_count"] = serde_json::json!(count);
    }
    let entry = kasirmu_core::AuditEntry {
        id: kasirmu_core::new_id(),
        user_id: actor.to_string(),
        action: action.to_string(),
        target_type: Some("api_key".to_string()),
        target_id: key.map(|k| k.id.clone()),
        details: details.to_string(),
        outcome: "success".to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    kasirmu_core::db::Store::new(store)
        .log_audit(&entry)
        .map_err(|e| format!("writing {action} audit row: {e}"))
}

/// Revoke-all audit variant: no single key, so the store is named
/// explicitly in details.
pub fn write_revoke_all_audit(
    store: &Connection,
    actor: &str,
    store_id: &str,
    revoked_count: u32,
) -> Result<(), String> {
    let details = serde_json::json!({
        "store_id": store_id,
        "revoked_count": revoked_count,
    });
    let entry = kasirmu_core::AuditEntry {
        id: kasirmu_core::new_id(),
        user_id: actor.to_string(),
        action: ACTION_KEY_REVOKE_ALL.to_string(),
        target_type: Some("api_key".to_string()),
        target_id: None,
        details: details.to_string(),
        outcome: "success".to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    kasirmu_core::db::Store::new(store)
        .log_audit(&entry)
        .map_err(|e| format!("writing {ACTION_KEY_REVOKE_ALL} audit row: {e}"))
}

#[cfg(test)]
#[path = "api_key_doors_tests.rs"]
mod tests;

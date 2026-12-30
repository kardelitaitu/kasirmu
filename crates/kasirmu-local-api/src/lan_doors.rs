//! IPC door service layer for LAN mode (ADR-88 D2/D3/D7/D10,
//! Slice 6).
//!
//! Everything the desktop LAN commands need that is not session,
//! branch authorization, or listener lifecycle: the wire DTOs, the
//! entitlement-to-tier-access mapping, the DB-backed per-request
//! tier provider, the boot decision, status assembly, and atomic
//! settings persistence. The desktop shell stays thin because its
//! commands tree is ceiling-bound — the `webhook_doors` precedent.
//!
//! Tier policy (D10, vetoable commercial default): free cannot
//! enable LAN; every paid plan reads; grantable writes need Pro+.
//! Entitlement reads follow the webhook door precedent —
//! `build_entitlements(..., debug_upgrade = true)`, the desktop
//! caps-DTO policy, so the door, the status projection, and the
//! per-request provider can never disagree about the tier. An
//! unreadable, lapsed, or non-granting row is
//! [`LanTierAccess::NoAccess`]: fail closed, never a grant.
//! Pricing surfaces do not publish this split yet.

use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;

use kasirmu_api::lan_tier::{LanTierAccess, LanTierProvider};
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::subscription::SubscriptionTier;

use crate::lan::{
    LanApiHandle, LanConfig, LanSettings, SETTINGS_LAN_BIND, SETTINGS_LAN_DISCOVERY_ENABLED,
    SETTINGS_LAN_ENABLED, SETTINGS_LAN_PORT, suggested_bind, validate_lan_config,
};
use crate::tls_identity::{self, ExpiryState};

/// LAN status on the IPC wire (camelCase). Never carries the TLS
/// private key or the per-install secret; the certificate PEM is
/// the separate export door's payload, not status ballast.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LanStatusDto {
    /// Persisted intent (`local_api.lan_enabled`).
    pub enabled: bool,
    /// Whether the LAN listener is currently bound.
    pub running: bool,
    /// Persisted discovery intent
    /// (`local_api.lan_discovery_enabled`, ADR-88 D8), independent
    /// of `enabled`: turning LAN on never broadcasts, turning
    /// discovery on never starts the listener.
    pub discovery_enabled: bool,
    /// Whether the mDNS advertisement is currently registered.
    /// True only while discovery is enabled AND the listener is
    /// running AND registration succeeded.
    pub discovery_running: bool,
    /// Why the advertiser failed, when discovery is enabled and
    /// the listener is running but registration refused. The
    /// listener keeps serving; this is a discovery-only fault.
    pub discovery_error: Option<String>,
    /// Entered bind literal, when one is stored (never the
    /// suggestion silently adopted — D2).
    pub bind: Option<String>,
    /// Configured LAN port.
    pub port: u16,
    /// Default-route address offered as a prefill, or `None`.
    /// A suggestion only: not persisted, not bound, until the
    /// operator confirms it into `bind`.
    pub suggested_bind: Option<String>,
    /// Base URL while running, e.g. `https://192.168.1.50:3100/api/v1`.
    pub base_url: Option<String>,
    /// Store the LAN listener serves (the running handle's, else
    /// the persisted selection the next start will serve).
    pub store_id: String,
    /// Grouped SHA-256 fingerprint for visual comparison, or
    /// `None` when no identity exists yet. A status read never
    /// generates an identity.
    pub fingerprint: Option<String>,
    /// Fingerprint as lowercase hex, for pinning clients.
    pub fingerprint_sha256: Option<String>,
    /// Certificate expiry (RFC 3339), when an identity exists.
    pub cert_expires_at: Option<String>,
    /// `none` / `ok` / `warning90` / `warning30` / `expired` (D3).
    pub cert_expiry_state: String,
    /// Why the stored identity could not be read, when it exists
    /// but is corrupt (rotation is the remedy).
    pub identity_error: Option<String>,
    /// Last start failure this process saw, when LAN is enabled
    /// but not running because a start refused.
    pub last_error: Option<String>,
    /// Effective tier key (`free` / `plus` / `pro` / …).
    pub tier: String,
    /// `none` / `read` / `read_write` (D10).
    pub tier_access: String,
    /// Why the tier refuses what it refuses, naming the remedy;
    /// `None` on Pro+ where nothing is tier-refused.
    pub tier_refusal: Option<String>,
}

/// Exported certificate material (public): PEM plus the
/// fingerprint pair, so the panel can offer copy/download and
/// visual comparison from one payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LanCertDto {
    /// Certificate PEM (`curl --cacert` material; no key).
    pub cert_pem: String,
    /// Grouped SHA-256 fingerprint.
    pub fingerprint: String,
    /// Fingerprint as lowercase hex.
    pub fingerprint_sha256: String,
    /// Certificate expiry (RFC 3339).
    pub cert_expires_at: String,
}

impl From<&tls_identity::LanTlsIdentity> for LanCertDto {
    fn from(identity: &tls_identity::LanTlsIdentity) -> Self {
        Self {
            cert_pem: identity.cert_pem().to_string(),
            fingerprint: identity.fingerprint_display(),
            fingerprint_sha256: identity.fingerprint_sha256(),
            cert_expires_at: identity.not_after().to_rfc3339(),
        }
    }
}

/// Map entitlements to LAN access (D10). Only a loaded row in a
/// granting lifecycle state projects its tier; anything else is
/// `NoAccess`, mirroring `Entitlements::max_webhook_endpoints`.
#[must_use]
pub fn lan_tier_access(ent: &Entitlements) -> LanTierAccess {
    if !ent.loaded || !ent.state.grants_entitlements() {
        return LanTierAccess::NoAccess;
    }
    #[allow(deprecated)] // OneTime is the legacy free-equivalent tier.
    match ent.tier {
        SubscriptionTier::Free | SubscriptionTier::OneTime => LanTierAccess::NoAccess,
        SubscriptionTier::Plus => LanTierAccess::Read,
        SubscriptionTier::Pro | SubscriptionTier::Premium | SubscriptionTier::Enterprise => {
            LanTierAccess::ReadWrite
        }
    }
}

/// The tier refusal sentence for an access level, naming the
/// remedy; `None` when nothing is refused (Pro+).
#[must_use]
pub fn tier_refusal(access: LanTierAccess) -> Option<String> {
    match access {
        LanTierAccess::NoAccess => Some(
            "LAN mode requires a paid plan; the current plan does not include LAN access — upgrade the plan to enable LAN mode"
                .to_string(),
        ),
        LanTierAccess::Read => Some(
            "LAN reads are included in the current plan; LAN writes require the Pro plan or above"
                .to_string(),
        ),
        LanTierAccess::ReadWrite => None,
    }
}

/// Resolve `(tier_key, access)` from a global-DB connection under
/// the desktop caps policy (`debug_upgrade = true`, the webhook
/// door precedent).
#[must_use]
pub fn current_tier(global: &Connection) -> (String, LanTierAccess) {
    let store = kasirmu_core::db::Store::new(global);
    let ent = kasirmu_core::entitlements::build_entitlements(
        &store,
        kasirmu_core::availability::UsageCounts::default(),
        true,
    );
    (ent.tier.tier_key().to_string(), lan_tier_access(&ent))
}

/// Per-request tier provider over its own global-DB connection
/// (D10: consulted on every LAN request, so a downgrade or lapse
/// lands without a restart). A poisoned lock or unreadable row
/// answers `NoAccess` — fail closed, never a grant.
pub struct DbLanTierProvider {
    conn: Mutex<Connection>,
}

impl DbLanTierProvider {
    /// Open a dedicated WAL connection to the global DB file.
    pub fn open(global_db_path: &Path) -> Result<Self, String> {
        let conn = Connection::open(global_db_path).map_err(|e| {
            format!(
                "opening global database at {} for the LAN tier provider: {e}",
                global_db_path.display()
            )
        })?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("enabling WAL on the global database: {e}"))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("setting busy_timeout on the global database: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}

impl LanTierProvider for DbLanTierProvider {
    fn lan_tier_access(&self) -> LanTierAccess {
        match self.conn.lock() {
            Ok(conn) => current_tier(&conn).1,
            Err(_) => LanTierAccess::NoAccess,
        }
    }
}

/// What boot should do about LAN, decided purely from persisted
/// settings + tier + slot state so the matrix is testable without
/// a socket. The desktop boot daemon re-reads settings under the
/// lifecycle op lock and applies this; failure never blocks boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanBootDecision {
    /// Persisted intent is off: independent of the loopback
    /// toggle, LAN stays down (D2).
    SkipDisabled,
    /// A listener is already running (the toggle path won).
    SkipRunning,
    /// Enabled but the tier refuses: surface the reason, bind
    /// nothing.
    RefuseTier(String),
    /// Enabled but the stored bind/port no longer validates
    /// (shape only; the start itself bind-tests for real).
    RefuseConfig(String),
    /// Start the listener on exactly this config.
    Start(LanConfig),
}

/// Decide the boot action. `loopback_port` is the configured
/// loopback port the LAN port must not collide with (D2).
#[must_use]
pub fn boot_decision(
    settings: &LanSettings,
    access: LanTierAccess,
    running: bool,
    loopback_port: u16,
) -> LanBootDecision {
    if !settings.enabled {
        return LanBootDecision::SkipDisabled;
    }
    if running {
        return LanBootDecision::SkipRunning;
    }
    if access == LanTierAccess::NoAccess {
        return LanBootDecision::RefuseTier(
            tier_refusal(access).unwrap_or_else(|| "LAN tier refusal".to_string()),
        );
    }
    let Some(bind) = settings.bind.as_deref() else {
        return LanBootDecision::RefuseConfig(
            "LAN mode is enabled but no bind address is stored; enter the private IP address of the shop-LAN interface in Settings"
                .to_string(),
        );
    };
    match validate_lan_config(bind, settings.port, loopback_port) {
        Ok(config) => LanBootDecision::Start(config),
        Err(e) => LanBootDecision::RefuseConfig(e),
    }
}

/// Persist the four LAN settings in ONE transaction: a failed
/// save leaves the previous set intact, never a partial
/// enabled-without-bind (or bind-without-port, or a discovery
/// toggle without the config it was saved beside) state for boot
/// to inherit. Callers validate first (`validate_lan_save` +
/// tier); this is the write half only.
pub fn persist_lan_settings(
    global: &Connection,
    enabled: bool,
    bind: Option<&str>,
    port: u16,
    discovery_enabled: bool,
) -> Result<(), String> {
    let tx = global
        .unchecked_transaction()
        .map_err(|e| format!("persisting LAN settings: {e}"))?;
    let set = |key: &str, value: &str| {
        kasirmu_core::Settings::set(&tx, key, value).map_err(|e| format!("persisting {key}: {e}"))
    };
    set(SETTINGS_LAN_ENABLED, if enabled { "1" } else { "0" })?;
    set(SETTINGS_LAN_BIND, bind.map(str::trim).unwrap_or(""))?;
    set(SETTINGS_LAN_PORT, &port.to_string())?;
    set(
        SETTINGS_LAN_DISCOVERY_ENABLED,
        if discovery_enabled { "1" } else { "0" },
    )?;
    tx.commit()
        .map_err(|e| format!("persisting LAN settings: {e}"))
}

/// The running-handle facts status assembly needs, detached from
/// the handle so assembly is testable without a listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanRunningFacts {
    /// Base URL of the bound listener.
    pub base_url: String,
    /// Store the listener serves.
    pub store_id: String,
    /// Whether the discovery advertisement is registered (D8).
    pub discovery_running: bool,
    /// Last advertiser failure, when registration refused.
    pub discovery_error: Option<String>,
}

impl From<&LanApiHandle> for LanRunningFacts {
    fn from(handle: &LanApiHandle) -> Self {
        let (discovery_running, discovery_error) = handle.discovery_status();
        Self {
            base_url: handle.base_url.clone(),
            store_id: handle.store_id.clone(),
            discovery_running,
            discovery_error,
        }
    }
}

/// Assemble the status DTO. Identity is PEEKED, never generated:
/// a status read on a fresh install reports `fingerprint: None`
/// and leaves storage untouched. A corrupt stored identity
/// surfaces as `identity_error` with null fingerprint fields —
/// status must render the rotate remedy, not fail wholesale.
#[allow(clippy::too_many_arguments)]
pub fn build_status(
    global: &Connection,
    settings: &LanSettings,
    running: Option<&LanRunningFacts>,
    served_store_id: &str,
    last_error: Option<String>,
    now: DateTime<Utc>,
) -> LanStatusDto {
    let (tier, access) = current_tier(global);
    let (fingerprint, fingerprint_sha256, cert_expires_at, cert_expiry_state, identity_error) =
        match tls_identity::peek_identity(global) {
            Ok(Some(identity)) => {
                let state = match identity.expiry_state_at(now) {
                    ExpiryState::Valid => "ok",
                    ExpiryState::ExpiresWithin90Days => "warning90",
                    ExpiryState::ExpiresWithin30Days => "warning30",
                    ExpiryState::Expired => "expired",
                };
                (
                    Some(identity.fingerprint_display()),
                    Some(identity.fingerprint_sha256()),
                    Some(identity.not_after().to_rfc3339()),
                    state.to_string(),
                    None,
                )
            }
            Ok(None) => (None, None, None, "none".to_string(), None),
            Err(e) => (None, None, None, "none".to_string(), Some(e.to_string())),
        };
    LanStatusDto {
        enabled: settings.enabled,
        running: running.is_some(),
        discovery_enabled: settings.discovery_enabled,
        // No running listener, no advertisement and no error to
        // surface: discovery-on-but-LAN-off is intent, not a fault.
        discovery_running: running.is_some_and(|r| r.discovery_running),
        discovery_error: running.and_then(|r| r.discovery_error.clone()),
        bind: settings.bind.clone(),
        port: settings.port,
        suggested_bind: suggested_bind().map(|ip| ip.to_string()),
        base_url: running.map(|r| r.base_url.clone()),
        store_id: running
            .map(|r| r.store_id.clone())
            .unwrap_or_else(|| served_store_id.to_string()),
        fingerprint,
        fingerprint_sha256,
        cert_expires_at,
        cert_expiry_state,
        identity_error,
        last_error,
        tier,
        tier_access: access.as_str().to_string(),
        tier_refusal: tier_refusal(access),
    }
}

/// Opaque snapshot of the stored identity rows, for rotate
/// rollback: if the listener refuses to restart under the fresh
/// identity, the previous rows go back so the old fingerprint —
/// the one paired clients pin — serves again.
#[derive(Clone, PartialEq, Eq)]
pub struct IdentityRows {
    cert: Option<String>,
    key: Option<String>,
}

impl fmt::Debug for IdentityRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Manual: `key` is the sealed private-key row and `cert`
        // the stored certificate row — neither may reach a log
        // line through a stray `{:?}` (the `LanTlsIdentity`
        // precedent: never key material, sealed or otherwise).
        // Presence stays visible for rollback diagnostics.
        f.debug_struct("IdentityRows")
            .field("cert", &self.cert.as_ref().map(|_| "<redacted>"))
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Read both identity rows verbatim (sealed key stays sealed).
pub fn snapshot_identity_rows(global: &Connection) -> Result<IdentityRows, String> {
    let get = |key: &str| {
        kasirmu_core::Settings::get(global, key).map_err(|e| format!("reading {key}: {e}"))
    };
    Ok(IdentityRows {
        cert: get(tls_identity::SETTINGS_LAN_TLS_CERT)?,
        key: get(tls_identity::SETTINGS_LAN_TLS_KEY)?,
    })
}

/// Restore a snapshot in one transaction; absent rows are removed,
/// never left half-restored.
pub fn restore_identity_rows(global: &Connection, rows: &IdentityRows) -> Result<(), String> {
    let tx = global
        .unchecked_transaction()
        .map_err(|e| format!("restoring LAN identity: {e}"))?;
    for (key, value) in [
        (tls_identity::SETTINGS_LAN_TLS_CERT, &rows.cert),
        (tls_identity::SETTINGS_LAN_TLS_KEY, &rows.key),
    ] {
        match value {
            Some(v) => kasirmu_core::Settings::set(&tx, key, v)
                .map_err(|e| format!("restoring {key}: {e}"))?,
            None => {
                kasirmu_core::Settings::remove(&tx, key)
                    .map_err(|e| format!("restoring {key}: {e}"))?;
            }
        }
    }
    tx.commit()
        .map_err(|e| format!("restoring LAN identity: {e}"))
}

#[cfg(test)]
#[path = "lan_doors_tests.rs"]
mod tests;

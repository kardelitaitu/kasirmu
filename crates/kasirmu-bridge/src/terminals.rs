//! Terminal management command bodies (Wave F) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/terminals.rs`.
//!
//! Key items: the terminal / terminal-profile / device-binding commands, the
//! HMAC-SHA256 binding signer and verifier over the OS keyring, and the DTOs
//! both shells re-export.
//!
//! The ports are verbatim: permission-gate kind and ORDER, store-db lock
//! acquisition order and count, the subscription clock-rollback and tier-quota
//! gate placement inside `register_terminal_scoped`, every `tracing!` message
//! and every error variant (each `AppError` maps 1:1 onto its `BridgeError`
//! twin). Global-DB reads go through [`BridgeCtx::lock_global`](crate::ctx::BridgeCtx::lock_global); store-scoped
//! commands consistently open the store DB through `db_manager.open_store(&session.store_id)`
//! following session resolution (BR-X1). `DEVICE_BINDING_KEYRING_NAME` stays a terminals-module
//! literal; the copy in `workspaces.rs` is a deliberate duplicate and is not
//! unified here.

use serde::{Deserialize, Serialize};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use kasirmu_core::{CoreError, Store, Terminal, TerminalFeatureOverride, TerminalProfile};

use foundation::identity::{
    trimmed_identity_strict_control, validate_identity, validate_identity_exact,
};
use foundation::validate_not_empty;

use kasirmu_core::availability::UsageCounts;
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::permissions;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;
use crate::memo::DEFAULT_TENANT_ID;
type HmacSha256 = Hmac<Sha256>;

/// Keyring name for the device binding HMAC secret.
pub const DEVICE_BINDING_KEYRING_NAME: &str = "oz-pos/device-binding-hmac-key";

/// The binding HMAC, keyed by the keyring secret.
///
/// INVARIANT: HMAC accepts a key of ANY length — RFC 2104 defines no
/// minimum or maximum, and the hmac crate's `new_from_slice` returns
/// Err only for algorithms with a fixed-size key (e.g. SipHash). The
/// signer and verifier used to map that impossible error to
/// `Internal`, two arms no input could reach; the expect states the
/// invariant where a maintainer would look, as `workspaces.rs` and
/// `picker.rs` already do for the same construction.
fn binding_mac(secret: &str) -> HmacSha256 {
    HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC-SHA256 accepts any key length")
}

/// Compute an HMAC-SHA256 signature for a device binding.
///
/// The signature covers `{terminal_id}:{bound_store_id}:{bound_instance_id}`
/// using a secret stored in the OS keyring. If no secret exists yet, one is
/// generated and stored.
fn sign_binding(
    keyring: &dyn kasirmu_security::Keyring,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
) -> Result<String, BridgeError> {
    let secret = keyring
        .get_secret(DEVICE_BINDING_KEYRING_NAME)
        .map_err(|e| BridgeError::Internal(format!("keyring read failed: {e}")))?;

    let secret = match secret {
        Some(s) => s,
        None => {
            let new_secret = uuid::Uuid::now_v7().to_string();
            keyring
                .set_secret(DEVICE_BINDING_KEYRING_NAME, &new_secret)
                .map_err(|e| BridgeError::Internal(format!("keyring write failed: {e}")))?;
            new_secret
        }
    };

    let mut mac = binding_mac(&secret);
    mac.update(terminal_id.as_bytes());
    mac.update(b":");
    mac.update(store_id.as_bytes());
    mac.update(b":");
    mac.update(instance_id.as_bytes());

    let result = mac.finalize();
    Ok(hex::encode(result.into_bytes()))
}

/// Verify a device binding HMAC signature.
///
/// Constant-time, and it must stay that way. The obvious implementation —
/// re-sign and compare the two hex strings — is what this used to do, and it
/// short-circuits on the first differing byte, so the time to rejection leaks
/// how many leading hex characters of a forgery were correct. That is a
/// byte-at-a-time oracle against a value the caller can submit as often as it
/// likes. `crate::workspaces::verify_binding_hmac` already does this
/// correctly via `Mac::verify_slice` and its module records the same repair;
/// this is the second site, and the only one that still had it.
///
/// The verdict is not merely internal: it surfaces to the operator as
/// [`DeviceBindingDto::signature_valid`], so an attacker who can read that
/// flag gets the oracle's output back directly rather than having to time it.
///
/// # Errors
///
/// [`BridgeError::Internal`](crate::error::BridgeError::Internal) when the keyring cannot be read (a missing secret
/// is created on first use, exactly as [`sign_binding`] does) or the submitted
/// signature is not hex.
fn verify_binding(
    keyring: &dyn kasirmu_security::Keyring,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
    signature: &str,
) -> Result<bool, BridgeError> {
    let secret = keyring
        .get_secret(DEVICE_BINDING_KEYRING_NAME)
        .map_err(|e| BridgeError::Internal(format!("keyring read failed: {e}")))?;
    // No secret yet means no binding could have been signed with one, so a
    // submitted signature cannot match. Refusing here (rather than letting
    // `sign_binding` mint a secret as a side effect of a READ) also keeps this
    // fn free of writes: `verify_binding` is called from the diagnostic DTO
    // builder, and a probe must not mutate the device.
    let Some(secret) = secret else {
        return Ok(false);
    };

    let mut mac = binding_mac(&secret);
    mac.update(terminal_id.as_bytes());
    mac.update(b":");
    mac.update(store_id.as_bytes());
    mac.update(b":");
    mac.update(instance_id.as_bytes());

    // A malformed (non-hex) submission is a failed verification, not an error:
    // `hex::decode` returning Err must not become a distinguishable outcome.
    let Ok(expected) = hex::decode(signature) else {
        return Ok(false);
    };
    Ok(mac.verify_slice(&expected).is_ok())
}

// ── DTOs ──────────────────────────────────────────────────────────────

/// Terminal DTO for the front-end.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalDto {
    /// Unique identifier.
    pub id: String,
    /// Base62 dynamic terminal code (e.g. "01", "02").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Display name.
    pub name: String,
    /// ID of the associated device.
    pub device_id: String,
    /// Whether this is active.
    pub is_active: bool,
    /// Last Seen At.
    pub last_seen_at: Option<String>,
    /// Metadata.
    pub metadata: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<Terminal> for TerminalDto {
    fn from(t: Terminal) -> Self {
        Self {
            id: t.id,
            code: None,
            name: t.name,
            device_id: t.device_id,
            is_active: t.is_active,
            last_seen_at: t.last_seen_at,
            metadata: t.metadata,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

/// Helper to enrich a [`TerminalDto`] with its Base62 code.
pub fn to_terminal_dto(store: &Store<'_>, terminal: Terminal) -> Result<TerminalDto, CoreError> {
    // Propagates, for the same reason as `to_location_dto`.
    let code = store.get_terminal_code(&terminal.id)?;
    let mut dto = TerminalDto::from(terminal);
    dto.code = code;
    Ok(dto)
}

/// Arguments for registering a new terminal.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RegisterTerminalArgs {
    /// Display name.
    pub name: String,
    /// ID of the associated device.
    pub device_id: String,
    /// Terminal Secret.
    pub terminal_secret: Option<String>,
    /// Metadata.
    pub metadata: Option<String>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for RegisterTerminalArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisterTerminalArgs")
            .field("name", &self.name)
            .field("device_id", &self.device_id)
            .field("terminal_secret", &"<redacted>")
            .field("metadata", &self.metadata)
            .finish()
    }
}

/// Result of registering a new terminal.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RegisterTerminalResult {
    /// Unique identifier.
    pub id: String,
}

/// Arguments for updating a terminal.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTerminalArgs {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: Option<String>,
    /// ID of the associated device.
    pub device_id: Option<String>,
    /// Terminal Secret.
    pub terminal_secret: Option<String>,
    /// Whether this is active.
    pub is_active: Option<bool>,
    /// Metadata.
    pub metadata: Option<String>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for UpdateTerminalArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateTerminalArgs")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("device_id", &self.device_id)
            .field("terminal_secret", &"<redacted>")
            .field("is_active", &self.is_active)
            .field("metadata", &self.metadata)
            .finish()
    }
}

/// Result of updating a terminal.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTerminalResult {
    /// Unique identifier.
    pub id: String,
}

/// Terminal-door gate: resolve, permission, then a DIRECT
/// live-account read. The permission gate checks `is_active` only
/// and `resolve_session` revalidation is windowed (first resolve
/// skips), so without this a trashed-but-active holder could
/// register, rebind or delete terminals -- and ping mutates too,
/// so reads take the same gate rather than staying windowed.
async fn require_permission_live(
    ctx: &BridgeCtx<'_>,
    token: &str,
    permission: &str,
) -> Result<kasirmu_core::session::SessionContext, BridgeError> {
    let session = ctx.resolve_session(token)?;
    ctx.require_session_permission(&session, permission).await?;
    let live: bool = ctx.lock_global().await.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 AND deleted_at IS NULL AND is_active = 1)",
        rusqlite::params![session.user_id],
        |r| r.get(0),
    )?;
    if !live {
        return Err(BridgeError::PermissionDenied("account is not live".into()));
    }
    Ok(session)
}

// ── Read Commands ────────────────────────────────────────────────────

/// List terminals from the store resolved from a session token. ADR #7.
pub async fn list_terminals_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<TerminalDto>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    run_list_terminals(&db)
}

/// List every terminal held by `conn` as DTOs — the read half of
/// [`list_terminals_scoped`].
pub fn run_list_terminals(conn: &rusqlite::Connection) -> Result<Vec<TerminalDto>, BridgeError> {
    let store = Store::new(conn);
    let terminals = store.list_terminals()?;
    let dtos: Vec<TerminalDto> = terminals
        .into_iter()
        .map(|t| to_terminal_dto(&store, t))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(dtos)
}

/// Get a terminal from the store resolved from a session token. ADR #7.
pub async fn get_terminal_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: String,
) -> Result<Option<TerminalDto>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    validate_identity("id", &id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let terminal = store.get_terminal(&id)?;
    let dto = terminal.map(|t| to_terminal_dto(&store, t)).transpose()?;

    Ok(dto)
}

/// Ping a terminal in the store resolved from a session token. ADR #7.
pub async fn ping_terminal_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: String,
) -> Result<(), BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    validate_identity("id", &id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.ping_terminal(&id)?;

    tracing::debug!(id, "terminal pinged (scoped)");
    Ok(())
}

/// List terminal overrides from the store resolved from a session token. ADR #7.
pub async fn list_terminal_overrides_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
) -> Result<Vec<TerminalFeatureOverride>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let overrides = store.list_terminal_overrides(&terminal_id)?;

    Ok(overrides)
}

/// List terminal profiles from the store resolved from a session token. ADR #7.
pub async fn list_terminal_profiles_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<TerminalProfileDto>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let profiles = store.list_terminal_profiles()?;
    Ok(profiles.into_iter().map(TerminalProfileDto::from).collect())
}

/// Get a terminal profile from the store resolved from a session token. ADR #7.
pub async fn get_terminal_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
) -> Result<Option<TerminalProfileDto>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let profile = store.get_terminal_profile(&terminal_id)?;

    Ok(profile.map(TerminalProfileDto::from))
}

/// Get device binding from the store resolved from a session token. ADR #7.
pub async fn get_device_binding_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
) -> Result<DeviceBindingDto, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_READ).await?;
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    // The binding lives on the GLOBAL identity DB row the boot resolver picks
    // for this device — the same row `set_device_binding_scoped` writes. The
    // store-registered terminal the UI names is only the key into it.
    let source = store_registered_terminal(ctx, &session.store_id, &terminal_id)?;
    let global: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
    let store = Store::new(&global);
    let dto = match store.get_terminal_by_device_id(&source.device_id)? {
        Some(target) => {
            let binding = store.get_terminal_binding(&target.id)?;
            build_device_binding_dto(&target.id, binding)?
        }
        None => build_device_binding_dto(&source.id, None)?,
    };
    Ok(dto)
}

fn build_device_binding_dto(
    terminal_id: &str,
    binding: Option<(String, String, String)>,
) -> Result<DeviceBindingDto, BridgeError> {
    match binding {
        None => Ok(DeviceBindingDto {
            bounded: false,
            bound_store_id: None,
            bound_instance_id: None,
            signature_valid: false,
        }),
        Some((store_id, instance_id, signature)) => {
            let keyring = binding_keyring()?;
            // BR-C2: a keyring READ FAILURE is not a signature verdict, so it
            // must not become one here. `verify_binding` returns `Ok(false)` for
            // every input it can actually judge — a non-hex signature, a
            // signature for another store, one minted with another secret — and
            // `Err` only when the credential store itself could not be read.
            // `.unwrap_or(false)` collapsed both into "invalid signature", which
            // told the operator their binding had been forged when the truth was
            // "this machine's keyring is locked". That is the wrong repair to
            // prompt: the indicated action is a re-bind, which destroys a
            // binding that was never wrong.
            let valid = verify_binding(
                keyring.as_ref(),
                terminal_id,
                &store_id,
                &instance_id,
                &signature,
            )?;

            Ok(DeviceBindingDto {
                bounded: true,
                bound_store_id: Some(store_id),
                bound_instance_id: Some(instance_id),
                signature_valid: valid,
            })
        }
    }
}

// ── Write Commands ───────────────────────────────────────────────────

/// Register a terminal in the store resolved from a session token. ADR #7.
pub async fn register_terminal_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: RegisterTerminalArgs,
) -> Result<RegisterTerminalResult, BridgeError> {
    // Malformed fields refuse Invalid before the session gate (the H-3
    // write-door shape blank already had), preserving error mapping and
    // gate order; `create_terminal` re-checks for direct writers, and
    // refusing here keeps a malformed field from arming the quota gate.
    for (field, value) in [("name", &args.name), ("device_id", &args.device_id)] {
        trimmed_identity_strict_control(Some(value.clone()))
            .filter(|t| t == value)
            .ok_or_else(|| BridgeError::Invalid(format!("{field} blank/padded/control")))?;
    }

    let session =
        require_permission_live(ctx, session_token, permissions::TERMINALS_REGISTER).await?;

    let sub = {
        let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        kasirmu_core::TenantSubscription::validate_clock_rollback(&global_db)?;
        kasirmu_core::TenantSubscription::load(&global_db, "default")?
            .ok_or_else(|| BridgeError::Internal("default tenant subscription not found".into()))?
    };
    sub.verify_signature()?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let mut terminal = Terminal::new(args.name, args.device_id);
    if let Some(secret) = args.terminal_secret {
        terminal = terminal.with_secret(secret);
    }
    if let Some(meta) = args.metadata {
        terminal = terminal.with_metadata(meta);
    }

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    // Ledger time (store DB), as at the product door: the global-ledger
    // rollback check cannot see trading time, so the quota tier is
    // judged against the store ledger.
    store.enforce_terminal_quota(
        &Entitlements::from_subscription_for_connection(&sub, &db, UsageCounts::default()).tier,
    )?;
    store.create_terminal(&terminal)?;

    tracing::info!(id = %terminal.id, name = %terminal.name, "terminal registered (scoped)");
    Ok(RegisterTerminalResult { id: terminal.id })
}

/// Update a terminal in the store resolved from a session token. ADR #7.
pub async fn update_terminal_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: UpdateTerminalArgs,
) -> Result<UpdateTerminalResult, BridgeError> {
    validate_identity("id", &args.id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);

    let mut terminal = store
        .get_terminal(&args.id)?
        .ok_or_else(|| BridgeError::Invalid(format!("terminal '{}' not found", args.id)))?;

    if let Some(name) = args.name {
        validate_not_empty("name", &name).map_err(|e| BridgeError::Invalid(e.to_string()))?;
        terminal.name = name;
    }
    if let Some(device_id) = args.device_id {
        validate_identity_exact("device_id", &device_id)
            .map_err(|e| BridgeError::Invalid(e.to_string()))?;
        terminal.device_id = device_id;
    }
    if let Some(secret) = args.terminal_secret {
        terminal.terminal_secret = Some(secret);
    }
    if let Some(active) = args.is_active {
        terminal.is_active = active;
    }
    if let Some(meta) = args.metadata {
        terminal.metadata = Some(meta);
    }

    store.update_terminal(&terminal)?;

    tracing::info!(id = %terminal.id, "terminal updated (scoped)");
    Ok(UpdateTerminalResult { id: terminal.id })
}

/// Delete a terminal in the store resolved from a session token. ADR #7.
pub async fn delete_terminal_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: String,
) -> Result<(), BridgeError> {
    validate_identity("id", &id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session =
        require_permission_live(ctx, session_token, permissions::TERMINALS_DELETE).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.delete_terminal(&id)?;

    tracing::info!(id, "terminal deleted (scoped)");
    Ok(())
}

/// Set a terminal override in the store resolved from a session token. ADR #7.
pub async fn set_terminal_override_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
    feature: String,
    enabled: bool,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("feature", &feature).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.set_terminal_override(&terminal_id, &feature, enabled)?;

    tracing::info!(
        terminal_id,
        feature,
        enabled,
        "terminal feature override set (scoped)"
    );
    Ok(())
}

/// Delete a terminal override in the store resolved from a session token. ADR #7.
pub async fn delete_terminal_override_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
    feature: String,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("feature", &feature).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.delete_terminal_override(&terminal_id, &feature)?;

    tracing::info!(
        terminal_id,
        feature,
        "terminal feature override deleted (scoped)"
    );
    Ok(())
}

// ── Terminal Profile Commands ──────────────────────────────────────

/// Terminal profile DTO for the front-end.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalProfileDto {
    /// ID of the associated terminal.
    pub terminal_id: String,
    /// Profile Type.
    pub profile_type: String,
    /// Locked Screen.
    pub locked_screen: Option<String>,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<TerminalProfile> for TerminalProfileDto {
    fn from(p: TerminalProfile) -> Self {
        Self {
            terminal_id: p.terminal_id,
            profile_type: p.profile_type,
            locked_screen: p.locked_screen,
            updated_at: p.updated_at,
        }
    }
}

/// Arguments for `set_terminal_profile`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SetTerminalProfileArgs {
    /// ID of the associated terminal.
    pub terminal_id: String,
    /// Profile Type.
    pub profile_type: String,
    /// Locked Screen.
    pub locked_screen: Option<String>,
}

/// Set a terminal profile in the store resolved from a session token. ADR #7.
pub async fn set_terminal_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: SetTerminalProfileArgs,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &args.terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("profile_type", &args.profile_type)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.set_terminal_profile(
        &args.terminal_id,
        &args.profile_type,
        args.locked_screen.as_deref(),
    )?;

    tracing::info!(
        terminal_id = %args.terminal_id,
        profile_type = %args.profile_type,
        "terminal profile set (scoped)"
    );
    Ok(())
}

/// Delete a terminal profile in the store resolved from a session token. ADR #7.
pub async fn delete_terminal_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.delete_terminal_profile(&terminal_id)?;

    tracing::info!(terminal_id, "terminal profile deleted (scoped)");
    Ok(())
}

// ── Device Binding Commands ────────────────────────────────────────

#[cfg(test)]
thread_local! {
    /// Test-only keyring override for the device-binding commands.
    static TEST_BINDING_KEYRING: std::cell::RefCell<Option<Box<dyn kasirmu_security::Keyring>>> =
        std::cell::RefCell::new(None);
}

/// Install the keyring a test wants the binding commands to sign with.
#[cfg(test)]
pub(crate) fn set_test_binding_keyring(keyring: Box<dyn kasirmu_security::Keyring>) {
    TEST_BINDING_KEYRING.with(|c| *c.borrow_mut() = Some(keyring));
}

/// Acquire the keyring used to sign a device binding.
///
/// Production is exactly [`kasirmu_security::default_keyring`]. Under
/// `cfg(test)` a thread-local override lets a test drive the REAL command
/// bodies with an in-memory keyring — the OS keyring is not injectable, and a
/// platform credential store would make an end-to-end binding test depend on
/// machine state. The override is compiled out of production, so behaviour
/// there is unchanged.
pub(crate) fn binding_keyring() -> Result<Box<dyn kasirmu_security::Keyring>, BridgeError> {
    #[cfg(test)]
    if let Some(keyring) = TEST_BINDING_KEYRING.with(|c| c.borrow_mut().take()) {
        return Ok(keyring);
    }
    binding_keyring_from(kasirmu_security::default_keyring())
}

/// The error mapping behind [`binding_keyring`], split out so the
/// unavailable-keyring arm is driven in tests on hosts that HAVE a
/// keyring: a platform credential store that cannot be opened is an
/// Internal fault naming the keyring, never a silent in-memory
/// substitute whose signatures no later boot could verify. Mirrors
/// `security.rs::default_keyring_from`.
fn binding_keyring_from(
    keyring: Result<Box<dyn kasirmu_security::Keyring>, kasirmu_security::SecurityError>,
) -> Result<Box<dyn kasirmu_security::Keyring>, BridgeError> {
    keyring.map_err(|e| BridgeError::Internal(format!("keyring unavailable: {e}")))
}

/// Read the store-registered terminal a binding command names.
///
/// The device binding is owned by the GLOBAL identity DB — the boot resolver
/// reads it there (no session exists at boot, so it cannot open a store db) —
/// but the terminal the UI names is registered in the session's per-store DB.
/// This reads that row so its `device_id` can key the global row the boot
/// resolver will pick.
fn store_registered_terminal(
    ctx: &BridgeCtx<'_>,
    session_store_id: &str,
    terminal_id: &str,
) -> Result<Terminal, BridgeError> {
    let conn = ctx
        .db_manager
        .open_store(session_store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Store::new(&db).get_terminal(terminal_id)?.ok_or_else(|| {
        CoreError::NotFound {
            entity: "terminal",
            id: terminal_id.to_owned(),
        }
        .into()
    })
}

/// Mirror `source` into the global identity DB and return the row the boot
/// resolver will pick for this device.
///
/// `ensure_terminal_addressable` inserts the store terminal when it has no
/// global row, and reuses the row that already covers the `device_id`
/// otherwise (`device_id` is UNIQUE, so the MultiTerminal auto-register path's
/// row is the one reused). `get_terminal_by_device_id` then names exactly the
/// row `resolve_boot_store` reads — which is why the signature must be minted
/// over THAT id, not the store row's.
fn resolve_global_terminal(
    global: &rusqlite::Connection,
    source: &Terminal,
    bound_location_id: &str,
) -> Result<Terminal, BridgeError> {
    let store = Store::new(global);
    store.ensure_terminal_addressable(source, DEFAULT_TENANT_ID, Some(bound_location_id))?;
    store
        .get_terminal_by_device_id(&source.device_id)?
        .ok_or_else(|| {
            CoreError::NotFound {
                entity: "terminal",
                id: source.id.clone(),
            }
            .into()
        })
}

/// Arguments for setting a device binding.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SetDeviceBindingArgs {
    /// ID of the associated terminal.
    pub terminal_id: String,
    /// ID of the associated bound store.
    pub bound_store_id: String,
    /// ID of the associated bound instance.
    pub bound_instance_id: String,
}

/// Set a device binding in the store resolved from a session token. ADR #7.
pub async fn set_device_binding_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: SetDeviceBindingArgs,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &args.terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("bound_store_id", &args.bound_store_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("bound_instance_id", &args.bound_instance_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    // The bound store is caller-supplied and the signed binding steers
    // boot into it, so it must sit inside the caller's branch scope —
    // the session-store gate above cannot answer for another store.
    // Global assignments and legacy users stay unrestricted (the
    // scoped checker's documented carve-outs).
    {
        let global_db = ctx.lock_global().await;
        let global_store = Store::new(&global_db);
        ctx.require_user_permission_scoped(
            &global_store,
            &session.user_id,
            kasirmu_core::permissions::TERMINALS_EDIT,
            Some(&args.bound_store_id),
            Some(&session.type_key),
        )?;
    }

    // The UI binds a terminal from the session's STORE db, but the boot
    // resolver reads the binding from the GLOBAL identity DB: it runs before
    // any session exists, so the global db is the only one it can open.
    // Writing the binding into the store db put it where boot never looks, so
    // a saved binding was silently ignored and the device booted into the
    // primary store. Mirror the store terminal into global and bind the row
    // boot resolves for this device.
    let source = store_registered_terminal(ctx, &session.store_id, &args.terminal_id)?;
    let global: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
    let store = Store::new(&global);
    let target = resolve_global_terminal(&global, &source, &args.bound_store_id)?;
    // Sign over the GLOBAL row id: the boot verifier hashes the id of the row
    // it resolved by `device_id`, so a signature over the store id would never
    // verify.
    let signature = {
        let keyring = binding_keyring()?;
        sign_binding(
            keyring.as_ref(),
            &target.id,
            &args.bound_store_id,
            &args.bound_instance_id,
        )?
    };
    store.update_terminal_binding(
        &target.id,
        &args.bound_store_id,
        &args.bound_instance_id,
        &signature,
    )?;

    tracing::info!(
        terminal_id = %target.id,
        store_id = %args.bound_store_id,
        instance_id = %args.bound_instance_id,
        "device binding set (scoped)"
    );
    Ok(())
}

/// DTO for device binding info.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceBindingDto {
    /// Bounded.
    pub bounded: bool,
    /// ID of the associated bound store.
    pub bound_store_id: Option<String>,
    /// ID of the associated bound instance.
    pub bound_instance_id: Option<String>,
    /// Signature Valid.
    pub signature_valid: bool,
}

/// Clear a device binding in the store resolved from a session token. ADR #7.
pub async fn clear_device_binding_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    terminal_id: String,
) -> Result<(), BridgeError> {
    validate_identity("terminal_id", &terminal_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let session = require_permission_live(ctx, session_token, permissions::TERMINALS_EDIT).await?;
    // Clear on the same GLOBAL row `set_device_binding_scoped` writes — the
    // row the boot resolver reads.
    let source = store_registered_terminal(ctx, &session.store_id, &terminal_id)?;
    let global: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
    let store = Store::new(&global);
    if let Some(target) = store.get_terminal_by_device_id(&source.device_id)? {
        store.clear_terminal_binding(&target.id)?;
    }

    tracing::info!(terminal_id = %source.id, "device binding cleared (scoped)");
    Ok(())
}

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod terminals_tests;

#[cfg(test)]
mod terminals_identity_tests {
    use super::*;
    use crate::testing::TestBridge;

    #[tokio::test]
    async fn device_binding_refuses_bound_store_outside_assignment_branches() {
        use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

        let tb = TestBridge::new();
        let edit = tb
            .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
            .await;
        let terminal = {
            let conn = tb.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            let terminal = Terminal::new("POS-SCOPED", "dev-scoped");
            Store::new(&db).create_terminal(&terminal).unwrap();
            terminal
        };
        let ctx = tb.ctx();
        {
            let global = ctx.lock_global().await;
            Store::new(&global)
                .set_assignment(
                    "user-pin-terminals:edit",
                    "role-pin-terminals:edit",
                    &AssignmentSpec {
                        scope_mode: ScopeMode::Scoped,
                        branches_all: false,
                        branches: vec!["store-pin".into()],
                        workspaces_all: true,
                        workspaces: vec![],
                        scope_type: ScopeType::Organization,
                        scope_id: None,
                    },
                )
                .unwrap();
        }
        let result = set_device_binding_scoped(
            &ctx,
            &edit,
            SetDeviceBindingArgs {
                terminal_id: terminal.id,
                bound_store_id: "default".into(),
                bound_instance_id: "ws-1".into(),
            },
        )
        .await;
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "branch-scoped caller must not bind a device into another store: {result:?}"
        );
    }
}

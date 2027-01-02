//! Terminal management Tauri commands.
//!
//! CRUD operations for registered POS terminals. Each POS device
//! registers itself with a unique name and device identifier.

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tauri::{State, command};

use kasirmu_core::{Store, Terminal, TerminalFeatureOverride};

use foundation::identity::{
    trimmed_identity_strict_control, validate_identity, validate_identity_exact,
};

use crate::commands::authz::{require_permission_for_session, require_permission_for_user_scoped};
use crate::error::AppError;
use crate::state::AppState;
use kasirmu_bridge::memo::DEFAULT_TENANT_ID;
use kasirmu_core::availability::UsageCounts;
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::permissions;

type HmacSha256 = Hmac<Sha256>;

/// Keyring name for the device binding HMAC secret (parity with the
/// desktop client's `DEVICE_BINDING_KEYRING_NAME`).
pub const DEVICE_BINDING_KEYRING_NAME: &str = "oz-pos/device-binding-hmac-key";

/// Compute an HMAC-SHA256 signature for a device binding.
///
/// The signature covers `{terminal_id}:{bound_store_id}:{bound_instance_id}`
/// using a secret stored in the OS keyring. If no secret exists yet, one is
/// generated and stored. Parity with the desktop client's `sign_binding`.
fn sign_binding(
    keyring: &dyn kasirmu_security::Keyring,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
) -> Result<String, AppError> {
    let secret = keyring
        .get_secret(DEVICE_BINDING_KEYRING_NAME)
        .map_err(|e| AppError::Internal(format!("keyring read failed: {e}")))?;

    let secret = match secret {
        Some(s) => s,
        None => {
            let new_secret = uuid::Uuid::now_v7().to_string();
            keyring
                .set_secret(DEVICE_BINDING_KEYRING_NAME, &new_secret)
                .map_err(|e| AppError::Internal(format!("keyring write failed: {e}")))?;
            new_secret
        }
    };

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| AppError::Internal(format!("HMAC init failed: {e}")))?;
    mac.update(terminal_id.as_bytes());
    mac.update(b":");
    mac.update(store_id.as_bytes());
    mac.update(b":");
    mac.update(instance_id.as_bytes());

    let result = mac.finalize();
    Ok(hex::encode(result.into_bytes()))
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

// ── Device binding ────────────────────────────────────────────────────
//
// Parity with the desktop client (audit-open-findings residual): a tablet can be
// bound to a store+instance so `resolve_boot_store` auto-boots into it.
// The binding signature is an HMAC-SHA256 over
// `{terminal_id}:{bound_store_id}:{bound_instance_id}` keyed by a secret
// stored in the OS keyring — a tampered binding (DB row edited without the
// keyring secret) fails verification and falls back to the primary store.

/// Arguments for setting a terminal's device binding.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SetDeviceBindingArgs {
    /// ID of the terminal to bind.
    pub terminal_id: String,
    /// ID of the associated bound store.
    pub bound_store_id: String,
    /// ID of the associated bound instance.
    pub bound_instance_id: String,
}

/// Set a device binding with the caller resolved from a session token.
///
/// Get the device binding for one terminal. ADR #7 scoped.
///
/// THE TABLET NEEDED THIS AND DID NOT HAVE IT (2026-10-25). The mobile shell
/// registered `set_device_binding_scoped` and neither the read nor the clear, so
/// `TerminalManagementScreen` called two commands this shell never exposed.
/// `getDeviceBindingScoped` at :289 loads the binding panel, and at :383 it
/// refreshes AFTER a successful `setDeviceBindingScoped` — so on a tablet the
/// binding was written and the screen still reported failure, which is the worst
/// of the shapes: a silent success behind a visible error.
///
/// The bridge already carries the rule (`kasirmu_bridge::terminals`,
/// `TERMINALS_READ`, F-017) and the desktop command is a five-line delegate to it,
/// so this is the same delegate rather than a second implementation.
#[command]
#[specta::specta]
pub async fn get_device_binding_scoped(
    session_token: String,
    terminal_id: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_bridge::terminals::DeviceBindingDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::terminals::get_device_binding_scoped(&ctx, &session_token, terminal_id)
        .await
        .map_err(Into::into)
}

/// Clear (unbind) a terminal's device binding. ADR #7 scoped.
///
/// Same gap and same reasoning as the read above: the UI's
/// `clearDeviceBindingScoped` at :397 had no tablet command behind it, so unbinding
/// a device from the tablet failed with `command not found` after the operator had
/// already confirmed the destructive action.
#[command]
#[specta::specta]
pub async fn clear_device_binding_scoped(
    session_token: String,
    terminal_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::terminals::clear_device_binding_scoped(&ctx, &session_token, terminal_id)
        .await
        .map_err(Into::into)
}
/// ADR #7 variant: the session token binds the caller instead of a
/// client-supplied `user_id`. The binding row still lives in the GLOBAL
/// identity DB where the tablet's `resolve_boot_store` reads it.
///
/// Gate parity with the bridge door the desktop shell delegates to
/// (`kasirmu_bridge::terminals::set_device_binding_scoped`): identities
/// are validated first, then the scope-aware `TERMINALS_EDIT` gate runs
/// on BOTH the session store and the caller-supplied bound store — the
/// signed binding steers boot into that store, so the session-store
/// gate alone cannot answer for another store — and only then is the
/// named terminal read, and the named instance must belong to the bound
/// store before anything is signed or persisted. This door used to read
/// the terminal first and gate with the plain non-scope-aware helper
/// afterwards, so a scoped
/// editor could bind the device into a store outside their assignment
/// and any session holder could probe terminal existence ahead of the
/// gate. Global assignments and legacy users without an assignment
/// stay unrestricted, as in the bridge.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn set_device_binding_scoped(
    session_token: String,
    args: SetDeviceBindingArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    // Validate before session, source read, or keyring construction
    // (bridge parity): a blank bound id must refuse as Invalid, not
    // reach the OS keyring — whose Linux construction spawns a runtime
    // and panics inside one.
    validate_identity("terminal_id", &args.terminal_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("bound_store_id", &args.bound_store_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("bound_instance_id", &args.bound_instance_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_EDIT).await?;
    {
        let db_guard = state.db.lock().await;
        let store = Store::new(&db_guard);
        require_permission_for_user_scoped(
            &store,
            &session.user_id,
            permissions::TERMINALS_EDIT,
            Some(&args.bound_store_id),
            Some(&session.type_key),
        )?;
    }

    // Read the store-registered terminal the UI named only after the
    // gate (and before taking the global lock, for lock order), so its
    // `device_id` can key the global row the boot resolver reads.
    let source = store_registered_terminal(&state, &session.store_id, &args.terminal_id)?;
    require_bound_instance_in_bound_store(&state, &args)?;
    {
        let db_guard: tokio::sync::MutexGuard<'_, rusqlite::Connection> = state.db.lock().await;
        // Acquire the (non-Send) keyring only after the lock so no `.await`
        // point holds it — Tauri requires command futures to be Send.
        let keyring = kasirmu_security::default_keyring()
            .map_err(|e| AppError::Internal(format!("keyring unavailable: {e}")))?;
        run_set_device_binding(&db_guard, keyring.as_ref(), &source, &args)?;
    }

    tracing::info!(
        terminal_id = %args.terminal_id,
        store_id = %args.bound_store_id,
        instance_id = %args.bound_instance_id,
        "device binding set (tablet, scoped)"
    );
    Ok(())
}

/// Read the store-registered terminal a binding command names.
///
/// The device binding is owned by the GLOBAL identity DB — where the tablet's
/// `resolve_boot_store` reads it (it has no session, so it can only open the
/// global db) — but the terminal the UI names is registered in the session's
/// per-store DB. This reads that row so its `device_id` can key the global row
/// the boot resolver will pick.
fn store_registered_terminal(
    state: &AppState,
    session_store_id: &str,
    terminal_id: &str,
) -> Result<Terminal, AppError> {
    let conn = state
        .db_manager
        .open_store(session_store_id)
        .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    Store::new(&db).get_terminal(terminal_id)?.ok_or_else(|| {
        kasirmu_core::CoreError::NotFound {
            entity: "terminal",
            id: terminal_id.to_owned(),
        }
        .into()
    })
}

/// Refuse a binding pair whose instance is not the bound store's own.
///
/// The scope gate above answers for the bound STORE, but nothing checked
/// that the named instance belongs to it: cross-store instance rows live in
/// a store file, so this door would sign and persist a store+instance pair
/// boot can never honour (boot falls back to primary for a foreign or
/// absent instance). Validate against the bound store's own database --
/// the same lookup boot performs -- before anything is mirrored, signed or
/// persisted, so a refused pair leaves no partial binding behind.
fn require_bound_instance_in_bound_store(
    state: &AppState,
    args: &SetDeviceBindingArgs,
) -> Result<(), AppError> {
    let conn = state
        .db_manager
        .open_store(&args.bound_store_id)
        .map_err(|e| AppError::Internal(format!("opening bound store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("bound store db lock: {e}")))?;
    match Store::new(&db).get_workspace_instance(&args.bound_instance_id, None) {
        Ok(dto) if dto.store_id == args.bound_store_id => Ok(()),
        Ok(_) | Err(kasirmu_core::CoreError::Db(rusqlite::Error::QueryReturnedNoRows)) => {
            Err(AppError::Invalid(format!(
                "bound instance '{}' does not belong to bound store '{}'",
                args.bound_instance_id, args.bound_store_id
            )))
        }
        Err(e) => Err(e.into()),
    }
}

/// Shared binding write behind `set_device_binding_scoped` (extracted for testing). The unscoped
/// `set_device_binding` this used to serve was retired on 2026-09-16 (T7-4): it took a
/// caller-named `user_id`, was registered in neither shell, and no production UI code named it.
pub(crate) fn run_set_device_binding(
    conn: &rusqlite::Connection,
    keyring: &dyn kasirmu_security::Keyring,
    source: &Terminal,
    args: &SetDeviceBindingArgs,
) -> Result<(), AppError> {
    validate_identity("terminal_id", &args.terminal_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("bound_store_id", &args.bound_store_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("bound_instance_id", &args.bound_instance_id)
        .map_err(|e| AppError::Invalid(e.to_string()))?;

    let store = Store::new(conn);
    // The UI names a terminal from the session's STORE db, but the binding is
    // owned by the GLOBAL identity DB where `resolve_boot_store` reads it.
    // Mirror the store terminal into global (it has no global row until it is
    // made addressable) and bind the row the boot resolver picks by
    // `device_id` — signing over THAT id, which is what the boot verifier
    // hashes. Binding `args.terminal_id` directly failed `NotFound` on a real
    // tablet, because a store-registered terminal has no global row.
    store.ensure_terminal_addressable(source, DEFAULT_TENANT_ID, Some(&args.bound_store_id))?;
    let target = store
        .get_terminal_by_device_id(&source.device_id)?
        .ok_or_else(|| {
            AppError::Internal(format!(
                "terminal '{}' not found after mirroring into the global db",
                source.id
            ))
        })?;

    let signature = sign_binding(
        keyring,
        &target.id,
        &args.bound_store_id,
        &args.bound_instance_id,
    )?;

    store.update_terminal_binding(
        &target.id,
        &args.bound_store_id,
        &args.bound_instance_id,
        &signature,
    )?;
    Ok(())
}

// ── Commands ──────────────────────────────────────────────────────────

fn run_list_terminals(conn: &rusqlite::Connection) -> Result<Vec<TerminalDto>, AppError> {
    let store = Store::new(conn);
    let terminals = store.list_terminals()?;
    // Propagates. A code that cannot be READ is not a terminal without one; the
    // `.unwrap_or(None)` made a failed read byte-identical to a never-assigned
    // code, across the whole listing.
    // Propagates. A code that cannot be READ is not a terminal without one; the
    // `.unwrap_or(None)` made a failed read byte-identical to a never-assigned
    // code, across the whole listing.
    let mut dtos = Vec::with_capacity(terminals.len());
    for t in terminals {
        let code = store.get_terminal_code(&t.id)?;
        let mut dto = TerminalDto::from(t);
        dto.code = code;
        dtos.push(dto);
    }
    Ok(dtos)
}

/// List all registered terminals resolved from a session token. ADR #7.
///
/// F-017 parity: the gate now matches `kasirmu_bridge::terminals::list_terminals_scoped`,
/// which this shell's command mirrors. The tablet's copy of this surface never
/// picked the per-domain check up, so any authenticated session on a tablet —
/// including a cashier with no terminals role — could enumerate every terminal
/// in the store with its device id and metadata. It sat on this shell's own
/// registration ledger the whole time.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn list_terminals_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<TerminalDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_READ).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // Checked before the store connection is locked: no await inside that lock.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    run_list_terminals(&db)
}

/// Get a single terminal by id resolved from a session token. ADR #7.
///
/// F-017 parity, as for `list_terminals_scoped`. The bridge validates the id
/// after the gate; this shell has always validated first, which differs only in
/// which error a caller with both a bad id and no permission sees.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn get_terminal_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<TerminalDto>, AppError> {
    validate_identity("id", &id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_READ).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    let terminal = store.get_terminal(&id)?;
    // Propagates, for the same reason as `run_list_terminals` above.
    let code = store.get_terminal_code(&id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(terminal.map(|t| {
        let mut dto = TerminalDto::from(t);
        dto.code = code;
        dto
    }))
}

/// Register a new terminal resolved from a session token. ADR #7.
///
/// BRIDGE-7 slice C parity with
/// `kasirmu_bridge::terminals::register_terminal_scoped`: strict identity
/// for `name` and `device_id` (blank/padded/control refuses), then the
/// session, then `terminals:register`, and only then the tenant
/// subscription load/verify. This copy used to check the name with
/// `validate_not_empty` alone — a padded or control-bearing name
/// registered on a tablet and refused on desktop — and loaded the
/// subscription before the gate, so an unauthenticated caller could
/// trigger and distinguish subscription errors.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn register_terminal_scoped(
    session_token: String,
    args: RegisterTerminalArgs,
    state: State<'_, AppState>,
) -> Result<RegisterTerminalResult, AppError> {
    // Malformed fields refuse Invalid before the session gate (the bridge
    // write-door shape); refusing here also keeps a malformed field from
    // arming the quota gate below.
    for (field, value) in [("name", &args.name), ("device_id", &args.device_id)] {
        trimmed_identity_strict_control(Some(value.clone()))
            .filter(|t| t == value)
            .ok_or_else(|| AppError::Invalid(format!("{field} blank/padded/control")))?;
    }

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_REGISTER).await?;

    let mut terminal = Terminal::new(args.name, args.device_id);
    if let Some(secret) = args.terminal_secret {
        terminal = terminal.with_secret(secret);
    }
    if let Some(meta) = args.metadata {
        terminal = terminal.with_metadata(meta);
    }

    let sub = {
        let global_db = state.db.lock().await;
        kasirmu_core::TenantSubscription::validate_clock_rollback(&global_db)?;
        kasirmu_core::TenantSubscription::load(&global_db, "default")?
            .ok_or_else(|| AppError::Internal("default tenant subscription not found".into()))?
    };
    sub.verify_signature()?;

    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::register_terminal_scoped`, and
    // the settings T4-1 fix in shape: this command used to take
    // `user_id: String` and check `require_permission_for_user(&store, &user_id,
    // …)`. The shared wrapper (`ui/src/api/terminals.ts:53-54`) sends only
    // `{ sessionToken, args }`, so Tauri rejected the call before the body ran —
    // "missing required key user_id" — and the actor the caller could name was
    // anyway a forgeable input. The session now supplies both.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    store.enforce_terminal_quota(
        &Entitlements::from_subscription(&sub, UsageCounts::default()).tier,
    )?;
    store.create_terminal(&terminal)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id = %terminal.id, name = %terminal.name, "terminal registered");
    Ok(RegisterTerminalResult { id: terminal.id })
}

/// Update an existing terminal resolved from a session token. ADR #7.
///
/// Malformed `name`/`device_id` refuse Invalid before the session gate,
/// the register door's shape: register strict-checks both fields, but
/// update checked the name with `validate_not_empty` alone after the
/// gate and the store read, so a padded/control rename answered with
/// the session/permission result or the core store's validation error
/// instead of the door's Invalid. The core store remains the backstop
/// for direct writers.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn update_terminal_scoped(
    session_token: String,
    args: UpdateTerminalArgs,
    state: State<'_, AppState>,
) -> Result<UpdateTerminalResult, AppError> {
    validate_identity("id", &args.id).map_err(|e| AppError::Invalid(e.to_string()))?;
    if let Some(name) = &args.name {
        validate_identity_exact("name", name).map_err(|e| AppError::Invalid(e.to_string()))?;
    }
    if let Some(device_id) = &args.device_id {
        validate_identity_exact("device_id", device_id)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
    }

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_EDIT).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::update_terminal_scoped`, and the
    // T4-1 shape again: `user_id: String` was a required argument the wrapper at
    // `ui/src/api/terminals.ts:61-62` never sends, so the call was rejected before
    // its body ran. Gating on the session also moves the check ahead of the
    // store lock, which is why a not-found id now reports the permission result
    // first when the caller lacks `terminals:edit`.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);

    let mut terminal = store
        .get_terminal(&args.id)?
        .ok_or_else(|| AppError::Invalid(format!("terminal '{}' not found", args.id)))?;

    if let Some(name) = args.name {
        terminal.name = name;
    }
    if let Some(device_id) = args.device_id {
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
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id = %terminal.id, "terminal updated");
    Ok(UpdateTerminalResult { id: terminal.id })
}

/// Update a terminal's last_seen_at timestamp (heartbeat) resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn ping_terminal_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("id", &id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_READ).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::ping_terminal_scoped`: a ping
    // touches the device, so it is gated at the read tier the bridge chose.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    store.ping_terminal(&id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::debug!(id, "terminal pinged");
    Ok(())
}

/// Delete a terminal by id resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn delete_terminal_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("id", &id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_DELETE).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::delete_terminal_scoped`. This is
    // the most destructive command on the surface, and it carried both halves of
    // the settings T4-1 defect at once: `user_id: String` was required while
    // `ui/src/api/terminals.ts:77-78` sends only `{ sessionToken, id }`, so the
    // delete never reached its body on a tablet; and the actor whose permission
    // was checked was whichever user id the caller chose to name.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    store.delete_terminal(&id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id, "terminal deleted");
    Ok(())
}

/// List all feature overrides for a terminal resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn list_terminal_overrides_scoped(
    session_token: String,
    terminal_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<TerminalFeatureOverride>, AppError> {
    validate_identity("terminal_id", &terminal_id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_READ).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::list_terminal_overrides_scoped`.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    let overrides = store.list_terminal_overrides(&terminal_id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(overrides)
}

/// Set (upsert) a feature override for a terminal resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn set_terminal_override_scoped(
    session_token: String,
    terminal_id: String,
    feature: String,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("terminal_id", &terminal_id).map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("feature", &feature).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_EDIT).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::set_terminal_override_scoped`;
    // `ui/src/api/terminals.ts` sends `{ sessionToken, terminalId, feature,
    // enabled }`, so the dropped `user_id` was never supplied and the write was
    // rejected before it ran.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    store.set_terminal_override(&terminal_id, &feature, enabled)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(
        terminal_id,
        feature,
        enabled,
        "terminal feature override set"
    );
    Ok(())
}

/// Delete a single feature override for a terminal resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn delete_terminal_override_scoped(
    session_token: String,
    terminal_id: String,
    feature: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("terminal_id", &terminal_id).map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_identity("feature", &feature).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::TERMINALS_EDIT).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    // F-017 parity with `kasirmu_bridge::terminals::delete_terminal_override_scoped`.
    let db_guard: std::sync::MutexGuard<'_, rusqlite::Connection> = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    store.delete_terminal_override(&terminal_id, &feature)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(terminal_id, feature, "terminal feature override deleted");
    Ok(())
}

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod tests;

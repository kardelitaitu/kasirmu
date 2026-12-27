//! Cloud-sync command bodies (configure, push and pull) — the tauri-free half
//! of `apps/desktop-tauri/src/commands/sync.rs`.
//!
//! Wave F: thirteen commands move here. The three `pg_sync_*` commands stay in
//! the shell because they need the `PgSyncDaemon` handle on `AppState`, which
//! lives in `platform-sync` — a crate this one does not depend on.
//!
//! Gate order is a verbatim port of the shell: resolve the session, enforce
//! `sync:manage` where the shell enforced it (`get_sync_settings_scoped`,
//! `get_pg_sync_settings_scoped` and `test_sync_connection` carry no gate and
//! none is invented), then open the caller's store and take its connection
//! lock. The push/pull cycles keep their three- and four-phase structure: a
//! short lock to read, HTTP with no lock held, a short lock to write, and the
//! one token-refresh retry on `AuthExpired`. The pull writes one pre-pull
//! backup beside the live DB and then disposes of it: removed on success,
//! retained (one per database, newest) on failure — see
//! `dispose_pre_pull_backup`.

use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use kasirmu_core::db::Store;
use kasirmu_core::permissions;
use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult, SyncConfig};

use crate::ctx::{BridgeCtx, SyncConflictCredentials};
use crate::error::BridgeError;

/// Stores the sync credential a completed device link earned (ADR #54 §2.5 step 7).
///
/// The two keys are the ones the sync daemon already reads, so turning sync on afterwards finds
/// them. The secret goes through its typed encrypting setter rather than a raw settings write:
/// the credential-storage-form gate treats `sync_terminal_secret` as device-protected, and a
/// plain write would both fail that gate and leave a secret in the clear.
///
/// Returns whether anything was stored; a link that earned no credential is not an error.
pub async fn store_linked_terminal(
    ctx: &BridgeCtx<'_>,
    terminal: Option<&kasirmu_core::desktop_link::TerminalCredential>,
) -> Result<bool, BridgeError> {
    let Some(terminal) = terminal else {
        return Ok(false);
    };
    if !terminal.issued {
        return Ok(false);
    }
    let (Some(terminal_id), Some(device_secret)) = (
        terminal.terminal_id.as_deref(),
        terminal.device_secret.as_deref(),
    ) else {
        // `issued` without both halves is a server contract violation, not a user problem.
        return Err(BridgeError::Internal(
            "the link reply claimed a credential without one".to_string(),
        ));
    };
    if terminal_id.trim().is_empty() || device_secret.trim().is_empty() {
        // An empty half is the same contract violation spelled
        // differently: storing it would enable sync under a blank
        // identity the daemon can never authenticate. The secret is
        // only checked for blankness — a non-blank one is stored
        // byte-for-byte below, padding included.
        return Err(BridgeError::Internal(
            "the link reply claimed a credential without one".to_string(),
        ));
    }
    let server_url = {
        let conn = ctx.lock_global().await;
        // One transaction for the whole credential: a fault on the
        // secret or enabled write must not strand a terminal id with
        // no secret (or a secret with sync still off) — a half-linked
        // install the daemon can never authenticate, earned by a link
        // reply that no longer exists to retry from.
        let tx = conn.unchecked_transaction()?;
        Settings::set_sync_terminal_id(&tx, terminal_id)?;
        Settings::set_sync_terminal_secret(&tx, device_secret)?;
        Settings::set_sync_enabled(&tx, true)?;
        let server_url = Settings::get_sync_server_url(&tx)?.unwrap_or_default();
        tx.commit()?;
        server_url
    };

    if !server_url.is_empty() {
        let token_resp =
            sync_client::request_token_client_credentials(&server_url, terminal_id, device_secret)
                .await;
        // Collapsed: `token.is_some()` was checked and then re-proved by the
        // `if let` immediately inside it, so the outer test could only ever be
        // true. Clippy's collapsible_if (C25) is right that this was one
        // condition written twice.
        if token_resp.ok
            && let Some(ref token_str) = token_resp.token
        {
            let conn = ctx.lock_global().await;
            Settings::set_sync_api_key(&conn, token_str)?;
        }
    }

    Ok(true)
}

/// Get the current sync configuration settings.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncSettingsDto {
    /// Server Url.
    pub server_url: Option<String>,
    /// Has Api Key.
    pub has_api_key: bool,
    /// Enabled.
    pub enabled: bool,
    /// The origin the app actually resolves to (ADR #55): the environment
    /// override, an attested pin, or the canonical compiled origin.
    pub resolved_origin: String,
    /// Which tier supplied `resolved_origin` — `env-override`, `pinned`, `main`,
    /// `fallback` or `debug-local`. Carried so the settings surface can say *why*
    /// an origin won: a silent fallback is otherwise indistinguishable from
    /// misconfiguration.
    pub resolved_origin_source: String,
}

/// Update sync settings.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSyncSettingsArgs {
    /// Server Url.
    pub server_url: Option<String>,
    /// Api Key.
    pub api_key: Option<String>,
    /// Enabled.
    pub enabled: bool,
}

impl std::fmt::Debug for UpdateSyncSettingsArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateSyncSettingsArgs")
            .field("server_url", &self.server_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// Reject a save that would claim sync is on while it cannot run: `enabled`
/// requires an absolute http(s) URL the transport can actually reach.
///
/// Without this an operator could clear the URL and leave the Enable toggle on;
/// the row then says `enabled = true` (the Settings screen's "not configured"
/// hint is keyed on `!enabled`, so it hides) while the daemon skips every tick
/// because `server_url` is empty. A schemeless or non-http target is refused for
/// the same reason: the transport would fail on every tick while the UI
/// reported sync as on.
pub fn validate_sync_target(server_url: Option<&str>, enabled: bool) -> Result<(), BridgeError> {
    if !enabled {
        return Ok(());
    }
    let Some(url) = server_url.map(str::trim).filter(|url| !url.is_empty()) else {
        return Err(BridgeError::Invalid(
            "enabling sync requires a server URL (for example https://sync.example.com)".into(),
        ));
    };
    // Parse, do not prefix-match: "https://?tenant=1" has something
    // after the scheme and no host at all, and a credential-bearing
    // URL would persist a password in the settings row while the
    // transport quietly sends it as basic auth. Both saved as
    // "configured" under the prefix check and failed every cycle.
    let usable = reqwest::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https")
            && parsed.host_str().is_some_and(|host| !host.is_empty())
            && parsed.username().is_empty()
            && parsed.password().is_none()
    });
    if !usable {
        return Err(BridgeError::Invalid(format!(
            "enabling sync requires an absolute http(s) server URL, got {url:?}"
        )));
    }
    Ok(())
}

/// Persist sync settings (server URL, API key, enabled flag) atomically.
///
/// All three writes execute inside a single SQLite transaction so a
/// failure on any one rolls back the others — the same atomicity fix the
/// tablet client landed. Clearing the server URL (passing `null` or an
/// empty string) writes an EMPTY row rather than deleting it: that
/// row-presence contract is what `sync_bootstrap::should_auto_provision`
/// relies on to distinguish a cleared+disabled install from a fresh one.
pub fn update_sync_settings_data(
    conn: &Connection,
    args: &UpdateSyncSettingsArgs,
) -> Result<(), BridgeError> {
    validate_sync_target(args.server_url.as_deref(), args.enabled)?;
    let tx = conn.unchecked_transaction()?;
    // Always update server URL (passing `null` or empty string clears it).
    //
    // STORED AS THE VALIDATOR SAW IT (round 63): `validate_sync_target` trims
    // before checking, so a pasted `" https://host "` passed the guard and was
    // then written verbatim. The daemon builds `format!("{base}/api/sync/push")`,
    // which reqwest refuses for a padded base — the install looked configured
    // and failed every cycle, with the padding invisible in the field. Trim here,
    // once, at the only boundary all three hosts write through.
    let url = args.server_url.as_deref().unwrap_or("").trim();
    Settings::set_sync_server_url(&tx, url)?;
    // Only update API key if `Some(key)` was passed from the UI.
    // When `args.api_key` is `None` (the masked API field on the front-end was not modified),
    // preserve the existing key stored in the database.
    if let Some(ref key) = args.api_key {
        Settings::set_sync_api_key(&tx, key)?;
    }
    Settings::set_sync_enabled(&tx, args.enabled)?;
    tx.commit()?;
    Ok(())
}

// ── PostgreSQL sync settings & daemon commands ──────────────────

/// PostgreSQL sync configuration (the PG transport's connection settings).
/// `has_password` reports whether a secret is stored — the password itself
/// is never echoed back to the front-end.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PgSyncSettingsDto {
    /// Whether PostgreSQL sync is enabled.
    pub enabled: bool,
    /// PostgreSQL hostname or IP.
    pub host: Option<String>,
    /// PostgreSQL port.
    pub port: Option<String>,
    /// PostgreSQL database name.
    pub dbname: Option<String>,
    /// PostgreSQL user.
    pub user: Option<String>,
    /// Whether a password is stored (never echoed back).
    pub has_password: bool,
    /// Whether the transport requires a TLS connection to PostgreSQL.
    pub require_tls: bool,
}

/// Business logic for `get_pg_sync_settings` (extracted for testing).
pub fn run_get_pg_sync_settings(conn: &Connection) -> Result<PgSyncSettingsDto, BridgeError> {
    Ok(PgSyncSettingsDto {
        enabled: Settings::is_pg_sync_enabled(conn)?,
        host: Settings::get_pg_sync_host(conn)?.filter(|s| !s.is_empty()),
        port: Settings::get_pg_sync_port(conn)?.filter(|s| !s.is_empty()),
        dbname: Settings::get_pg_sync_dbname(conn)?.filter(|s| !s.is_empty()),
        user: Settings::get_pg_sync_user(conn)?.filter(|s| !s.is_empty()),
        has_password: Settings::get_pg_sync_password(conn)?.is_some_and(|s| !s.is_empty()),
        require_tls: Settings::get_pg_sync_require_tls(conn)?,
    })
}

/// Update PG sync settings.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePgSyncSettingsArgs {
    /// Whether PostgreSQL sync is enabled.
    pub enabled: bool,
    /// PostgreSQL hostname or IP (`None` clears).
    pub host: Option<String>,
    /// PostgreSQL port (`None` clears).
    pub port: Option<String>,
    /// PostgreSQL database name (`None` clears).
    pub dbname: Option<String>,
    /// PostgreSQL user (`None` clears).
    pub user: Option<String>,
    /// PostgreSQL password — written only when `Some`, so the UI's masked
    /// untouched field never blanks the stored secret (mirror of the
    /// HTTP sync API-key handling).
    pub password: Option<String>,
    /// Whether the transport requires a TLS connection to PostgreSQL.
    /// Written only when present, so a partial update that omits the
    /// field preserves the stored requirement instead of silently
    /// stripping TLS (mirror of the password handling above).
    pub require_tls: Option<bool>,
}

impl std::fmt::Debug for UpdatePgSyncSettingsArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdatePgSyncSettingsArgs")
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("dbname", &self.dbname)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("require_tls", &self.require_tls)
            .finish()
    }
}

/// Reject an `enabled` PG sync save whose connection fields cannot work: the
/// daemon would otherwise build no transport and skip every cycle (a silent
/// "on" that pushes nothing).
fn validate_pg_target(args: &UpdatePgSyncSettingsArgs) -> Result<(), BridgeError> {
    if !args.enabled {
        return Ok(());
    }
    let present = |value: Option<&str>| value.is_some_and(|value| !value.trim().is_empty());
    let mut missing = Vec::new();
    for (label, value) in [
        ("host", args.host.as_deref()),
        ("database name", args.dbname.as_deref()),
        ("user", args.user.as_deref()),
    ] {
        if !present(value) {
            missing.push(label);
        }
    }
    if !missing.is_empty() {
        return Err(BridgeError::Invalid(format!(
            "enabling PostgreSQL sync requires {}",
            missing.join(", ")
        )));
    }
    // Presence is not usability: a host/dbname/user carrying inner
    // whitespace or control characters is stored trimmed-but-verbatim
    // and handed to the transport, which can never connect with it —
    // the same silent "on" the presence check exists to refuse.
    for (label, value) in [
        ("host", args.host.as_deref()),
        ("database name", args.dbname.as_deref()),
        ("user", args.user.as_deref()),
    ] {
        if value.is_some_and(|value| {
            value
                .trim()
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        }) {
            return Err(BridgeError::Invalid(format!(
                "PostgreSQL {label} must not contain whitespace"
            )));
        }
    }
    if let Some(port) = args
        .port
        .as_deref()
        .map(str::trim)
        .filter(|port| !port.is_empty())
    {
        // Digits only: u16 parsing accepts a leading "+", which the
        // transport then receives verbatim as the port spelling.
        match port
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| port.parse::<u16>())
        {
            Some(Ok(parsed)) if parsed > 0 => {}
            _ => {
                return Err(BridgeError::Invalid(format!(
                    "PostgreSQL port must be 1-65535, got {port:?}"
                )));
            }
        }
    }
    Ok(())
}

/// Persist PG sync settings atomically in a single transaction.
///
/// Extracted as a free function so the persistence contract (optional
/// field clearing + password preservation) can be tested without a Tauri
/// runtime, mirroring `update_sync_settings_data`.
pub fn update_pg_sync_settings_data(
    conn: &Connection,
    args: &UpdatePgSyncSettingsArgs,
) -> Result<(), BridgeError> {
    validate_pg_target(args)?;
    let tx = conn.unchecked_transaction()?;
    Settings::set_pg_sync_enabled(&tx, args.enabled)?;
    // `None` (or an empty string) clears the field — the same row-presence
    // contract the HTTP sync URL handling uses.
    //
    // STORED AS THE VALIDATOR SAW IT (round 68, the PG twin of round 63's
    // `SYNC-PADDED-URL-STORED-VERBATIM-01`): `validate_pg_target` trims before
    // its presence checks and before parsing the port, so padded values passed
    // the guard and were then written verbatim. The daemon hands these strings
    // to the transport as the connection target, so the padding became a
    // permanent connect/parse failure on a target the Settings screen called
    // configured. `None` stays `None`; only the stored spelling changes.
    let target = |value: Option<&str>| value.unwrap_or("").trim().to_string();
    Settings::set_pg_sync_host(&tx, &target(args.host.as_deref()))?;
    Settings::set_pg_sync_port(&tx, &target(args.port.as_deref()))?;
    Settings::set_pg_sync_dbname(&tx, &target(args.dbname.as_deref()))?;
    Settings::set_pg_sync_user(&tx, &target(args.user.as_deref()))?;
    // A password is a credential, not a target: it is written byte-for-byte,
    // because trimming it would silently change the secret.
    if let Some(ref password) = args.password {
        Settings::set_pg_sync_password(&tx, password)?;
    }
    // Absent require_tls preserves the stored value: defaulting it to
    // false wrote an explicit 0 on any unrelated PG settings save and
    // silently stripped the TLS requirement.
    if let Some(require_tls) = args.require_tls {
        Settings::set_pg_sync_require_tls(&tx, require_tls)?;
    }
    tx.commit()?;
    Ok(())
}

// Debug-only fallback URL used by the status-bar health probe so the sync
// indicator can recover while auto-provisioning is still writing the
// persisted settings row. Points at the unified cloud server.
#[cfg(debug_assertions)]
const LOCAL_DEV_SYNC_URL: &str = kasirmu_core::server_origin::MAIN_SERVER_ORIGIN;

/// Resolve the URL used by the status-bar health probe.
///
/// Explicitly supplied and persisted URLs always win. The debug-only local
/// fallback is intentionally added here rather than in the frontend so the
/// status indicator can recover even while auto-provisioning is still writing
/// the persisted settings row.
pub fn resolve_sync_probe_url(
    candidate: Option<String>,
    saved: Option<String>,
    allow_local_fallback: bool,
) -> Option<String> {
    if let Some(url) = candidate.filter(|url| !url.trim().is_empty()) {
        return Some(url.trim().to_string());
    }
    if let Some(url) = saved.filter(|url| !url.trim().is_empty()) {
        return Some(url.trim().to_string());
    }

    // Every caller still passes this flag in every profile; only the debug arm below
    // reads it, because production must not probe an unexpected URL. Name the unused
    // arm rather than renaming the parameter or deleting the caller's intent.
    #[cfg(not(debug_assertions))]
    let _ = allow_local_fallback;

    // The health indicator must be able to probe the cloud server before
    // the asynchronous bootstrap has persisted URL/key settings. Keep this
    // fallback debug-only so production never probes an unexpected URL.
    // An empty URL is unconfigured; an explicit opt-out is represented by
    // keeping a configured URL and disabling sync.
    #[cfg(debug_assertions)]
    if allow_local_fallback {
        return Some(LOCAL_DEV_SYNC_URL.to_string());
    }

    None
}

/// Arguments for `sync_pull`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncPullArgs {
    /// Must be `true` to proceed with the destructive pull.
    /// Prevents accidental local-data overwrite from UI double-clicks
    /// or programmatic calls without user consent (H-2).
    pub confirm_destructive: bool,
}

/// Reject a pull that lacks explicit destructive consent (H-2).
///
/// Extracted as a free function so the consent gate can be unit-tested
/// without a Tauri runtime.
pub fn validate_pull_consent(args: &SyncPullArgs) -> Result<(), BridgeError> {
    if !args.confirm_destructive {
        return Err(BridgeError::Invalid(
            "confirm_destructive must be true to proceed with sync pull".into(),
        ));
    }
    Ok(())
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Get sync settings resolved from a session token. ADR #7.
pub async fn get_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<SyncSettingsDto, BridgeError> {
    // ungated-ok: read-only, and the api key is reduced to a presence bool below
    let session = ctx.resolve_session(session_token)?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let server_url = Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty());
    let api_key = Settings::get_sync_api_key(&db)?.filter(|k| !k.is_empty());
    let enabled = Settings::is_sync_enabled(&db)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let resolved = kasirmu_core::attestation::resolved_origin();
    Ok(SyncSettingsDto {
        server_url,
        has_api_key: api_key.is_some(),
        enabled,
        resolved_origin: resolved.url,
        resolved_origin_source: resolved.source.as_str().to_string(),
    })
}

/// Update sync settings.
pub async fn update_sync_settings(
    ctx: &BridgeCtx<'_>,
    args: UpdateSyncSettingsArgs,
) -> Result<(), BridgeError> {
    let db = ctx.lock_global().await;
    update_sync_settings_data(&db, &args)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

/// Update sync settings (scoped).
pub async fn update_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: UpdateSyncSettingsArgs,
) -> Result<(), BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    update_sync_settings_data(&db, &args)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

/// Get PG sync settings (scoped).
pub async fn get_pg_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<PgSyncSettingsDto, BridgeError> {
    // ungated-ok: read-only pg connection settings; the password is not in the DTO
    let session = ctx.resolve_session(session_token)?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    run_get_pg_sync_settings(&db)
}

/// Update PG sync settings (scoped).
pub async fn update_pg_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: UpdatePgSyncSettingsArgs,
) -> Result<(), BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    update_pg_sync_settings_data(&db, &args)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

/// Request a sync token (scoped).
pub async fn request_sync_token_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<sync_client::TokenResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let resolved = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty())
    }; // conn + db dropped here — std::sync::MutexGuard is not Send
    match resolved {
        Some(u) => {
            Ok(sync_client::request_token(&u, sync_client::admin_key_from_env().as_deref()).await)
        }
        None => Ok(sync_client::TokenResult {
            ok: false,
            token: None,
            status: "No server URL configured".into(),
            expires_at: None,
        }),
    }
}

/// Get sync plan (scoped).
pub async fn get_sync_plan_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<sync_client::TenantPlanResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let (url, api_key) = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        let config = SyncConfig::from_settings(&store)?;
        match config {
            Some(c) => (Some(c.server_url), c.api_key),
            None => (None, None),
        }
    };
    match (url, api_key) {
        (Some(u), Some(key)) => Ok(sync_client::fetch_tenant_plan(&u, &key).await),
        _ => Ok(sync_client::TenantPlanResult {
            ok: false,
            plan: None,
            status: "Sync is not configured".into(),
        }),
    }
}

/// Test the cloud sync connection by pinging the configured server
/// (pre-session, no authentication required). Falls back to the cloud
/// probe URL when no URL is saved, so the login screen's sync indicator
/// works out of the box.
pub async fn test_sync_connection(
    ctx: &BridgeCtx<'_>,
) -> Result<sync_client::PingResult, BridgeError> {
    let (saved, api_key, allow_local_fallback) = {
        let db = ctx.lock_global().await;
        let saved = Settings::get_sync_server_url(&db)?;
        // Read alongside the URL so the credential verdict can be reported in
        // the same answer: `/health` is public, so reachability alone would
        // draw a green pill over a refused credential.
        let api_key = Settings::get_sync_api_key(&db)?;
        let allow_local_fallback = saved.as_deref().is_none_or(|value| value.trim().is_empty());
        (saved, api_key, allow_local_fallback)
    }; // db lock dropped here
    let resolved = resolve_sync_probe_url(None, saved, allow_local_fallback);
    Ok(probe_resolved_sync_url(resolved, api_key.as_deref()).await)
}

/// Probe the resolved sync URL, or answer "not configured" when there
/// is none.
///
/// One definition for both probe doors: the unscoped and scoped
/// variants carried byte-identical copies of this match, and the
/// `None` arm is reachable only in a release build (a debug build's
/// local fallback always supplies a URL when none is saved), so
/// neither door's tests could reach it. As a free function the arm
/// the release build actually runs is the arm the tests pin.
async fn probe_resolved_sync_url(
    resolved: Option<String>,
    api_key: Option<&str>,
) -> sync_client::PingResult {
    match resolved {
        Some(u) => sync_client::probe_sync_connection(&u, api_key).await,
        // No URL to probe, so no credential check was made: `auth: None` is the
        // documented value for a reachability-only answer (`PingResult::auth`).
        None => sync_client::PingResult {
            ok: false,
            status: "No server URL configured".into(),
            latency_ms: None,
            auth: None,
        },
    }
}

/// Test sync connection (scoped).
pub async fn test_sync_connection_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<sync_client::PingResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let (saved, api_key, allow_local_fallback) = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let saved = Settings::get_sync_server_url(&db)?;
        // See `test_sync_connection`: the credential verdict rides the same
        // probe so a refused key cannot render green.
        let api_key = Settings::get_sync_api_key(&db)?;
        let allow_local_fallback = saved.as_deref().is_none_or(|value| value.trim().is_empty());
        (saved, api_key, allow_local_fallback)
    }; // conn + db dropped here
    let resolved = resolve_sync_probe_url(None, saved, allow_local_fallback);
    Ok(probe_resolved_sync_url(resolved, api_key.as_deref()).await)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Sync run (scoped — 3-phase with auth refresh).
pub async fn sync_run_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<SyncAttemptResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    // Phase 1: Read config from DB (brief lock).
    let mut config = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        match SyncConfig::from_settings(&store)? {
            Some(c) => c,
            None => {
                return Ok(SyncAttemptResult {
                    synced: 0,
                    failed: 0,
                    error: Some("Sync is not configured or disabled".into()),
                    plan_required: false,
                });
            }
        }
    };

    let mut total_synced = 0;
    let mut total_failed = 0;

    // O-H07: Drain pending offline queue in bounded batches rather than
    // uploading an unbounded backlog in a single HTTP request.
    loop {
        let pending_items = {
            let conn = ctx
                .db_manager
                .open_store(&session.store_id)
                .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
            let db = conn
                .lock()
                .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
            let store = Store::new(&db);
            store.list_pending_offline_for_push_bounded(
                kasirmu_core::offline::DEFAULT_MAX_OUTBOX_BATCH_ITEMS,
            )?
        };

        if pending_items.is_empty() {
            break;
        }

        let batch_count = pending_items.len();

        // Phase 2: Async HTTP push (no DB lock held).
        let mut outcomes = sync_client::send_items_to_server(&config, &pending_items).await;

        // ADR sync-auth-hardening P1: refresh token once on 401.
        if matches!(outcomes, Err(sync_client::SyncHttpError::AuthExpired)) {
            let client_credentials = {
                let session = ctx.resolve_session(session_token)?;
                let conn = ctx
                    .db_manager
                    .open_store(&session.store_id)
                    .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                let db = conn
                    .lock()
                    .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                match (
                    Settings::get_sync_terminal_id(&db)?,
                    Settings::get_sync_terminal_secret(&db)?,
                ) {
                    (Some(id), Some(secret)) => Some((id, secret)),
                    _ => None,
                }
            };
            let fresh_key = sync_client::request_refresh_token(
                &config.server_url,
                client_credentials
                    .as_ref()
                    .map(|(id, secret)| (id.as_str(), secret.as_str())),
            )
            .await;
            if let Some(ref fresh_key) = fresh_key {
                {
                    let session = ctx.resolve_session(session_token)?;
                    let conn = ctx
                        .db_manager
                        .open_store(&session.store_id)
                        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                    let db = conn
                        .lock()
                        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                    sync_client::persist_refreshed_api_key(&db, fresh_key)?;
                }
                let retry_config = {
                    let session = ctx.resolve_session(session_token)?;
                    let conn = ctx
                        .db_manager
                        .open_store(&session.store_id)
                        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                    let db = conn
                        .lock()
                        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                    let store = Store::new(&db);
                    SyncConfig::from_settings(&store)?
                };
                if let Some(cfg) = retry_config {
                    config = cfg.clone();
                    outcomes = sync_client::send_items_to_server(&cfg, &pending_items).await;
                }
            }
        }

        // Phase 3: Write outcomes back to DB (brief lock).
        let session = ctx.resolve_session(session_token)?;
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        let batch_result = match outcomes {
            Ok(outcomes) => sync_client::apply_sync_outcomes(&store, &pending_items, &outcomes)?,
            Err(sync_client::SyncHttpError::PlanRequired) => {
                return Ok(SyncAttemptResult {
                    synced: total_synced,
                    failed: total_failed,
                    error: Some("cloud sync requires a paid plan".into()),
                    plan_required: true,
                });
            }
            Err(e) => {
                let undelivered = sync_client::undelivered_batch(&e);
                return Ok(SyncAttemptResult {
                    synced: total_synced,
                    failed: total_failed,
                    error: undelivered.error,
                    plan_required: false,
                });
            }
        };

        total_synced += batch_result.synced;
        total_failed += batch_result.failed;

        if batch_result.plan_required || batch_result.error.is_some() {
            return Ok(SyncAttemptResult {
                synced: total_synced,
                failed: total_failed,
                error: batch_result.error,
                plan_required: batch_result.plan_required,
            });
        }

        if batch_count < kasirmu_core::offline::DEFAULT_MAX_OUTBOX_BATCH_ITEMS {
            break;
        }
    }

    Ok(SyncAttemptResult {
        synced: total_synced,
        failed: total_failed,
        error: None,
        plan_required: false,
    })
}

pub use kasirmu_security::pre_pull_backup as backup;
// The pre-pull backup family is private to the sync MODULE: the helpers take
// paths rather than a context, and `sync_tests.rs` reaches them through
// `use super::*`. Nothing outside `sync` needs them, so there is no re-export.
use backup::{dispose_pre_pull_backup, pre_pull_backup_path};
// `is_pre_pull_backup` and `prune_pre_pull_backups` are named only by
// `sync_tests.rs` through `use super::*` — the production pull path needs only
// the two above, so these are gated to the test build to keep the lib
// warning-free.
#[cfg(test)]
use backup::{is_pre_pull_backup, prune_pre_pull_backups};

/// Sync pull (scoped — 4-phase with auth refresh + backup). Takes the shell's
/// main database path only to recognise the LEGACY backup family that build
/// used to write; the backup itself is named after the store database it
/// clones, which this crate derives from `StoreDatabaseManager::store_db_path`.
pub async fn sync_pull_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: SyncPullArgs,
    db_path: &Path,
) -> Result<PullResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    validate_pull_consent(&args)?;

    // The database this pull mutates, and therefore the database the pre-pull
    // backup is a clone of. The backup is named after THIS file, not after
    // the shell's main database, so each store gets its own rotation scope.
    let store_db = ctx.db_manager.checked_store_db_path(&session.store_id)?;

    // Phase 1: Read config from DB (brief lock).
    let config_opt = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        SyncConfig::from_settings(&store)?
    };

    let config = match config_opt {
        Some(c) => c,
        None => {
            return Ok(PullResult {
                products_pulled: 0,
                tax_rates_pulled: 0,
                users_pulled: 0,
                error: Some("Sync is not configured or disabled".into()),
            });
        }
    };

    // Phase 2: Async HTTP fetch (no DB lock held).
    let mut snapshot = sync_client::fetch_snapshot_from_server(&config).await;

    // ADR sync-auth-hardening P1: refresh token once on 401.
    if matches!(snapshot, Err(sync_client::SyncHttpError::AuthExpired)) {
        let client_credentials = {
            let session = ctx.resolve_session(session_token)?;
            let conn = ctx
                .db_manager
                .open_store(&session.store_id)
                .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
            let db = conn
                .lock()
                .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
            match (
                Settings::get_sync_terminal_id(&db)?,
                Settings::get_sync_terminal_secret(&db)?,
            ) {
                (Some(id), Some(secret)) => Some((id, secret)),
                _ => None,
            }
        };
        let fresh_key = sync_client::request_refresh_token(
            &config.server_url,
            client_credentials
                .as_ref()
                .map(|(id, secret)| (id.as_str(), secret.as_str())),
        )
        .await;
        if let Some(fresh_key) = fresh_key {
            {
                let session = ctx.resolve_session(session_token)?;
                let conn = ctx
                    .db_manager
                    .open_store(&session.store_id)
                    .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                let db = conn
                    .lock()
                    .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                sync_client::persist_refreshed_api_key(&db, &fresh_key)?;
            }
            let retry_config = {
                let session = ctx.resolve_session(session_token)?;
                let conn = ctx
                    .db_manager
                    .open_store(&session.store_id)
                    .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                let db = conn
                    .lock()
                    .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                let store = Store::new(&db);
                SyncConfig::from_settings(&store)?
            };
            if let Some(cfg) = retry_config {
                snapshot = sync_client::fetch_snapshot_from_server(&cfg).await;
            }
        }
    }

    // Phase 3: Create a pre-pull backup (defence in depth — H-2).
    //
    // This file is deliberately UNFILTERED: `Store::backup` is the SQLite
    // online-backup page copy and consults no policy, so the settings deny
    // list applied to every export lane does not reach it. It is a complete
    // plaintext clone of the database, written beside the live file, and it
    // exists for one purpose — recovering a local DB that Phase 4 corrupts
    // half-way through. Phase 5 therefore decides its fate; it must not be
    // deleted before Phase 4 runs, or the recovery property is gone.
    let backup_path = {
        let session = ctx.resolve_session(session_token)?;
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        let timestamp = chrono::Utc::now().format("%Y%m%d%H%M%S").to_string();
        let backup_path = pre_pull_backup_path(&store_db, &timestamp);
        store
            .backup(&backup_path.display().to_string())
            .map_err(|e| {
                tracing::warn!(backup = %backup_path.display(), error = %e, "sync-pull backup failed");
                BridgeError::Internal(format!("sync-pull backup failed: {e}"))
            })?;
        tracing::info!(backup = %backup_path.display(), "pre-pull backup created");
        backup_path
    };

    // Phase 4: Apply snapshot to DB (brief lock).
    let applied = {
        let session = ctx.resolve_session(session_token)?;
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        match snapshot {
            Ok(s) => Ok(sync_client::apply_snapshot(&store, &s)?),
            // A failed fetch never touched the local database, so there is
            // nothing to recover from: still reported as an Ok result with
            // `error` set, exactly as before.
            Err(e) => Ok(PullResult {
                products_pulled: 0,
                tax_rates_pulled: 0,
                users_pulled: 0,
                error: Some(e.to_string()),
            }),
        }
    };

    // Phase 5: dispose of the pre-pull backup — deleted on success, retained
    // (one per database) on failure. Runs after the DB lock is released.
    dispose_pre_pull_backup(db_path, &store_db, &backup_path, applied.is_ok());
    applied
}

/// Settings changed sink (scoped — no-op for session-validated callers).
pub async fn settings_changed_sink_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    _key: &str,
    _value: Option<String>,
) -> Result<(), BridgeError> {
    // ungated-ok: deliberate no-op - authenticates, then takes no action
    ctx.resolve_scope(session_token)?;
    Ok(())
}

// ── Sync conflict review (scoped) ────────────────────────────────────────
//
// Thin, read-mostly client for the cloud conflict endpoints. Conflicts are
// recorded server-side (table `sync_conflicts`), so neither shell has a
// local copy to read — these commands exist only so the UI never holds a
// server URL or an API key of its own. Both commands gate on
// `permissions::SYNC_MANAGE` — the read because the queue is a management
// surface, the resolve because it decides which version of the data is
// true. Money is never merged here and never summed: a conflict is
// surfaced for a manager to decide, and this layer only transports that
// decision.
//
// The credential source is the per-client policy on the context
// (`SyncConflictCredentials`): desktop reads the global connection, the
// tablet reads the session's scoped store. Preserved, not collapsed.

/// Filters accepted by [`list_sync_conflicts_scoped`].
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
pub struct ListSyncConflictsArgs {
    /// `open` | `resolved` | `dismissed`; omitted means every status.
    pub status: Option<String>,
    /// `high` | `medium` | `low`; omitted means every severity.
    pub severity: Option<String>,
}

/// Arguments for [`resolve_sync_conflict_scoped`].
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct ResolveSyncConflictArgs {
    /// Row to resolve.
    pub id: String,
    /// The chosen side or a custom merge, stored verbatim on the row.
    pub resolution: String,
}

/// One flagged divergence, as returned by the cloud.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct SyncConflictDto {
    /// Row id.
    pub id: String,
    /// Entity type, e.g. `stock.adjusted`.
    pub entity_type: String,
    /// Entity the two mutations disagree about.
    pub entity_id: String,
    /// Terminal that produced the stored side.
    pub local_terminal_id: String,
    /// JSON version vector of the stored side. Never parsed client-side.
    pub local_vector: String,
    /// JSON version vector of the incoming side. Never parsed client-side.
    pub remote_vector: String,
    /// JSON body of the stored side.
    pub local_payload: String,
    /// JSON body of the incoming side.
    pub remote_payload: String,
    /// `high` | `medium` | `low`.
    pub severity: String,
    /// `open` | `resolved` | `dismissed`.
    pub status: String,
    /// Chosen side, once resolved.
    pub resolution: Option<String>,
    /// Who resolved it.
    pub resolved_by: Option<String>,
    /// When it was resolved.
    pub resolved_at: Option<String>,
    /// When the row was created.
    pub created_at: String,
}

/// COR-31: a bounded client for the conflict list/resolve commands.
///
/// Both commands used a bare `reqwest::Client::new()`, which has no
/// timeout at all. They are user-initiated UI calls, so an unbounded
/// hang pins the command forever and the spinner never clears. 10s
/// connect / 30s total matches the other bounded non-bulk JSON calls.
/// O-M32: one shared client, reused across calls.
fn bounded_conflict_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            or_unbounded_conflict_client(
                reqwest::Client::builder()
                    .connect_timeout(std::time::Duration::from_secs(10))
                    .timeout(std::time::Duration::from_secs(30))
                    .build(),
            )
        })
        .clone()
}

/// The bounded client, or — when the builder itself fails (a TLS
/// backend that will not initialise) — a plain client rather than a
/// panic inside a UI command. The fallback loses the timeouts, which
/// is why it is logged at error level; it keeps the conflict queue
/// reachable on a machine whose TLS stack is broken in a way the
/// bounded builder trips over. Split out as a free function so the
/// failure arm the production builder never takes in tests is the
/// arm the tests pin (the `probe_resolved_sync_url` pattern).
fn or_unbounded_conflict_client<E: std::fmt::Display>(
    built: Result<reqwest::Client, E>,
) -> reqwest::Client {
    built.unwrap_or_else(|e| {
        tracing::error!(
            error = %e,
            "could not build bounded HTTP client for sync conflicts; falling back to an unbounded client"
        );
        reqwest::Client::new()
    })
}

/// The configured sync server URL and API key, from the database the
/// client's credential policy names. `None` when no server is
/// configured — callers treat that as "no conflicts" / not resolved.
async fn sync_server_credentials(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Option<(String, Option<String>)>, BridgeError> {
    let (url, key) = match ctx.sync_conflict_credentials {
        SyncConflictCredentials::GlobalDb => {
            let db = ctx.lock_global().await;
            let url = Settings::get_sync_server_url(&db)
                .map_err(|e| BridgeError::Internal(e.to_string()))?;
            let key = Settings::get_sync_api_key(&db)
                .map_err(|e| BridgeError::Internal(e.to_string()))?;
            (url, key)
        }
        SyncConflictCredentials::ScopedStore => {
            let (_session, conn_arc) = ctx.resolve_scope(session_token)?;
            let db_guard = conn_arc
                .lock()
                .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
            let url = Settings::get_sync_server_url(&db_guard)?;
            let key = Settings::get_sync_api_key(&db_guard)?;
            (url, key)
        }
    };
    let url = url
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_string();
    if url.is_empty() {
        Ok(None)
    } else {
        Ok(Some((url, key)))
    }
}

/// List conflicts flagged for manager review (scoped).
pub async fn list_sync_conflicts_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ListSyncConflictsArgs,
) -> Result<Vec<SyncConflictDto>, BridgeError> {
    // The conflict queue is a management surface: it carries both sides
    // of a divergence the store has not yet accepted, so the read is
    // gated like the resolve beside it.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;

    let Some((base, key)) = sync_server_credentials(ctx, session_token).await? else {
        return Ok(Vec::new());
    };

    let mut request = bounded_conflict_client().get(format!("{base}/api/sync/conflicts"));
    if let Some(status) = &args.status {
        request = request.query(&[("status", status)]);
    }
    if let Some(severity) = &args.severity {
        request = request.query(&[("severity", severity)]);
    }
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }

    let response = request
        .send()
        .await
        .map_err(|e| BridgeError::Internal(format!("conflict list request failed: {e}")))?;

    #[derive(Deserialize)]
    struct Body {
        conflicts: Vec<SyncConflictDto>,
    }

    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| BridgeError::Internal(format!("conflict list read failed: {e}")))?;
    conflict_list_http_outcome(status, &text)?;
    let body: Body = serde_json::from_str(&text)
        .map_err(|e| BridgeError::Internal(format!("conflict list decode failed: {e}")))?;
    Ok(body.conflicts)
}

/// Check the conflict-list HTTP status before decoding.
///
/// `CONFLICT-LIST-STATUS`: the list used to decode the body without
/// looking at the status, so a `403 plan_required` surfaced as a
/// decode failure instead of the subscription copy. 2xx proceeds; a
/// plan gate is the typed subscription error; every other refusal
/// names the HTTP status.
pub fn conflict_list_http_outcome(
    status: reqwest::StatusCode,
    body: &str,
) -> Result<(), BridgeError> {
    if status.is_success() {
        return Ok(());
    }
    if status == reqwest::StatusCode::FORBIDDEN && body.contains("plan_required") {
        return Err(kasirmu_core::CoreError::SubscriptionUpgradeRequired(
            "cloud sync requires a paid plan".into(),
        )
        .into());
    }
    Err(BridgeError::Internal(format!(
        "the sync server refused the conflict list (HTTP {status})"
    )))
}

/// Map the sync server's answer to a conflict resolution to the
/// command's answer. `2xx` recorded; `404` unknown/foreign/already
/// closed (`Ok(false)`); anything else is a real failure
/// (`CONFLICT-RESOLVE-STATUS`).
pub fn conflict_resolve_outcome(status: reqwest::StatusCode) -> Result<bool, BridgeError> {
    if status.is_success() {
        return Ok(true);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    Err(BridgeError::Internal(format!(
        "the sync server refused the conflict resolution (HTTP {status})"
    )))
}

/// Percent-encode one URL path segment: everything outside the
/// unreserved set becomes %XX, so a caller-supplied id containing
/// `/`, `?` or `#` stays one segment naming one conflict row
/// instead of addressing a different endpoint under the stored
/// bearer key.
fn encode_path_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Record a manager's decision on a conflict (scoped). Returns
/// `false` when the row was not open; every other refusal is an `Err`.
pub async fn resolve_sync_conflict_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ResolveSyncConflictArgs,
) -> Result<bool, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;

    let Some((base, key)) = sync_server_credentials(ctx, session_token).await? else {
        return Ok(false);
    };

    let mut request = bounded_conflict_client()
        .post(format!(
            "{base}/api/sync/conflicts/{}/resolve",
            encode_path_segment(&args.id)
        ))
        .json(&serde_json::json!({ "resolution": args.resolution }));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }

    let response = request
        .send()
        .await
        .map_err(|e| BridgeError::Internal(format!("conflict resolve request failed: {e}")))?;

    conflict_resolve_outcome(response.status())
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod sync_tests;

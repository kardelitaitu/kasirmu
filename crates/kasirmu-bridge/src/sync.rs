//! Cloud-sync command bodies (configure, push and pull) — the tauri-free half
//! of `apps/desktop-tauri/src/commands/sync.rs`.
//!
//! Wave F: thirteen commands move here. The three `pg_sync_*` commands stay in
//! the shell because they need the `PgSyncDaemon` handle on `AppState`, which
//! lives in `platform-sync` — a crate this one does not depend on.
//!
//! Gate order is a verbatim port of the shell: resolve the session, enforce
//! `sync:manage` where the shell enforced it (the settings reads joined
//! that set in gate-debt batch 2, closing the tablet divergence the Wave 5
//! census left; `test_sync_connection` stays pre-session for the
//! lock-screen pill), then open the caller's store and take its connection
//! lock. The push/pull cycles keep their three- and four-phase structure: a
//! short lock to read, HTTP with no lock held, a short lock to write, and the
//! one token-refresh retry on `AuthExpired`. The pull writes one pre-pull
//! backup beside the live DB and then disposes of it: removed on success,
//! retained (one per database, newest) on failure — see
//! `dispose_pre_pull_backup`.

use std::path::Path;

use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::permissions;
use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult, SyncConfig};

use crate::ctx::{BridgeCtx, SyncConflictCredentials};
use crate::error::BridgeError;

/// Open the session store's connection, naming a failed open as the
/// Internal fault it is. Every sync door and every mid-cycle phase
/// spells this the same way; one helper keeps the message — and the
/// refusal — identical on all of them, including the phases a cycle
/// reaches only after an earlier phase already answered (the loop's
/// next pending read, the post-refresh config re-read, the pull's
/// apply), whose own copies no fault injection could reach without
/// racing the cycle between phases.
fn open_store_conn(
    ctx: &BridgeCtx<'_>,
    store_id: &str,
) -> Result<std::sync::Arc<std::sync::Mutex<Connection>>, BridgeError> {
    ctx.db_manager
        .open_store(store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))
}

/// Lock the store connection, naming a poisoned lock as the Internal
/// fault it is — the [`open_store_conn`] twin, for the same reason.
fn lock_store_db(
    conn: &std::sync::Mutex<Connection>,
) -> Result<std::sync::MutexGuard<'_, Connection>, BridgeError> {
    conn.lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))
}

/// Re-read the sync config after a token refresh persisted a fresh
/// key, so the retry runs under the new credential. One body behind
/// both cycles' retry: the session is resolved again (it may have
/// been revoked while the refresh was in flight, and a revoked
/// session must not retry under a key it no longer owns), then the
/// store is opened and locked afresh — no guard is held across the
/// HTTP phases.
fn refreshed_sync_config(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Option<SyncConfig>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
    let store = Store::new(&db);
    Ok(usable_sync_config(SyncConfig::from_settings(&store)?))
}

/// Apply a fetched pull snapshot to the session store (Phase 4 of
/// the pull). The session is resolved again for the same reason as
/// [`refreshed_sync_config`]: a session revoked while the fetch and
/// backup ran must not mutate the store. A failed fetch never
/// touched the local database, so there is nothing to recover from:
/// still reported as an Ok result with `error` set, exactly as
/// before.
fn apply_pull_snapshot(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    snapshot: Result<sync_client::Snapshot, sync_client::SyncHttpError>,
) -> Result<PullResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
    let store = Store::new(&db);
    match snapshot {
        Ok(s) => Ok(sync_client::apply_snapshot(&store, &s)?),
        Err(e) => Ok(PullResult {
            products_pulled: 0,
            tax_rates_pulled: 0,
            users_pulled: 0,
            error: Some(e.to_string()),
        }),
    }
}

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
    // The credential judgement (not issued / missing halves / both
    // present) lives in `foundation::sync_dto::judge_linked_terminal`;
    // `issued` without both halves is a server contract violation,
    // not a user problem, so it stays an Internal fault here.
    let (terminal_id, device_secret) = match foundation::sync_dto::judge_linked_terminal(
        terminal.issued,
        terminal.terminal_id.as_deref(),
        terminal.device_secret.as_deref(),
    ) {
        foundation::sync_dto::LinkedTerminalCredential::NotIssued => return Ok(false),
        foundation::sync_dto::LinkedTerminalCredential::MissingHalves => {
            return Err(BridgeError::Internal(
                "the link reply claimed a credential without one".to_string(),
            ));
        }
        foundation::sync_dto::LinkedTerminalCredential::Present {
            terminal_id,
            device_secret,
        } => (terminal_id, device_secret),
    };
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
        let server_url = Settings::get_sync_server_url(&tx)?.unwrap_or_default();
        // Blank/absent is pre-config and still enables; a present but
        // unusable target must not claim sync is on (egress refuses it).
        Settings::set_sync_enabled(&tx, sync_target_usable(Some(&server_url)) != Some(false))?;
        tx.commit()?;
        server_url
    };

    let server_url = server_url.trim();
    if sync_target_usable(Some(server_url)) == Some(true) {
        let token_resp =
            sync_client::request_token_client_credentials(server_url, terminal_id, device_secret)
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

/// The sync wire types and pure settings logic live in
/// `foundation::sync_dto`; re-exported here so every existing
/// `kasirmu_bridge::sync::…` path keeps naming the same type.
pub use foundation::sync_dto::{
    ListSyncConflictsArgs, PgSyncSettingsDto, ResolveSyncConflictArgs, SyncConflictDto,
    SyncPullArgs, SyncSettingsDto, UpdatePgSyncSettingsArgs, UpdateSyncSettingsArgs,
};

/// The transport-parser verdict on a sync target URL: `None` when
/// there is no non-blank URL to parse. Parse, do not prefix-match —
/// "https://?tenant=1" has something after the scheme and no host at
/// all, and a credential-bearing URL would persist a password in the
/// settings row while the transport quietly sends it as basic auth.
/// The parser (`reqwest::Url`) stays in the bridge; the judgement
/// over its verdict lives in `foundation::sync_dto`.
fn sync_target_usable(server_url: Option<&str>) -> Option<bool> {
    let url = server_url.map(str::trim).filter(|url| !url.is_empty())?;
    Some(reqwest::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https")
            && parsed.host_str().is_some_and(|host| !host.is_empty())
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
    }))
}

/// A config whose stored URL is unusable reads as not configured at egress.
pub(crate) fn usable_sync_config(config: Option<SyncConfig>) -> Option<SyncConfig> {
    let mut config = config.filter(|c| sync_target_usable(Some(&c.server_url)) == Some(true))?;
    config.server_url = config.server_url.trim().to_string();
    Some(config)
}

/// Reject a save that would claim sync is on while it cannot run.
/// The judgement and its refusal messages live in
/// `foundation::sync_dto::validate_sync_target`; this door supplies
/// the transport parser's verdict and maps the refusal onto
/// `BridgeError::Invalid` unchanged.
pub fn validate_sync_target(server_url: Option<&str>, enabled: bool) -> Result<(), BridgeError> {
    Ok(foundation::sync_dto::validate_sync_target(
        server_url,
        enabled,
        sync_target_usable(server_url),
    )?)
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
    let plan = foundation::sync_dto::plan_sync_settings_write(
        args,
        sync_target_usable(args.server_url.as_deref()),
    )?;
    let tx = conn.unchecked_transaction()?;
    // Always update server URL (passing `null` or empty string clears it),
    // stored trimmed exactly as the validator saw it (the write plan).
    Settings::set_sync_server_url(&tx, plan.server_url)?;
    // Only update API key if `Some(key)` was passed from the UI.
    // When `args.api_key` is `None` (the masked API field on the front-end was not modified),
    // preserve the existing key stored in the database.
    if let Some(key) = plan.api_key {
        Settings::set_sync_api_key(&tx, key)?;
    }
    Settings::set_sync_enabled(&tx, plan.enabled)?;
    tx.commit()?;
    Ok(())
}

// ── PostgreSQL sync settings & daemon commands ──────────────────

/// Business logic for `get_pg_sync_settings` (extracted for testing).
/// The DTO shape and its empty-row filtering live in
/// `foundation::sync_dto::pg_sync_settings_dto`.
pub fn run_get_pg_sync_settings(conn: &Connection) -> Result<PgSyncSettingsDto, BridgeError> {
    Ok(foundation::sync_dto::pg_sync_settings_dto(
        Settings::is_pg_sync_enabled(conn)?,
        Settings::get_pg_sync_host(conn)?,
        Settings::get_pg_sync_port(conn)?,
        Settings::get_pg_sync_dbname(conn)?,
        Settings::get_pg_sync_user(conn)?,
        Settings::get_pg_sync_password(conn)?.is_some_and(|s| !s.trim().is_empty()),
        Settings::get_pg_sync_require_tls(conn)?,
    ))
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
    let plan = foundation::sync_dto::plan_pg_sync_settings_write(args)?;
    let tx = conn.unchecked_transaction()?;
    Settings::set_pg_sync_enabled(&tx, plan.enabled)?;
    // `None` (or an empty string) clears the field, stored trimmed
    // exactly as the validator saw it (the write plan).
    Settings::set_pg_sync_host(&tx, plan.host)?;
    Settings::set_pg_sync_port(&tx, plan.port)?;
    Settings::set_pg_sync_dbname(&tx, plan.dbname)?;
    Settings::set_pg_sync_user(&tx, plan.user)?;
    // A password is a credential, not a target: it is written byte-for-byte,
    // because trimming it would silently change the secret.
    if let Some(password) = plan.password {
        Settings::set_pg_sync_password(&tx, password)?;
    }
    // Absent require_tls preserves the stored value: defaulting it to
    // false wrote an explicit 0 on any unrelated PG settings save and
    // silently stripped the TLS requirement.
    if let Some(require_tls) = plan.require_tls {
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
/// Explicitly supplied and persisted URLs always win. The debug-only
/// local fallback is intentionally added here rather than in the
/// frontend so the status indicator can recover even while
/// auto-provisioning is still writing the persisted settings row;
/// the resolution itself lives in
/// `foundation::sync_dto::resolve_sync_probe_url`. Every caller
/// still passes the flag in every profile; only the debug arm reads
/// it, because production must not probe an unexpected URL.
pub fn resolve_sync_probe_url(
    candidate: Option<String>,
    saved: Option<String>,
    allow_local_fallback: bool,
) -> Option<String> {
    #[cfg(debug_assertions)]
    let fallback = allow_local_fallback.then_some(LOCAL_DEV_SYNC_URL);
    #[cfg(not(debug_assertions))]
    let fallback = {
        let _ = allow_local_fallback;
        None
    };
    foundation::sync_dto::resolve_sync_probe_url(candidate, saved, fallback)
}

/// Reject a pull that lacks explicit destructive consent (H-2).
/// The gate lives in `foundation::sync_dto::validate_pull_consent`;
/// this door maps its refusal onto `BridgeError::Invalid` unchanged.
pub fn validate_pull_consent(args: &SyncPullArgs) -> Result<(), BridgeError> {
    Ok(foundation::sync_dto::validate_pull_consent(args)?)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Get sync settings resolved from a session token. ADR #7.
pub async fn get_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<SyncSettingsDto, BridgeError> {
    // SYNC_MANAGE like the update twin: the DTO names the sync infra
    // config (server URL, credential presence) even though the key
    // itself is reduced to a presence bool.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
    let server_url = Settings::get_sync_server_url(&db)?;
    let api_key = Settings::get_sync_api_key(&db)?;
    let enabled = Settings::is_sync_enabled(&db)?;
    let resolved = kasirmu_core::attestation::resolved_origin();
    Ok(foundation::sync_dto::sync_settings_dto(
        server_url,
        api_key,
        enabled,
        resolved.url,
        resolved.source.as_str().to_string(),
    ))
}

/// Update sync settings.
pub async fn update_sync_settings(
    ctx: &BridgeCtx<'_>,
    args: UpdateSyncSettingsArgs,
) -> Result<(), BridgeError> {
    let db = ctx.lock_global().await;
    update_sync_settings_data(&db, &args)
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
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
    update_sync_settings_data(&db, &args)
}

/// Get PG sync settings (scoped).
pub async fn get_pg_sync_settings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<PgSyncSettingsDto, BridgeError> {
    // SYNC_MANAGE like the update twin: PG host/database/user are infra
    // config even though the password is not in the DTO.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SYNC_MANAGE)
        .await?;
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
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
    let conn = open_store_conn(ctx, &session.store_id)?;
    let db = lock_store_db(&conn)?;
    update_pg_sync_settings_data(&db, &args)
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
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
        Settings::get_sync_server_url(&db)?.filter(|s| !s.trim().is_empty())
    }; // conn + db dropped here — std::sync::MutexGuard is not Send
    let unusable = matches!(&resolved, Some(u) if sync_target_usable(Some(u)) != Some(true));
    match resolved {
        Some(u) if !unusable => Ok(sync_client::request_token(
            u.trim(),
            sync_client::admin_key_from_env().as_deref(),
        )
        .await),
        _ => Ok(sync_client::TokenResult {
            ok: false,
            token: None,
            status: if unusable {
                "Configured sync server URL is not usable"
            } else {
                "No server URL configured"
            }
            .into(),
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
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
        let store = Store::new(&db);
        let config = usable_sync_config(SyncConfig::from_settings(&store)?);
        config.map_or((None, None), |c| (Some(c.server_url), c.api_key))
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
    let (resolved, api_key) = saved_probe_target(&*ctx.lock_global().await)?;
    Ok(probe_resolved_sync_url(resolved, api_key.as_deref()).await)
}

/// The saved probe target and key for either probe door. The key is
/// read alongside the URL so the credential verdict rides the same
/// answer: `/health` is public, so reachability alone would draw a
/// green pill over a refused credential.
fn saved_probe_target(db: &Connection) -> Result<(Option<String>, Option<String>), BridgeError> {
    let saved = Settings::get_sync_server_url(db)?;
    let api_key = Settings::get_sync_api_key(db)?;
    let allow_fallback = saved.as_deref().is_none_or(|value| value.trim().is_empty());
    Ok((resolve_sync_probe_url(None, saved, allow_fallback), api_key))
}

/// Probe the resolved sync URL, or answer without egress when there
/// is none — or when the stored spelling is one the enabled-target
/// validator would refuse (a disabled save stores any spelling while
/// preserving the key): the pre-session door must not present URL
/// basic-auth or the stored bearer to such a host, nor echo an
/// embedded password back through a transport error. One definition
/// for both probe doors; `auth: None` because no credential check
/// was made (`PingResult::auth`).
async fn probe_resolved_sync_url(
    resolved: Option<String>,
    api_key: Option<&str>,
) -> sync_client::PingResult {
    let status = match resolved {
        Some(u) if sync_target_usable(Some(&u)) == Some(true) => {
            return sync_client::probe_sync_connection(&u, api_key).await;
        }
        Some(_) => "Configured sync server URL is not usable",
        None => "No server URL configured",
    };
    sync_client::PingResult {
        ok: false,
        status: status.into(),
        latency_ms: None,
        auth: None,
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
    let conn = open_store_conn(ctx, &session.store_id)?;
    let (resolved, api_key) = saved_probe_target(&*lock_store_db(&conn)?)?;
    Ok(probe_resolved_sync_url(resolved, api_key.as_deref()).await)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Map a foundation sync-attempt outcome onto the core wire type.
fn sync_attempt_result(outcome: foundation::sync_dto::SyncAttemptOutcome) -> SyncAttemptResult {
    SyncAttemptResult {
        synced: outcome.synced,
        failed: outcome.failed,
        error: outcome.error,
        plan_required: outcome.plan_required,
    }
}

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
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
        let store = Store::new(&db);
        let Some(config) = usable_sync_config(SyncConfig::from_settings(&store)?) else {
            return Ok(sync_attempt_result(
                foundation::sync_dto::SyncAttemptOutcome::not_configured(),
            ));
        };
        config
    };

    let mut totals = foundation::sync_dto::SyncAttemptTotals::default();

    // O-H07: Drain pending offline queue in bounded batches rather than
    // uploading an unbounded backlog in a single HTTP request.
    loop {
        let pending_items = {
            let conn = open_store_conn(ctx, &session.store_id)?;
            let db = lock_store_db(&conn)?;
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
                let conn = open_store_conn(ctx, &session.store_id)?;
                let db = lock_store_db(&conn)?;
                foundation::sync_dto::terminal_credentials(
                    Settings::get_sync_terminal_id(&db)?,
                    Settings::get_sync_terminal_secret(&db)?,
                )
            };
            let fresh_key = sync_client::request_refresh_token(
                &config.server_url,
                foundation::sync_dto::terminal_credential_refs(client_credentials.as_ref()),
            )
            .await;
            if let Some(ref fresh_key) = fresh_key {
                {
                    let session = ctx.resolve_session(session_token)?;
                    let conn = open_store_conn(ctx, &session.store_id)?;
                    let db = lock_store_db(&conn)?;
                    sync_client::persist_refreshed_api_key(&db, fresh_key)?;
                }
                let retry_config = refreshed_sync_config(ctx, session_token)?;
                if let Some(cfg) = retry_config {
                    config = cfg.clone();
                    outcomes = sync_client::send_items_to_server(&cfg, &pending_items).await;
                }
            }
        }

        // Phase 3: Write outcomes back to DB (brief lock).
        let session = ctx.resolve_session(session_token)?;
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
        let store = Store::new(&db);
        let batch_result = match outcomes {
            Ok(outcomes) => sync_client::apply_sync_outcomes(&store, &pending_items, &outcomes)?,
            Err(sync_client::SyncHttpError::PlanRequired) => {
                return Ok(sync_attempt_result(totals.plan_required_outcome()));
            }
            Err(e) => {
                let undelivered = sync_client::undelivered_batch(&e);
                return Ok(sync_attempt_result(
                    totals.outcome(undelivered.error, false),
                ));
            }
        };

        totals.add_batch(batch_result.synced, batch_result.failed);

        if batch_result.plan_required || batch_result.error.is_some() {
            return Ok(sync_attempt_result(
                totals.outcome(batch_result.error, batch_result.plan_required),
            ));
        }

        if batch_count < kasirmu_core::offline::DEFAULT_MAX_OUTBOX_BATCH_ITEMS {
            break;
        }
    }

    Ok(sync_attempt_result(totals.outcome(None, false)))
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
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
        let store = Store::new(&db);
        usable_sync_config(SyncConfig::from_settings(&store)?)
    };

    let Some(config) = config_opt else {
        return Ok(PullResult {
            products_pulled: 0,
            tax_rates_pulled: 0,
            users_pulled: 0,
            error: Some("Sync is not configured or disabled".into()),
        });
    };

    // Phase 2: Async HTTP fetch (no DB lock held).
    let mut snapshot = sync_client::fetch_snapshot_from_server(&config).await;

    // ADR sync-auth-hardening P1: refresh token once on 401.
    if matches!(snapshot, Err(sync_client::SyncHttpError::AuthExpired)) {
        let client_credentials = {
            let session = ctx.resolve_session(session_token)?;
            let conn = open_store_conn(ctx, &session.store_id)?;
            let db = lock_store_db(&conn)?;
            foundation::sync_dto::terminal_credentials(
                Settings::get_sync_terminal_id(&db)?,
                Settings::get_sync_terminal_secret(&db)?,
            )
        };
        let fresh_key = sync_client::request_refresh_token(
            &config.server_url,
            foundation::sync_dto::terminal_credential_refs(client_credentials.as_ref()),
        )
        .await;
        if let Some(fresh_key) = fresh_key {
            {
                let session = ctx.resolve_session(session_token)?;
                let conn = open_store_conn(ctx, &session.store_id)?;
                let db = lock_store_db(&conn)?;
                sync_client::persist_refreshed_api_key(&db, &fresh_key)?;
            }
            let retry_config = refreshed_sync_config(ctx, session_token)?;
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
        let conn = open_store_conn(ctx, &session.store_id)?;
        let db = lock_store_db(&conn)?;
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
    let applied = apply_pull_snapshot(ctx, session_token, snapshot);

    // Phase 5: dispose of the pre-pull backup — deleted on success, retained
    // (one per database) on failure. Runs after the DB lock is released.
    dispose_pre_pull_backup(db_path, &store_db, &backup_path, applied.is_ok());
    applied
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

/// COR-31: a bounded client for the conflict list/resolve commands.
///
/// Both commands used a bare plain client, which has no
/// timeout at all. They are user-initiated UI calls, so an unbounded
/// hang pins the command forever and the spinner never clears. 10s
/// connect / 30s total matches the other bounded non-bulk JSON calls.
/// The builder also sets `no_proxy` and refuses redirects: the
/// requests carry the sync bearer token (and the resolve body), and
/// neither may be re-aimed by env proxy config or a 3xx answer.
/// O-M32: one shared client, reused across calls.
fn bounded_conflict_client() -> Option<reqwest::Client> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            finish_conflict_client_build(
                reqwest::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(std::time::Duration::from_secs(10))
                    .timeout(std::time::Duration::from_secs(30))
                    .build(),
            )
        })
        .clone()
}

/// The bounded client, or `None` when the builder itself fails (a
/// TLS backend that will not initialise). The old fallback was a
/// plain `Client::new()`: unbounded, proxy-honouring and
/// redirect-following, so the one path taken on a broken TLS stack
/// was the path that could hand the bearer token to a proxy or a
/// redirect target. Failing closed (`None`, surfaced as a command
/// error) keeps the conflict queue unreachable rather than unsafe.
/// Split out as a free function so the failure arm the production
/// builder never takes in tests is the arm the tests pin (the
/// `probe_resolved_sync_url` pattern).
fn finish_conflict_client_build<E: std::fmt::Display>(
    built: Result<reqwest::Client, E>,
) -> Option<reqwest::Client> {
    built
        .map_err(|e| {
            tracing::error!(
                error = %e,
                "could not build bounded HTTP client for sync conflicts; conflict commands are unavailable"
            );
        })
        .ok()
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
            let db_guard = lock_store_db(&conn_arc)?;
            let url = Settings::get_sync_server_url(&db_guard)?;
            let key = Settings::get_sync_api_key(&db_guard)?;
            (url, key)
        }
    };
    let url = url.filter(|u| sync_target_usable(Some(u)) == Some(true));
    let key = key.filter(|k| !k.trim().is_empty());
    Ok(foundation::sync_dto::normalize_sync_server_base(url).map(|url| (url, key)))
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

    let client = bounded_conflict_client()
        .ok_or_else(|| BridgeError::Internal("sync conflict HTTP client unavailable".into()))?;
    let mut request = client.get(foundation::sync_dto::sync_conflicts_url(&base));
    for pair in foundation::sync_dto::sync_conflict_query(&args) {
        request = request.query(&[pair]);
    }
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }

    let response = request
        .send()
        .await
        .map_err(|e| BridgeError::Internal(format!("conflict list request failed: {e}")))?;

    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| BridgeError::Internal(format!("conflict list read failed: {e}")))?;
    conflict_list_http_outcome(status, &text)?;
    foundation::sync_dto::decode_sync_conflict_list(&text)
        .map_err(|e| BridgeError::Internal(format!("conflict list decode failed: {e}")))
}

/// Check the conflict-list HTTP status before decoding.
///
/// `CONFLICT-LIST-STATUS`: the list used to decode the body without
/// looking at the status, so a `403 plan_required` surfaced as a
/// decode failure instead of the subscription copy. The
/// classification lives in `foundation::sync_dto::conflict_list_outcome`;
/// this door maps each arm onto the error it always produced.
pub fn conflict_list_http_outcome(
    status: reqwest::StatusCode,
    body: &str,
) -> Result<(), BridgeError> {
    use foundation::sync_dto::ConflictListOutcome as Outcome;
    match foundation::sync_dto::conflict_list_outcome(status.as_u16(), body) {
        Outcome::Proceed => Ok(()),
        Outcome::PlanRequired => Err(kasirmu_core::CoreError::SubscriptionUpgradeRequired(
            "cloud sync requires a paid plan".into(),
        )
        .into()),
        Outcome::Refused(_) => Err(BridgeError::Internal(format!(
            "the sync server refused the conflict list (HTTP {status})"
        ))),
    }
}

/// Map the sync server's answer to a conflict resolution to the
/// command's answer. `2xx` recorded; `404` unknown/foreign/already
/// closed (`Ok(false)`); anything else is a real failure
/// (`CONFLICT-RESOLVE-STATUS`). The classification lives in
/// `foundation::sync_dto::conflict_resolve_outcome`.
pub fn conflict_resolve_outcome(status: reqwest::StatusCode) -> Result<bool, BridgeError> {
    use foundation::sync_dto::ConflictResolveOutcome as Outcome;
    match foundation::sync_dto::conflict_resolve_outcome(status.as_u16()) {
        Outcome::Recorded => Ok(true),
        Outcome::NotOpen => Ok(false),
        Outcome::Refused(_) => Err(BridgeError::Internal(format!(
            "the sync server refused the conflict resolution (HTTP {status})"
        ))),
    }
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

    let client = bounded_conflict_client()
        .ok_or_else(|| BridgeError::Internal("sync conflict HTTP client unavailable".into()))?;
    let mut request = client
        .post(foundation::sync_dto::sync_conflict_resolve_url(
            &base, &args.id,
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

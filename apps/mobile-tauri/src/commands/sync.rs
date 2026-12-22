//! Cloud sync commands — configure and trigger sync from the UI.
//!
//! `sync_run_scoped` runs a sync cycle immediately (instead of waiting for the
//! background daemon's interval), and the settings commands let the user configure
//! the server URL and API key. What the front-end can invoke is the scoped set plus
//! `test_sync_connection`, which is registered without a session-token twin.
//!
//! The unscoped `sync_run` that used to sit beside it is retired: registered in
//! neither shell, called by no production code, and kept alive only by a test that
//! exercised the plan-gating policy through a door no real build can open. That case
//! now runs against `sync_run_scoped`, so the invariant is graded on the path the
//! tablet ships (named by T19's census on 2026-09-16, closed by T27 the same day).

use serde::{Deserialize, Serialize};
use tauri::{State, command};

use kasirmu_core::db::Store;
use kasirmu_core::permissions;
use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult, SyncConfig};
use rusqlite::Connection;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

/// Get the current sync configuration settings.
///
/// Wire keys are camelCase because this crosses Tauri IPC to the shared
/// settings page (`ui/src/api/offline.ts` `SyncSettingsDto` reads `serverUrl`
/// / `hasApiKey`), which is also what the bridge twin this command must agree
/// with serialises.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSettingsDto {
    /// Server Url.
    pub server_url: Option<String>,
    /// Has Api Key.
    pub has_api_key: bool,
    /// Enabled.
    pub enabled: bool,
    /// The origin the app actually resolves to (ADR #55): the environment override,
    /// an attested pin, or the canonical compiled origin. Diagnostics, not a setting.
    pub resolved_origin: String,
    /// Which tier supplied `resolved_origin` (`env-override`, `pinned`, `main`,
    /// `fallback`, `debug-local`) — so a silent fallback is visible rather than
    /// indistinguishable from misconfiguration.
    pub resolved_origin_source: String,
}

/// Update sync settings.
///
/// The effective wire keys are camelCase — `serverUrl` / `apiKey` / `enabled`
/// — because that is what the settings page sends (`ui/src/api/offline.ts`
/// `UpdateSyncSettingsArgs`, payload built in
/// `ui/src/features/settings/hooks/saveDiff.ts`) and what the bridge twin
/// `crates/kasirmu-bridge/src/sync.rs` already expects. Without `rename_all` this
/// struct silently ignored the UI's payload: both divergent fields are
/// `Option<String>`, so serde filled `None` instead of erroring and
/// `update_sync_settings_data`'s `unwrap_or("")` then WIPED the stored server
/// URL on tablet while the same save worked on desktop. The pair assertion in
/// `sync_tests.rs::update_sync_settings_wire_keys_match_bridge_twin` pins the
/// two structs against each other so casing drift reads red.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSyncSettingsArgs {
    /// Server Url.
    pub server_url: Option<String>,
    /// Api Key.
    pub api_key: Option<String>,
    /// Enabled.
    pub enabled: bool,
}

/// Persist sync settings (server URL, API key, enabled flag) atomically.
///
/// All three writes execute inside a single SQLite transaction so a
/// failure on any one rolls back the others — preventing the
/// partially-updated state the previous sequential-write version could
/// leave behind (e.g. a new API key persisted while the `enabled` flag
/// still held its old value).
///
/// Extracted as a free function so the atomicity contract can be tested
/// without a Tauri runtime
/// (see `update_sync_settings_data_rolls_back_on_partial_failure`).
pub fn update_sync_settings_data(
    conn: &Connection,
    args: &UpdateSyncSettingsArgs,
) -> Result<(), AppError> {
    // Desktop parity: enabling sync requires a usable absolute http(s) URL.
    // The rule lives in the bridge so the two shells cannot drift into answering
    // "can this install sync?" differently (a tablet save once wiped the URL on
    // desktop only — see the wire-keys pair test).
    kasirmu_bridge::sync::validate_sync_target(args.server_url.as_deref(), args.enabled)
        .map_err(|e| AppError::Invalid(e.to_string()))?;
    let tx = conn.unchecked_transaction()?;
    // Always update server URL (passing `null` or empty string clears it).
    let url = args.server_url.as_deref().unwrap_or("");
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

/// Test the cloud sync connection by pinging the configured server.
/// If `url` is provided from the front-end, it is used directly.
#[command]
pub async fn test_sync_connection(
    url: Option<String>,
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let (resolved, api_key) = match url.filter(|u| !u.is_empty()) {
        // An explicit front-end URL is a reachability test of a candidate,
        // not a report on this device's stored credential — so it carries no
        // key and no credential verdict.
        Some(u) => (Some(u), None),
        None => {
            let db = state.db.lock().await;
            let u = Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty());
            let k = Settings::get_sync_api_key(&db)?.filter(|k| !k.is_empty());
            (u, k)
        }
    };
    match resolved {
        Some(u) => Ok(sync_client::probe_sync_connection(&u, api_key.as_deref()).await),
        None => Ok(sync_client::PingResult {
            ok: false,
            status: "No server URL configured".into(),
            latency_ms: None,
            auth: None,
        }),
    }
}

/// Arguments for `sync_pull_scoped`.
#[derive(Debug, Deserialize)]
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
fn validate_pull_consent(args: &SyncPullArgs) -> Result<(), AppError> {
    if !args.confirm_destructive {
        return Err(AppError::Invalid(
            "confirm_destructive must be true to proceed with sync pull".into(),
        ));
    }
    Ok(())
}

/// Get sync settings resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn get_sync_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncSettingsDto, AppError> {
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let server_url = Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty());
    let api_key = Settings::get_sync_api_key(&db)?.filter(|k| !k.is_empty());
    let enabled = Settings::is_sync_enabled(&db)?;
    drop(db);
    let resolved = kasirmu_core::attestation::resolved_origin();
    Ok(SyncSettingsDto {
        server_url,
        has_api_key: api_key.is_some(),
        enabled,
        resolved_origin: resolved.url,
        resolved_origin_source: resolved.source.as_str().to_string(),
    })
}

/// Update sync settings resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn update_sync_settings_scoped(
    session_token: String,
    args: UpdateSyncSettingsArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    update_sync_settings_data(&db, &args)?;
    drop(db);
    Ok(())
}

/// Immediately run a sync cycle that pushes pending sales, credit, and resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn sync_run_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncAttemptResult, AppError> {
    // Phase 1: Read pending items and config from DB (brief lock).
    let (pending_items, config_opt) = {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
        let conn_arc = state.resolve_store(&session_token)?;
        let db_guard = conn_arc
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
        let db = &*db_guard;
        let store = Store::new(&db);
        let pending = store.list_pending_offline()?;
        let config = SyncConfig::from_settings(&store)?;
        (pending, config)
    };

    let config = match config_opt {
        Some(c) => c,
        None => {
            return Ok(SyncAttemptResult {
                synced: 0,
                failed: 0,
                error: Some("Sync is not configured or disabled".into()),
                plan_required: false,
            });
        }
    };

    if pending_items.is_empty() {
        return Ok(SyncAttemptResult {
            synced: 0,
            failed: 0,
            error: None,
            plan_required: false,
        });
    }

    // Phase 2: Async HTTP push (no DB lock held).
    let outcomes = sync_client::send_items_to_server(&config, &pending_items).await;

    // Phase 3: Write outcomes back to the SAME store database the pending
    // items were read from (brief lock, re-resolved after the HTTP await).
    //
    // This used to lock `state.db` — the global connection — so the marks
    // landed on a different file's `offline_queue` than the rows Phase 1
    // read: store items stayed `pending` forever while untouched global
    // rows were flipped, and the pending count kept reporting the stranded
    // store rows. Re-resolve the scope here rather than carrying
    // the Phase 1 guard across the `send_items_to_server` await — the
    // store manager's std::sync::Mutex guard is not Send, and the global
    // connection is the wrong file anyway.
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    match outcomes {
        Ok(outcomes) => Ok(sync_client::apply_sync_outcomes(
            &store,
            &pending_items,
            &outcomes,
        )?),
        // A batch the server never saw is retried, not condemned: `failed` is
        // terminal for a push item, and nothing writes `status = 'pending'`
        // again. The helper also carries the plan-gate arm (a free tenant is
        // gated, not broken). See `sync_client::undelivered_batch`.
        Err(e) => Ok(sync_client::undelivered_batch(&e)),
    }
}

/// Request a new JWT API token from the cloud server's resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn request_sync_token_scoped(
    session_token: String,
    url: Option<String>,
    state: State<'_, AppState>,
) -> Result<sync_client::TokenResult, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let resolved = match url.filter(|u| !u.is_empty()) {
        Some(u) => Some(u),
        None => {
            let conn_arc = state
                .db_manager
                .open_store(&session.store_id)
                .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
            let db_guard = conn_arc
                .lock()
                .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
            let db = &*db_guard;
            Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty())
        }
    };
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

/// Read the caller's own sync plan from the server (ADR sync-plan-gating) resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn get_sync_plan_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::TenantPlanResult, AppError> {
    // Resolve URL + API key first (brief DB lock), then drop the lock
    // before the async HTTP call.
    let (url, api_key) = {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
        let conn_arc = state.resolve_store(&session_token)?;
        let db_guard = conn_arc
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
        let db = &*db_guard;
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

/// Session-scoped variant of `test_sync_connection`.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn test_sync_connection_scoped(
    session_token: String,
    url: Option<String>,
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let (resolved, api_key) = match url.filter(|u| !u.is_empty()) {
        // See `test_sync_connection`: an explicit candidate URL carries no
        // credential verdict.
        Some(u) => (Some(u), None),
        None => {
            let conn_arc = state
                .db_manager
                .open_store(&session.store_id)
                .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
            let db_guard = conn_arc
                .lock()
                .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
            let db = &*db_guard;
            let u = Settings::get_sync_server_url(&db)?.filter(|s| !s.is_empty());
            let k = Settings::get_sync_api_key(&db)?.filter(|k| !k.is_empty());
            (u, k)
        }
    };
    match resolved {
        Some(u) => Ok(sync_client::probe_sync_connection(&u, api_key.as_deref()).await),
        None => Ok(sync_client::PingResult {
            ok: false,
            status: "No server URL configured".into(),
            latency_ms: None,
            auth: None,
        }),
    }
}

/// Pull a server snapshot and overwrite the local cache for products, resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn sync_pull_scoped(
    session_token: String,
    args: SyncPullArgs,
    state: State<'_, AppState>,
) -> Result<PullResult, AppError> {
    validate_pull_consent(&args)?;
    // Phase 1: Read config from DB (brief lock).
    let config_opt = {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
        let conn_arc = state.resolve_store(&session_token)?;
        let db_guard = conn_arc
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
        let db = &*db_guard;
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
    let snapshot = sync_client::fetch_snapshot_from_server(&config).await;

    // Phase 3: Apply snapshot to DB (brief lock).
    //
    // The STORE db, not the global `state.db`: Phase 1 read this command's
    // config from the store, `sync_run_scoped` above writes its push outcomes
    // to the store, and the scoped catalog the pull feeds (`list_products_scoped`
    // / `create_product_scoped`) reads and writes the store. Applying to the
    // global connection landed a pulled catalog in a file no scoped reader
    // opens — the pull reported success while the product list never changed.
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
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

// ── Sync conflict review (scoped) ────────────────────────────────────────
//
// Thin, read-mostly client for the cloud conflict endpoints. Conflicts are
// recorded server-side (table `sync_conflicts`), so the tablet has no local
// copy to read — these commands exist only so the UI never holds a server URL
// or an API key of its own. Ported from the desktop shell's `sync.rs` after
// `028056eaae` (feat(sync-ui)) landed the conflict review screen with the
// commands registered on desktop only, leaving tablet parity red
// (`verify-ipc-parity.py` exit 1, 2026-09-13). Both commands gate on
// `permissions::SYNC_MANAGE` — the read because the queue is a management
// surface, the resolve because it decides which version of the data is true.
//
// Money is never merged here and never summed: a conflict is surfaced for a
// manager to decide, and this layer only transports that decision.

/// Filters accepted by [`list_sync_conflicts_scoped`].
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct ListSyncConflictsArgs {
    /// `open` | `resolved` | `dismissed`; omitted means every status.
    pub status: Option<String>,
    /// `high` | `medium` | `low`; omitted means every severity.
    pub severity: Option<String>,
}

/// Arguments for [`resolve_sync_conflict_scoped`].
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ResolveSyncConflictArgs {
    /// Row to resolve.
    pub id: String,
    /// The chosen side or a custom merge, stored verbatim on the row.
    pub resolution: String,
}

/// One flagged divergence, as returned by the cloud.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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

/// The configured sync server URL and API key, read from the scoped store.
///
/// Returns `None` when no server is configured — an unconfigured terminal has
/// no cloud to ask, so callers treat that as "no conflicts" rather than an
/// error, exactly as a disconnected terminal does today. Unlike the desktop
/// original (which reads the global connection), this reads the scoped
/// connection so the tenant whose session opened the command is the tenant
/// whose cloud is asked.
/// COR-31: a bounded client for the conflict list/resolve commands.
///
/// Both commands used a bare `reqwest::Client::new()`, which has no timeout
/// at all. They are user-initiated UI calls — the operator taps the conflict
/// queue, then resolves a row — so an unbounded hang pins the command
/// forever and the spinner never clears. 10s connect / 30s total matches the
/// convention for the other bounded non-bulk JSON calls (`sync_client`,
/// `whatsapp`, the payment drivers).
///
/// O-M32: Reuses a single shared client across calls to avoid re-initializing
/// TLS contexts and connection pools on every invocation.
fn bounded_conflict_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_else(|e| {
                    tracing::error!(
                        error = %e,
                        "could not build bounded HTTP client for sync conflicts; falling back to an unbounded client"
                    );
                    reqwest::Client::new()
                })
        })
        .clone()
}

async fn sync_server_credentials(
    state: &State<'_, AppState>,
    session_token: &str,
) -> Result<Option<(String, Option<String>)>, AppError> {
    // Scoped read: the tenant session's own store conn, so a tablet operator
    // never reaches another tenant's cloud even if the global db is dirty.
    let (_session, conn_arc) = state.resolve_scope(session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let url = Settings::get_sync_server_url(db)?;
    let key = Settings::get_sync_api_key(db)?;
    drop(db_guard);

    let url = url.unwrap_or_default().trim_end_matches('/').to_string();
    if url.is_empty() {
        Ok(None)
    } else {
        Ok(Some((url, key)))
    }
}

/// List conflicts flagged for manager review (scoped).
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn list_sync_conflicts_scoped(
    session_token: String,
    state: State<'_, AppState>,
    args: ListSyncConflictsArgs,
) -> Result<Vec<SyncConflictDto>, AppError> {
    // The conflict queue is a management surface: it carries both sides of a
    // divergence the store has not yet accepted, so the read is gated like
    // the resolve beside it. `028056eaae` shipped the desktop pair without
    // this gate and the registration-gate ratchet caught it on both shells;
    // the tablet port lands gated from the start.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;

    let Some((base, key)) = sync_server_credentials(&state, &session_token).await? else {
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
        .map_err(|e| AppError::Internal(format!("conflict list request failed: {e}")))?;

    #[derive(serde::Deserialize)]
    struct Body {
        conflicts: Vec<SyncConflictDto>,
    }

    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| AppError::Internal(format!("conflict list read failed: {e}")))?;
    conflict_list_http_outcome(status, &text)?;
    let body: Body = serde_json::from_str(&text)
        .map_err(|e| AppError::Internal(format!("conflict list decode failed: {e}")))?;
    Ok(body.conflicts)
}

/// Check the conflict-list HTTP status before decoding.
///
/// `CONFLICT-LIST-STATUS`: the list used to call `response.json()`
/// unconditionally, so a `403 plan_required` from the sync plan middleware
/// surfaced as "conflict list decode failed" — an untyped internal error the
/// screen renders with its generic copy instead of the subscription copy.
/// 2xx proceeds to decode; a plan gate is the typed subscription error; every
/// other refusal names the HTTP status.
fn conflict_list_http_outcome(status: reqwest::StatusCode, body: &str) -> Result<(), AppError> {
    if status.is_success() {
        return Ok(());
    }
    if status == reqwest::StatusCode::FORBIDDEN && body.contains("plan_required") {
        return Err(kasirmu_core::CoreError::SubscriptionUpgradeRequired(
            "cloud sync requires a paid plan".into(),
        )
        .into());
    }
    Err(AppError::Internal(format!(
        "the sync server refused the conflict list (HTTP {status})"
    )))
}

/// Map the sync server's answer to a conflict resolution to the command's
/// answer.
///
/// Three outcomes are genuinely different and the review screen shows a
/// different message for each, so they must not collapse into one:
///
/// * `2xx` — the decision was recorded; `Ok(true)`.
/// * `404` — the row is unknown, belongs to another tenant, or was already
///   closed. That is "someone else got there first", so `Ok(false)` and the
///   screen says exactly that.
/// * anything else — a plan gate (`403 plan_required` from the sync server's
///   plan middleware), a rejected sync key, or a server fault. Returning
///   `Ok(false)` here made the screen report "already resolved elsewhere"
///   for a conflict nothing had resolved, so the operator walked away from a
///   still-open divergence. `CONFLICT-RESOLVE-STATUS`.
fn conflict_resolve_outcome(status: reqwest::StatusCode) -> Result<bool, AppError> {
    if status.is_success() {
        return Ok(true);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    Err(AppError::Internal(format!(
        "the sync server refused the conflict resolution (HTTP {status})"
    )))
}
/// Record a manager's decision on a conflict (scoped).
///
/// Returns `false` when the row was not open — it may already have been
/// resolved on another terminal. The UI must treat that as "someone else got
/// there first", not as a failure to retry blindly.
///
/// Every other refusal is an `Err`: a plan gate, a rejected sync key, or a
/// server fault never means the conflict was handled.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
pub async fn resolve_sync_conflict_scoped(
    session_token: String,
    state: State<'_, AppState>,
    args: ResolveSyncConflictArgs,
) -> Result<bool, AppError> {
    // Resolving a conflict is an administrative act: it decides which version
    // of the store's data is true.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;

    let Some((base, key)) = sync_server_credentials(&state, &session_token).await? else {
        return Ok(false);
    };

    let mut request = bounded_conflict_client()
        .post(format!("{base}/api/sync/conflicts/{}/resolve", args.id))
        .json(&serde_json::json!({ "resolution": args.resolution }));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }

    let response = request
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("conflict resolve request failed: {e}")))?;

    // 404 means the row is unknown, belongs to another tenant, or was already
    // closed — all of which are "nothing to resolve", not errors. Every other
    // non-2xx is a real failure and must surface as one.
    conflict_resolve_outcome(response.status())
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

//! IPC doors for outbound webhook endpoints (ADR-89 D9).
//!
//! Desktop-only, IPC-only: a tablet is not a server and a script
//! holding an API key must not register a receiver for a store's
//! money events. Logic (DTOs, cap arithmetic, destination
//! revalidation, audit rows) lives in
//! `kasirmu_local_api::webhook_doors`; these wrappers only gate:
//! `settings:read` to list, `settings:edit` for everything else,
//! plus the branch-scope check. Store-addressed doors resolve the
//! target (empty = primary) and require it to exist, permission
//! before existence. Id-addressed doors fetch the endpoint, then
//! authorize its BOUND store; unknown id and another branch's id
//! both answer the same `Invalid` not-found shape — stricter than
//! the API-key doors, because an endpoint id must not be an
//! existence oracle across branches.
//!
//! Ping is a real delivery through the engine; the delivery log
//! (`settings:read`) and dead-letter requeue (`settings:edit`)
//! complete the D8 surface. Delete cancels pending deliveries in
//! the bound store before its best-effort audit, so an audit
//! failure can neither block the delete nor leave a queued send
//! behind. Ping and the daemon drain on dedicated connections —
//! the shell's `state.db` lock is never held across a network send.
//!
//! Tier cap: create/enable load entitlements on the global DB via
//! `build_entitlements(..., debug_upgrade = true)` — the desktop
//! caps-DTO policy, so the door and the caps projection can never
//! disagree about the tier — and pass the fail-closed cap
//! (`Some(0)` below Pro / unreadable) into the service. Disable,
//! delete, rotate, update, list and ping are never tier-gated.
//!
//! Audit asymmetry, mirroring the key doors: create and update
//! fail closed (bound store preflighted before mutating; an audit
//! failure deletes the created endpoint / restores the prior row),
//! enable fails closed with a revert to parked when it
//! transitioned (a failed compensating delete/revert is reported
//! as such, never claimed done), and disable/delete/rotate/ping
//! audit best-effort
//! and are never blocked by an audit failure.

use std::sync::Arc;

use rusqlite::Connection;
use tokio::sync::Mutex;

use crate::commands::authz::require_permission_for_session;
use crate::commands::local_api::authorize_store_target;
use crate::error::AppError;
use crate::local_api;
use crate::local_api::webhook_doors;
use crate::local_api::webhook_doors::{
    CreatedWebhookDto, WebhookDeliveryDto, WebhookDoorError, WebhookEndpointDto, WebhookPingDto,
};
use crate::local_api::webhooks::delivery::DrainConfig;
use crate::local_api::webhooks::sender::{ReqwestSender, SystemResolver};
use crate::state::AppState;
use kasirmu_core::permissions;

fn door_err(e: WebhookDoorError) -> AppError {
    match e {
        WebhookDoorError::Invalid(m) => AppError::Invalid(m),
        WebhookDoorError::Internal(m) => AppError::Internal(m),
    }
}

fn not_found() -> AppError {
    AppError::Invalid(webhook_doors::NOT_FOUND.to_string())
}

/// Authorize `permission` against the resolved target store and
/// require it to be a registered store. Permission refusal
/// precedes the existence answer.
async fn resolve_webhook_store(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    store_id: &str,
    permission: &str,
) -> Result<String, AppError> {
    let target = authorize_store_target(state, session, store_id, permission, true).await?;
    let db = state.db.lock().await;
    if local_api::store_exists(&db, &target) {
        Ok(target)
    } else {
        Err(AppError::Invalid(format!("unknown store: {target}")))
    }
}

/// Fetch an endpoint by id and authorize its bound store under
/// `settings:edit`. Unknown id and a bound store outside the
/// caller's branches are the same not-found `Invalid`.
async fn authorize_endpoint(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    id: &str,
) -> Result<WebhookEndpointDto, AppError> {
    let endpoint = webhook_doors::get_webhook(&*state.db.lock().await, id).map_err(door_err)?;
    let Some(endpoint) = endpoint else {
        return Err(not_found());
    };
    authorize_store_target(
        state,
        session,
        &endpoint.store_id,
        permissions::SETTINGS_EDIT,
        false,
    )
    .await
    .map_err(|e| match e {
        // Only a branch refusal is masked as not-found; an internal
        // authorization failure must surface as itself.
        AppError::PermissionDenied(_) => not_found(),
        other => other,
    })?;
    Ok(endpoint)
}

/// The desktop's own listener ports, refused as loopback webhook
/// destinations: the configured loopback + LAN ports plus each
/// running handle's bound port when it diverged (port 0 / restart
/// race).
async fn own_ports(state: &AppState) -> Vec<u16> {
    let mut ports = {
        let db = state.db.lock().await;
        vec![
            local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT),
            local_api::lan::read_lan_settings(&db)
                .map(|s| s.port)
                .unwrap_or(local_api::DEFAULT_LAN_PORT),
        ]
    };
    if let Some(handle) = state.local_api.lock().await.as_ref()
        && !ports.contains(&handle.port)
    {
        ports.push(handle.port);
    }
    if let Some(handle) = state.local_api_lan.lock().await.as_ref()
        && !ports.contains(&handle.port)
    {
        ports.push(handle.port);
    }
    ports
}

/// Entitlements on the global DB with the desktop caps policy
/// (`debug_upgrade = true`), shared by the drain and the cap.
async fn caps_entitlements(state: &AppState) -> kasirmu_core::entitlements::Entitlements {
    let db = state.db.lock().await;
    kasirmu_core::entitlements::build_entitlements(
        &kasirmu_core::db::Store::new(&db),
        kasirmu_core::availability::UsageCounts::default(),
        true,
    )
}

/// Drain knobs for ping/daemon: own ports plus the licence pause verdict (D9).
async fn drain_config(state: &AppState) -> DrainConfig {
    webhook_doors::drain_config(
        own_ports(state).await,
        &caps_entitlements(state).await.state,
    )
}

/// The fail-closed active-endpoint cap (desktop caps policy).
async fn webhook_cap(state: &AppState) -> Option<i64> {
    caps_entitlements(state).await.max_webhook_endpoints()
}

/// Open the bound store's DB for audit (preflight / best-effort).
fn open_audit_store(state: &AppState, store_id: &str) -> Result<Arc<Mutex<Connection>>, AppError> {
    local_api::open_api_store_connection(&state.db_manager, store_id)
        .map(|(conn, _path)| conn)
        .map_err(AppError::Internal)
}

async fn audit_on(
    conn: &Arc<Mutex<Connection>>,
    actor: &str,
    action: &str,
    endpoint: &WebhookEndpointDto,
) -> Result<(), String> {
    let conn = conn.lock().await;
    webhook_doors::write_webhook_audit(&conn, actor, action, endpoint)
}

/// Best-effort audit into the bound store (disable/delete/rotate/
/// ping): failure is logged, the act stands.
async fn audit_best_effort(
    state: &AppState,
    actor: &str,
    action: &str,
    endpoint: &WebhookEndpointDto,
) {
    let result = match open_audit_store(state, &endpoint.store_id) {
        Ok(conn) => audit_on(&conn, actor, action, endpoint).await,
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = result {
        tracing::error!(error = %e, action, "webhook audit row failed; act stands");
    }
}

/// Door body of `local_api_create_webhook_scoped`.
#[allow(clippy::too_many_arguments)]
async fn create_webhook_door(
    state: &AppState,
    token: &str,
    store_id: &str,
    name: &str,
    url: &str,
    destination_class: &str,
    event_types: Vec<String>,
) -> Result<CreatedWebhookDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let target =
        resolve_webhook_store(state, &session, store_id, permissions::SETTINGS_EDIT).await?;
    // Preflight the audit home before registering (fail-closed).
    let store_conn = open_audit_store(state, &target)?;
    let cap = webhook_cap(state).await;
    let ports = own_ports(state).await;
    let created = {
        let db = state.db.lock().await;
        webhook_doors::create_webhook(
            &db,
            &target,
            name,
            url,
            destination_class,
            event_types,
            &session.user_id,
            &ports,
            cap,
            chrono::Utc::now(),
        )
        .map_err(door_err)?
    };
    if let Err(e) = audit_on(
        &store_conn,
        &session.user_id,
        webhook_doors::ACTION_WEBHOOK_CREATE,
        &created.endpoint,
    )
    .await
    {
        let db = state.db.lock().await;
        let msg = match webhook_doors::delete_webhook(&db, &target, &created.endpoint.id) {
            Ok(true) => format!("webhook creation audit failed; endpoint deleted: {e}"),
            Ok(false) => format!("webhook creation audit failed ({e}); endpoint already gone"),
            Err(d) => format!("webhook creation audit failed ({e}) and delete failed: {d}"),
        };
        return Err(AppError::Internal(msg));
    }
    Ok(created)
}

/// Door body of `local_api_list_webhooks_scoped`.
async fn list_webhooks_door(
    state: &AppState,
    token: &str,
    store_id: &str,
) -> Result<Vec<WebhookEndpointDto>, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_READ).await?;
    let target =
        resolve_webhook_store(state, &session, store_id, permissions::SETTINGS_READ).await?;
    let db = state.db.lock().await;
    webhook_doors::list_webhooks(&db, &target).map_err(door_err)
}

/// Door body of `local_api_update_webhook_scoped`. Audit
/// fail-closed: the prior row is snapshotted before mutating and
/// restored if the audit write fails.
#[allow(clippy::too_many_arguments)]
async fn update_webhook_door(
    state: &AppState,
    token: &str,
    id: &str,
    name: &str,
    url: &str,
    destination_class: &str,
    event_types: Vec<String>,
) -> Result<WebhookEndpointDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let prior = authorize_endpoint(state, &session, id).await?;
    let store_conn = open_audit_store(state, &prior.store_id)?;
    let ports = own_ports(state).await;
    let updated = {
        let db = state.db.lock().await;
        webhook_doors::update_webhook(
            &db,
            &prior.store_id,
            id,
            name,
            url,
            destination_class,
            event_types,
            &ports,
            chrono::Utc::now(),
        )
        .map_err(door_err)?
    };
    if let Err(e) = audit_on(
        &store_conn,
        &session.user_id,
        webhook_doors::ACTION_WEBHOOK_UPDATE,
        &updated,
    )
    .await
    {
        let db = state.db.lock().await;
        let restore = webhook_doors::update_webhook(
            &db,
            &prior.store_id,
            id,
            &prior.name,
            &prior.url,
            &prior.destination_class,
            prior.event_types.clone(),
            &ports,
            chrono::Utc::now(),
        );
        return Err(AppError::Internal(match restore {
            Ok(_) => format!("webhook update audit failed; prior endpoint restored: {e}"),
            Err(r) => format!("webhook update audit failed ({e}) and restore failed: {r}"),
        }));
    }
    Ok(updated)
}

/// Door body of `local_api_set_webhook_active_scoped`. Enable
/// consults the tier cap and fails closed on audit (reverting a
/// transition to parked); disable never consults the cap and its
/// audit is best-effort.
async fn set_webhook_active_door(
    state: &AppState,
    token: &str,
    id: &str,
    active: bool,
    pause_reason: Option<String>,
) -> Result<WebhookEndpointDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let prior = authorize_endpoint(state, &session, id).await?;
    if !active {
        let updated = {
            let db = state.db.lock().await;
            webhook_doors::set_webhook_active(
                &db,
                &prior.store_id,
                id,
                false,
                pause_reason.as_deref(),
                None,
                chrono::Utc::now(),
            )
            .map_err(door_err)?
        };
        audit_best_effort(
            state,
            &session.user_id,
            webhook_doors::ACTION_WEBHOOK_DISABLE,
            &updated,
        )
        .await;
        return Ok(updated);
    }
    let store_conn = open_audit_store(state, &prior.store_id)?;
    let cap = webhook_cap(state).await;
    let updated = {
        let db = state.db.lock().await;
        webhook_doors::set_webhook_active(
            &db,
            &prior.store_id,
            id,
            true,
            None,
            cap,
            chrono::Utc::now(),
        )
        .map_err(door_err)?
    };
    if let Err(e) = audit_on(
        &store_conn,
        &session.user_id,
        webhook_doors::ACTION_WEBHOOK_ENABLE,
        &updated,
    )
    .await
    {
        let mut revert = None;
        if !prior.active {
            let db = state.db.lock().await;
            revert = Some(webhook_doors::set_webhook_active(
                &db,
                &prior.store_id,
                id,
                false,
                prior.pause_reason.as_deref(),
                None,
                chrono::Utc::now(),
            ));
        }
        return Err(AppError::Internal(match revert {
            Some(Err(r)) => format!("webhook enable audit failed ({e}) and revert failed: {r}"),
            _ => format!("webhook enable audit failed; endpoint left as it was: {e}"),
        }));
    }
    Ok(updated)
}

/// Door body of `local_api_rotate_webhook_secret_scoped`.
/// Best-effort audit: the shown-once secret is never withheld
/// because an audit row failed.
async fn rotate_webhook_secret_door(
    state: &AppState,
    token: &str,
    id: &str,
) -> Result<CreatedWebhookDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let prior = authorize_endpoint(state, &session, id).await?;
    let rotated = {
        let db = state.db.lock().await;
        webhook_doors::rotate_webhook_secret(&db, &prior.store_id, id, chrono::Utc::now())
            .map_err(door_err)?
    };
    audit_best_effort(
        state,
        &session.user_id,
        webhook_doors::ACTION_WEBHOOK_ROTATE,
        &rotated.endpoint,
    )
    .await;
    Ok(rotated)
}

/// Door body of `local_api_delete_webhook_scoped`. Ordering:
/// registry delete first (a failed delete cancels nothing), then
/// cancel pending deliveries in the bound store, then the
/// best-effort audit — neither cancel nor audit failure blocks
/// the delete (D8), and the drain sweep cancels any row a failed
/// cancel left behind.
async fn delete_webhook_door(state: &AppState, token: &str, id: &str) -> Result<bool, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let prior = authorize_endpoint(state, &session, id).await?;
    let deleted = {
        let db = state.db.lock().await;
        webhook_doors::delete_webhook(&db, &prior.store_id, id).map_err(door_err)?
    };
    if deleted {
        webhook_doors::cancel_deliveries_best_effort(
            &state.db_manager,
            &prior.store_id,
            id,
            chrono::Utc::now(),
        );
        audit_best_effort(
            state,
            &session.user_id,
            webhook_doors::ACTION_WEBHOOK_DELETE,
            &prior,
        )
        .await;
    }
    Ok(deleted)
}

/// Door body of `local_api_ping_webhook_scoped`: a real `ping`
/// delivery through the engine on dedicated connections (the
/// shell DB lock is never held across the send), audited
/// best-effort host-only. Permission and branch refusal precede
/// any existence answer, as on every id-addressed door.
async fn ping_webhook_door(
    state: &AppState,
    token: &str,
    id: &str,
) -> Result<WebhookPingDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let prior = authorize_endpoint(state, &session, id).await?;
    let cfg = drain_config(state).await;
    let global = local_api::open_global_connection(&state.db_path).map_err(AppError::Internal)?;
    let (store_conn, _path) = local_api::open_store_connection(&state.db_manager, &prior.store_id)
        .map_err(AppError::Internal)?;
    let sender = Arc::new(ReqwestSender::new(SystemResolver));
    let ping = webhook_doors::ping_webhook_on_thread(
        global,
        store_conn,
        prior.store_id.clone(),
        id.to_string(),
        sender,
        cfg,
        chrono::Utc::now(),
    )
    .await
    .map_err(door_err)?;
    audit_best_effort(
        state,
        &session.user_id,
        webhook_doors::ACTION_WEBHOOK_PING,
        &prior,
    )
    .await;
    Ok(ping)
}

/// Door body of `local_api_list_webhook_deliveries_scoped`.
async fn list_webhook_deliveries_door(
    state: &AppState,
    token: &str,
    store_id: &str,
    endpoint_id: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<WebhookDeliveryDto>, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_READ).await?;
    let target =
        resolve_webhook_store(state, &session, store_id, permissions::SETTINGS_READ).await?;
    let (store_conn, _path) =
        local_api::open_store_connection(&state.db_manager, &target).map_err(AppError::Internal)?;
    let endpoint_id = endpoint_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    // Authorize by the endpoint's BOUND store, not just the DB
    // holding the row: a row naming another store's endpoint hides
    // (an orphaned row stays -- delete retains dead letters for
    // the log). Fetch the max first so foreign rows cannot crowd
    // own rows out of the caller's limit, then truncate to it.
    let rows = webhook_doors::list_webhook_deliveries(&store_conn, endpoint_id, Some(200))
        .map_err(door_err)?;
    let (db, mut log) = (state.db.lock().await, Vec::new());
    for row in rows {
        let bound = webhook_doors::get_webhook(&db, &row.endpoint_id).map_err(door_err)?;
        if bound.is_none_or(|e| e.store_id == target) {
            log.push(row);
        }
    }
    log.truncate(limit.unwrap_or(50).clamp(1, 200) as usize);
    Ok(log)
}

/// Door body of `local_api_requeue_webhook_delivery_scoped`.
/// Only stores inside the caller's branches enter the scan set,
/// so another branch's delivery answers the same not-found shape
/// as an unknown id. Only `dead_letter` rows requeue; the act
/// audits best-effort host-only into the bound store.
async fn requeue_webhook_delivery_door(
    state: &AppState,
    token: &str,
    delivery_id: &str,
) -> Result<WebhookDeliveryDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let store_ids = {
        let db = state.db.lock().await;
        webhook_doors::registered_store_ids(&db).map_err(door_err)?
    };
    let (mut stores, mut unavailable) = (Vec::new(), 0usize);
    for store_id in &store_ids {
        match authorize_store_target(state, &session, store_id, permissions::SETTINGS_EDIT, false)
            .await
        {
            Ok(_) => {}
            // Another branch's store is outside the scan set; an
            // internal authorization failure is not a branch refusal.
            Err(AppError::PermissionDenied(_)) => continue,
            Err(e) => return Err(e),
        }
        match local_api::open_store_connection(&state.db_manager, store_id) {
            Ok((conn, _path)) => stores.push((store_id.clone(), conn)),
            Err(e) => {
                unavailable += 1;
                tracing::warn!(error = %e, store_id, "webhook requeue: store db unavailable")
            }
        }
    }
    // Authorize by the endpoint's BOUND store, not just the store DB
    // holding the row: a row naming another store's (or a deleted)
    // endpoint refuses pre-mutation in the not-found shape.
    let (mut endpoint, mut found) = (None, None);
    for (store_id, conn) in &stores {
        if let Some(d) = webhook_doors::get_webhook_delivery(conn, delivery_id).map_err(door_err)? {
            found = Some((store_id.clone(), d.endpoint_id));
            break;
        }
    }
    if let Some((store_id, endpoint_id)) = found {
        let db = state.db.lock().await;
        endpoint = webhook_doors::get_webhook(&db, &endpoint_id).map_err(door_err)?;
        if endpoint.as_ref().is_none_or(|e| e.store_id != store_id) {
            return Err(AppError::Invalid(webhook_doors::DELIVERY_NOT_FOUND.into()));
        }
    }
    let (_store_id, requeued, store_conn) = match webhook_doors::requeue_delivery_across_stores(
        stores,
        delivery_id,
        chrono::Utc::now(),
    )
    .map_err(door_err)
    {
        // An empty scan cannot claim not-found while a store it was
        // entitled to search could not be opened: the delivery may
        // sit in exactly that store.
        Err(AppError::Invalid(m)) if m == webhook_doors::DELIVERY_NOT_FOUND && unavailable > 0 => {
            return Err(AppError::Internal(format!(
                "webhook delivery lookup incomplete: {unavailable} store database(s) unavailable"
            )));
        }
        other => other?,
    };
    if let Some(endpoint) = endpoint
        && let Err(e) = webhook_doors::write_webhook_requeue_audit(
            &store_conn,
            &session.user_id,
            &endpoint,
            &requeued,
        )
    {
        tracing::error!(error = %e, delivery_id, "webhook requeue audit failed; act stands");
    }
    Ok(requeued)
}

/// Register a webhook endpoint bound to one store (ADR-89 D9).
/// Active on creation, under the tier cap (Pro 5 / Premium+
/// 20 active per store; below Pro refuses). The signing secret
/// is returned exactly once — lists never carry it.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn local_api_create_webhook_scoped(
    session_token: String,
    store_id: String,
    name: String,
    url: String,
    destination_class: String,
    event_types: Vec<String>,
    state: tauri::State<'_, AppState>,
) -> Result<CreatedWebhookDto, AppError> {
    // Visible gate in the wrapper (registration sweep reads it);
    // the door re-gates.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    create_webhook_door(
        &state,
        &session_token,
        &store_id,
        &name,
        &url,
        &destination_class,
        event_types,
    )
    .await
}

/// List webhook endpoints bound to one store (metadata/host only).
#[tauri::command]
#[specta::specta]
pub async fn local_api_list_webhooks_scoped(
    session_token: String,
    store_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<WebhookEndpointDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    list_webhooks_door(&state, &session_token, &store_id).await
}

/// Edit a webhook endpoint; destination revalidated, active flag
/// and secret untouched.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn local_api_update_webhook_scoped(
    session_token: String,
    endpoint_id: String,
    name: String,
    url: String,
    destination_class: String,
    event_types: Vec<String>,
    state: tauri::State<'_, AppState>,
) -> Result<WebhookEndpointDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    update_webhook_door(
        &state,
        &session_token,
        &endpoint_id,
        &name,
        &url,
        &destination_class,
        event_types,
    )
    .await
}

/// Enable or disable a webhook endpoint. Enabling consults the
/// tier cap; disabling parks it with an optional reason.
#[tauri::command]
#[specta::specta]
pub async fn local_api_set_webhook_active_scoped(
    session_token: String,
    endpoint_id: String,
    active: bool,
    pause_reason: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<WebhookEndpointDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    set_webhook_active_door(&state, &session_token, &endpoint_id, active, pause_reason).await
}

/// Rotate an endpoint's signing secret; shown exactly once, the
/// old secret verifies nothing from this moment.
#[tauri::command]
#[specta::specta]
pub async fn local_api_rotate_webhook_secret_scoped(
    session_token: String,
    endpoint_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<CreatedWebhookDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    rotate_webhook_secret_door(&state, &session_token, &endpoint_id).await
}

/// Delete a webhook endpoint; unknown/other-branch ids answer
/// the not-found shape rather than `false`.
#[tauri::command]
#[specta::specta]
pub async fn local_api_delete_webhook_scoped(
    session_token: String,
    endpoint_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<bool, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    delete_webhook_door(&state, &session_token, &endpoint_id).await
}

/// Real ping delivery: `delivered` true on a 2xx, `reason` empty
/// then and a stable code otherwise.
#[tauri::command]
#[specta::specta]
pub async fn local_api_ping_webhook_scoped(
    session_token: String,
    endpoint_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<WebhookPingDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    ping_webhook_door(&state, &session_token, &endpoint_id).await
}

/// Delivery log for one store, newest first (host-only rows, no
/// secret or URL query), optionally narrowed to one endpoint.
/// `limit` defaults to 50 and clamps to 1..=200.
#[tauri::command]
#[specta::specta]
pub async fn local_api_list_webhook_deliveries_scoped(
    session_token: String,
    store_id: String,
    endpoint_id: Option<String>,
    limit: Option<i64>,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<WebhookDeliveryDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    list_webhook_deliveries_door(&state, &session_token, &store_id, endpoint_id, limit).await
}

/// Requeue a dead-lettered delivery (fresh 7-day window, attempts
/// reset). Only `dead_letter` rows are requeueable; unknown and
/// other-branch ids answer the not-found shape.
#[tauri::command]
#[specta::specta]
pub async fn local_api_requeue_webhook_delivery_scoped(
    session_token: String,
    delivery_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<WebhookDeliveryDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    requeue_webhook_delivery_door(&state, &session_token, &delivery_id).await
}

#[cfg(test)]
#[path = "local_api_webhooks_tests.rs"]
mod tests;

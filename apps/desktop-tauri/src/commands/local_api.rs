//! IPC surface for the loopback local API server (step 2 of
//! `docs/guides/developer/EXTENDING.md`).
//!
//! Device-level settings (`local_api.*` on the global DB, like the
//! `lan_server.*` precedent): the server is one per machine, not per
//! store — but it SERVES the primary store's database (resolved via
//! `locations.is_primary`, see `local_api::open_api_store_connection`).
//! Mutations require `settings:edit`; status reads require
//! `settings:read`. The signing secret never crosses the IPC boundary —
//! the UI gets a minted token, not the secret (the secret doubles as the
//! operator `X-Admin-Key`, so it is also on the settings secret
//! deny-list).
//!
//! The lifecycle logic lives in the `run_*` helpers (image dir injected,
//! no `AppHandle`), so `local_api_command_tests.rs` covers the real
//! start/stop/restart sequences; the mutating doors' session/permission
//! gates live in the `*_door` helpers (image dir resolved lazily, only
//! after auth), so the wrappers only add path resolution. Every transition holds
//! `AppState::local_api_op` for its full check-then-act sequence, so a
//! toggle can never interleave with the boot auto-start daemon.
//!
//! Store switches and secret rotations also restart a running LAN
//! listener (ADR-88 Slice 6) under the same op lock, even when
//! loopback is stopped — LAN is independent of the loopback toggle
//! (D2), so its serve state must not keep the old store/secret. A
//! LAN restart failure leaves LAN stopped with `last_error` set and
//! surfaces as an error naming that the switch/rotation itself
//! stands; it never reports success over a stale LAN listener.

use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::Connection;
use tokio::sync::Mutex;

use crate::commands::authz::{require_permission_for_session, require_permission_for_user_scoped};
use crate::error::AppError;
use crate::local_api::api_key_doors as key_doors;
use crate::local_api::api_key_doors::{ApiKeyDto, CreatedApiKeyDto};
use crate::local_api::{self, ApiKeyMount, LocalApiRotateResult, LocalApiStatus, StoreAuditSink};
use crate::state::AppState;
use kasirmu_core::permissions;

/// Read the image store directory resolved at startup (same layout as
/// `commands::products_images`: `app_cache_dir()/images`).
///
/// Carried on [`AppState`] instead of computed from an `AppHandle`: the
/// resolution keeps its refusal reason as data, so a relative or failed cache
/// dir surfaces the cause verbatim, and the four Settings toggle wrappers stay
/// drivable under `MockRuntime` where a real handle cannot be built.
fn image_dir_for(state: &AppState) -> Result<PathBuf, AppError> {
    state
        .local_api_image_dir
        .clone()
        .map_err(AppError::Internal)
}

/// Persist a `local_api.*` setting on the global DB.
fn persist_setting(conn: &Connection, key: &str, value: &str) -> Result<(), AppError> {
    kasirmu_core::Settings::set(conn, key, value)
        .map_err(|e| AppError::Internal(format!("persisting {key}: {e}")))
}

/// Persist a setting on the global DB (guard dropped on return, so
/// callers may immediately re-lock via `build_status`/`start_and_store`).
async fn persist(state: &AppState, key: &str, value: &str) -> Result<(), AppError> {
    let db = state.db.lock().await;
    persist_setting(&db, key, value)
}

/// Read port + secret + served-store API connection from state.
///
/// The global-db guard is dropped before returning —
/// `open_api_store_connection` opens its own handle. The served store
/// id is resolved on the GLOBAL DB (`local_api.store_id` override,
/// else `locations.is_primary`), never the store DB. `image_dir`
/// is injected by the caller (command or test).
/// (port, secret, served-store connection, served-store path, store id).
type PreparedStart = (u16, String, Arc<Mutex<Connection>>, PathBuf, String);

/// `bound_stores` are the stores a door's branch gate judged
/// (empty = unbound, boot/test starts): resolution here re-reads
/// the persisted selection / primary, and a primary reassignment
/// landing between gate and start (the locations door takes no
/// lifecycle op lock) must not expose a branch the gate never
/// judged, so a moved target refuses whole before the secret is
/// created or the store opened. The resolved id is captured in
/// the returned tuple, so a later move cannot change what this
/// start serves. A rollback restart binds two stores — the
/// previous selection, or the persisted target when the restore
/// itself failed — never a foreign moved primary.
async fn prepare(state: &AppState, bound_stores: &[&str]) -> Result<PreparedStart, AppError> {
    let (port, secret, store_id) = {
        let db = state.db.lock().await;
        let store_id = local_api::resolve_store_id(&db);
        if !bound_stores.is_empty() && !bound_stores.contains(&store_id.as_str()) {
            return Err(AppError::PermissionDenied(
                "the store this start was authorized for is no longer the served store".into(),
            ));
        }
        let port = local_api::resolve_port(&db).map_err(AppError::Internal)?;
        let secret = local_api::load_or_create_secret(&db).map_err(AppError::Internal)?;
        (port, secret, store_id)
    }; // global db guard dropped — open_store below may await internally
    let (api_db, api_db_path) = local_api::open_api_store_connection(&state.db_manager, &store_id)
        .map_err(AppError::Internal)?;
    Ok((port, secret, api_db, api_db_path, store_id))
}

/// Bind + register the server handle (callers hold the op lock).
/// `port` 0 = use the persisted configuration. Shared with the boot
/// auto-start daemon (`lib.rs`) so both paths run identical logic.
/// API writes are audited into the served store's `audit_log`.
pub(crate) async fn start_and_store(
    state: &AppState,
    image_dir: PathBuf,
    port: u16,
) -> Result<(), AppError> {
    start_and_store_authorized(state, image_dir, port, None).await
}

/// `start_and_store` for a gated door: the start must serve the
/// store its branch gate judged (see `prepare`).
async fn start_and_store_authorized(
    state: &AppState,
    image_dir: PathBuf,
    port: u16,
    authorized_store: Option<&str>,
) -> Result<(), AppError> {
    start_and_store_bound(state, image_dir, port, bound_slice(&authorized_store)).await
}

/// `start_and_store_authorized` with a multi-store bound (the
/// rollback restart; see `prepare`).
async fn start_and_store_bound(
    state: &AppState,
    image_dir: PathBuf,
    port: u16,
    bound_stores: &[&str],
) -> Result<(), AppError> {
    // Test-only bind-race injection: fail the next start on an armed
    // port once, so rotation rollback is exercised deterministically
    // (a real squatter would block the rollback bind as well).
    #[cfg(test)]
    if port != 0 && tests::take_fail_next_start(port) {
        return Err(AppError::Internal("injected start failure".into()));
    }
    let (configured_port, secret, api_db, api_db_path, store_id) =
        prepare(state, bound_stores).await?;
    // Persisted-port starts (Settings enable, boot auto-start)
    // refuse an inherited collision before binding; explicit-port
    // restarts skip this -- the set-port door already validated its
    // port, and a restart onto the serving port must not be refused
    // out from under a running server.
    if port == 0 {
        let lan_port = local_api::lan::read_lan_settings(&*state.db.lock().await)
            .map_err(AppError::Internal)?
            .port;
        if let Some(msg) =
            crate::setup_local_api::loopback_port_collision(configured_port, lan_port)
        {
            return Err(AppError::Invalid(msg));
        }
    }
    let port = if port == 0 { configured_port } else { port };
    let mut handle = local_api::start_with_audit_and_keys(
        api_db.clone(),
        api_db_path,
        image_dir,
        secret,
        port,
        Some(Arc::new(StoreAuditSink::new(api_db, store_id.clone()))),
        ApiKeyMount::new(state.db_path.clone(), &store_id),
    )
    .await
    .map_err(AppError::Internal)?;
    handle.store_id = Some(store_id);
    *state.local_api.lock().await = Some(handle);
    Ok(())
}

/// A single-store bound slice for an optional authorized store.
fn bound_slice<'a>(authorized_store: &'a Option<&'a str>) -> &'a [&'a str] {
    match authorized_store {
        Some(authorized) => std::slice::from_ref(authorized),
        None => &[],
    }
}

/// Stop the running server, returning its port (callers hold the op
/// lock); `None` when already stopped. The take is scoped to its own
/// statement: `if let Some(h) = lock.await.take()` would keep the slot
/// guard alive through the body, and `start_and_store` re-locks the
/// slot — the task would deadlock against its own guard.
async fn stop_running(state: &AppState) -> Option<u16> {
    let handle = state.local_api.lock().await.take()?;
    let port = handle.port;
    handle.stop_async().await;
    Some(port)
}

/// Restart the running server after a persisted mutation (port /
/// secret / store: the changed state lives in the serve state, not
/// the socket), rolling back on failure; returns the resulting
/// status. `port` is the restart port (`None` = current port);
/// `restore` undoes the persisted mutation
/// and runs ONLY if the restart fails (bind race), after which the
/// old server is restarted on its old port — a failed change must
/// not kill a working API or leave the persisted setting describing
/// a dead one. If `restore` itself fails, the persisted mutation
/// already stands, so the server is still restarted on the old port
/// serving the persisted state (boot would do the same); leaving it
/// down would preserve nothing and only kill a working API. No-op
/// when stopped (the mutation simply persists for the next
/// enable/boot). `bound_stores` binds the restart to the store
/// the caller's gate judged (see `prepare`): a primary that
/// moved after the gate refuses the restart rather than exposing
/// the foreign branch. `rollback_bound` binds the rollback
/// restart the same way — the same store, except a store
/// switch, whose rollback re-serves the previous selection (or
/// the persisted target when the restore itself failed) — so a
/// restore cannot resurrect the server onto a moved primary.
/// The returned status is bound to `status_bound` (the store the
/// caller's gate judged, or the switch target): the mutation has
/// already persisted by the time it is built, so a primary move
/// landing during the restart must neither leak the foreign
/// branch in the snapshot nor turn a standing change into a
/// refusal that lies about the state (see `build_status_bound`).
async fn restart_or_roll_back(
    state: &AppState,
    image_dir: PathBuf,
    port: Option<u16>,
    bound_stores: &[&str],
    rollback_bound: &[&str],
    status_bound: Option<&str>,
    restore: impl std::future::Future<Output = Result<(), AppError>>,
) -> Result<LocalApiStatus, AppError> {
    let Some(old_port) = stop_running(state).await else {
        return build_status_bound(state, status_bound).await;
    };
    let Err(err) = start_and_store_bound(
        state,
        image_dir.clone(),
        port.unwrap_or(old_port),
        bound_stores,
    )
    .await
    else {
        return build_status_bound(state, status_bound).await;
    };
    // Restart even when the restore persist fails (see doc above):
    // the restart is unconditional, only its result is combined.
    let restore_result = restore.await;
    let restarted = start_and_store_bound(state, image_dir, old_port, rollback_bound).await;
    let restored = restore_result.and(restarted);
    Err(match restored {
        Ok(()) => err,
        Err(rb) => AppError::Internal(format!("{err}; rollback to {old_port} failed: {rb}")),
    })
}

/// Build the status snapshot from current settings + running handle.
/// `enabled`/`port` are the persisted intent/configuration; `store_id`
/// is the SERVING store while running (the handle's, which may have
/// diverged from the persisted selection — reporting the persisted
/// value would misstate what API clients hit and hide the
/// re-select-to-restart recovery path in the UI selector), falling
/// back to the persisted selection when stopped (what the next
/// enable/boot will serve).
async fn build_status(state: &AppState) -> Result<LocalApiStatus, AppError> {
    let (enabled, port, store_id) = {
        let db = state.db.lock().await;
        (
            local_api::is_enabled(&db).map_err(AppError::Internal)?,
            local_api::resolve_port(&db).map_err(AppError::Internal)?,
            local_api::resolve_store_id(&db),
        )
    };
    let slot = state.local_api.lock().await;
    let serving = slot.as_ref().and_then(|h| h.store_id.clone());
    Ok(LocalApiStatus {
        enabled,
        running: slot.is_some(),
        port,
        base_url: slot.as_ref().map(|h| h.base_url.clone()),
        store_id: serving.unwrap_or(store_id),
    })
}

/// `build_status` bound to the store a mutating door acted on.
/// The snapshot re-resolves the served store, and a primary
/// reassignment landing after the door's gate (the locations door
/// takes no lifecycle op lock) would name the foreign branch now
/// served — its id, and for a stopped server the persisted port
/// beside it — to a caller only authorized on the bound store.
/// The mutation has already persisted when this runs, so refusing
/// would lie about the state just created; instead the snapshot
/// is constructed from the bound store: enabled/running/port/
/// base URL are the device state the door just produced (a
/// running handle still serves the bound store, so its URL is
/// the caller's own), and `store_id` stays the store the gate
/// judged. A later status read re-judges from scratch and
/// refuses or names the new primary for a caller authorized on
/// it, so nothing here misstates what that read will say.
async fn build_status_bound(
    state: &AppState,
    bound_store: Option<&str>,
) -> Result<LocalApiStatus, AppError> {
    let mut status = build_status(state).await?;
    if let Some(bound) = bound_store
        && status.store_id != bound
    {
        status.store_id = bound.to_string();
    }
    Ok(status)
}

/// Refuse whole, before any mutation, when the served store moved
/// after a door's branch gate judged `authorized_store`: the
/// non-exposing transitions (disable, stopped port change) persist
/// device intent for whichever store will serve next, so acting
/// after a primary reassignment would drive the foreign branch
/// the gate never judged. Judged on the SERVED store (running
/// handle, else persisted selection / primary), so stopping or
/// re-porting a server still serving the authorized store stays
/// legitimate after the primary moves; its returned status is
/// bound instead (`build_status_bound`).
async fn refuse_if_served_store_moved(
    state: &AppState,
    authorized_store: Option<&str>,
    action: &str,
) -> Result<(), AppError> {
    if let Some(authorized) = authorized_store
        && state.local_api_served_store_id().await != authorized
    {
        return Err(AppError::PermissionDenied(format!(
            "the store this {action} was authorized for is no longer the served store"
        )));
    }
    Ok(())
}

/// Enable or disable the server. Logic body of the scoped command;
/// `image_dir` injected for testability. Holds the lifecycle op lock for
/// the whole check-then-act sequence (review HIGH-2).
#[cfg(test)]
async fn run_set_enabled(
    state: &AppState,
    image_dir: PathBuf,
    enabled: bool,
) -> Result<LocalApiStatus, AppError> {
    let _op = state.local_api_op.lock().await;
    run_set_enabled_locked(state, image_dir, enabled, None).await
}

/// `run_set_enabled` body for callers already holding the op lock
/// (the gated door, which must gate inside the lock).
async fn run_set_enabled_locked(
    state: &AppState,
    image_dir: PathBuf,
    enabled: bool,
    authorized_store: Option<&str>,
) -> Result<LocalApiStatus, AppError> {
    // A disable (or an already-running enable) persists device
    // intent for the store that will serve next: if that store
    // moved after the gate, refuse whole before persisting. A
    // stopped enable is bound the same way by `prepare` below.
    refuse_if_served_store_moved(state, authorized_store, "toggle").await?;
    if !enabled {
        // Persist BEFORE stopping: stop is infallible, persist is not.
        // Stopping first and then failing to persist enabled=0 would
        // report Err with the API dead and the setting still on — boot
        // auto-start resurrects a server the operator just turned off.
        // Persisting first leaves a failed disable fully untouched:
        // server up, intent on, error reported.
        persist(state, local_api::SETTINGS_ENABLED, "0").await?;
        stop_running(state).await;
    } else if state.local_api.lock().await.is_some() {
        // Already running? Idempotent success — but still persist the
        // enabled intent: a server started without it (boot auto-start
        // race) would otherwise report success here and stay off next
        // boot. A persist failure here mutates nothing; it just errs.
        // A diverged persisted port that collides (9180 / LAN)
        // refuses first, like a stopped enable: persisting the
        // intent over it would report success now and strand the
        // next boot on the collision. Server untouched.
        let db = state.db.lock().await;
        let persisted = local_api::resolve_port(&db).map_err(AppError::Internal)?;
        let lan_port = local_api::lan::read_lan_settings(&db)
            .map_err(AppError::Internal)?
            .port;
        drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        if let Some(msg) = crate::setup_local_api::loopback_port_collision(persisted, lan_port) {
            return Err(AppError::Invalid(msg));
        }
        persist(state, local_api::SETTINGS_ENABLED, "1").await?;
    } else {
        // Stopped enable is the exposing transition: it must serve
        // the store the door's gate judged, not a primary that
        // moved after the gate. Disable and already-running enable
        // start nothing, so they need no such binding.
        start_and_store_authorized(state, image_dir, 0, authorized_store).await?;
        // Persist the enabled intent only AFTER a successful bind, so
        // a port conflict never leaves an "enabled but not running"
        // setting to confuse the next boot. If that persist fails,
        // stop what was just started: reporting Err while the server
        // keeps serving with the setting still off is the same
        // half-apply in reverse (the next boot silently drops an API
        // that is up right now).
        if let Err(err) = persist(state, local_api::SETTINGS_ENABLED, "1").await {
            stop_running(state).await;
            return Err(err);
        }
    }
    build_status_bound(state, authorized_store).await
}

/// Port change. Logic body of the scoped command; `port` is re-validated
/// here so the helper is safe to call from tests directly.
#[cfg(test)]
async fn run_set_port(
    state: &AppState,
    image_dir: PathBuf,
    port: u16,
) -> Result<LocalApiStatus, AppError> {
    let _op = state.local_api_op.lock().await;
    run_set_port_locked(state, image_dir, port, None).await
}

/// `run_set_port` body for callers already holding the op lock.
/// `authorized_store` is the store the door's branch gate judged:
/// a running change restarts the server onto the re-resolved
/// served store, so a primary reassignment landing between gate
/// and act (the locations door takes no op lock) must refuse
/// whole rather than exposing a branch the gate never judged.
/// The preflight below is that refusal point — before the port
/// persists or the working server stops. A stopped or no-change
/// save starts nothing and needs no binding.
async fn run_set_port_locked(
    state: &AppState,
    image_dir: PathBuf,
    port: u16,
    authorized_store: Option<&str>,
) -> Result<LocalApiStatus, AppError> {
    // A stopped change only persists the port for the next
    // enable/boot, so no restart preflight below judges the
    // served store: refuse whole here if it moved after the
    // gate, before the port persists for the foreign branch.
    refuse_if_served_store_moved(state, authorized_store, "port change").await?;
    if !(1024..=65535).contains(&port) {
        return Err(AppError::Invalid(
            "port must be between 1024 and 65535".into(),
        ));
    }

    // Collision refusal before any persist (and before the
    // serving-port no-op); the LAN save holds this same op lock.
    let lan_port = local_api::lan::read_lan_settings(&*state.db.lock().await)
        .map_err(AppError::Internal)?
        .port;
    if let Some(msg) = crate::setup_local_api::loopback_port_collision(port, lan_port) {
        return Err(AppError::Invalid(msg));
    }

    // Already serving the requested port: persist (aligning a
    // diverged stored value for the next boot) and report status,
    // without preflight, stop, or restart — a no-change save must
    // not drop in-flight clients or turn into a bind race that can
    // kill a working API, and it must stay available while the
    // served store is unopenable for a fresh connection. Keyed on
    // the SERVING port, not the persisted one: persisted-but-not-
    // serving is the recovery path and still restarts below, as
    // does a stopped set (which only persists for enable/boot).
    let serving = state.local_api.lock().await.as_ref().map(|h| h.port);
    if serving == Some(port) {
        persist(state, local_api::SETTINGS_PORT, &port.to_string()).await?;
        return build_status_bound(state, authorized_store).await;
    }
    // Validate before mutating (same shape as the secret rotation):
    // when the server is running, the change restarts it, so first
    // prove the restart inputs still resolve — persisted port
    // readable, served store openable. Persisting first and
    // restarting into the failure would stop the working server and
    // the rollback restart would hit the same failure, leaving the
    // API dead while reporting Err. A stopped change needs no
    // preflight: it only persists for the next enable/boot and must
    // stay available while the served store is broken.
    if serving.is_some() {
        prepare(state, bound_slice(&authorized_store)).await?;
    }

    let previous = {
        let db = state.db.lock().await;
        let previous = local_api::resolve_port(&db).map_err(AppError::Internal)?;
        persist_setting(&db, local_api::SETTINGS_PORT, &port.to_string())?;
        previous
    };

    // Restart if running so the new port takes effect immediately;
    // a taken new port rolls back to the previous port + old server.
    restart_or_roll_back(
        state,
        image_dir,
        Some(port),
        bound_slice(&authorized_store),
        bound_slice(&authorized_store),
        authorized_store,
        async { persist(state, local_api::SETTINGS_PORT, &previous.to_string()).await },
    )
    .await
}

/// Error for a LAN restart that failed after the loopback mutation
/// already succeeded: the mutation stands (rolling it back would
/// resurrect the old store/secret the operator just left), LAN is
/// stopped rather than stale, and the remedy is re-enabling LAN.
fn lan_restart_failure(change: &str, err: AppError) -> AppError {
    AppError::Internal(format!(
        "{change} succeeded and stands, but the LAN listener could not \
         restart onto the new served state and is now stopped; re-enable \
         LAN in Settings after fixing the cause (LAN status carries the \
         last error): {err}"
    ))
}

/// Restart a running LAN listener after a store switch / secret
/// rotation succeeded (callers hold the op lock; a stopped LAN is a
/// no-op). `already_serving` skips the restart when LAN already
/// serves that store, so a no-change store save drops neither
/// listener's clients. Failure surfaces via [`lan_restart_failure`].
async fn restart_lan_after_served_change(
    state: &AppState,
    change: &str,
    already_serving: Option<&str>,
    authorized_store: Option<&str>,
) -> Result<(), AppError> {
    if let Some(target) = already_serving {
        let serving = state.local_api_lan.lock().await;
        if serving.as_ref().is_some_and(|h| h.store_id == target) {
            return Ok(());
        }
    }
    crate::commands::local_api_lan::restart_lan_for_served_change(state, authorized_store)
        .await
        .map_err(|err| lan_restart_failure(change, err))
}

/// Secret rotation. Logic body of the scoped command.
#[cfg(test)]
async fn run_rotate_secret(
    state: &AppState,
    image_dir: PathBuf,
) -> Result<LocalApiRotateResult, AppError> {
    let _op = state.local_api_op.lock().await;
    run_rotate_secret_locked(state, image_dir, None).await
}

/// `run_rotate_secret` body for callers already holding the op lock.
/// `authorized_store` is the store the door's branch gate judged:
/// rotation revokes every named key and restarts both listeners
/// onto the re-resolved served store, so a primary reassignment
/// landing between gate and act (the locations door takes no
/// lifecycle op lock) must refuse whole, before the secret or any
/// key is touched, rather than credentialing a branch the gate
/// never judged. The restarts below are additionally bound to it,
/// covering a move landing during the rotation itself.
async fn run_rotate_secret_locked(
    state: &AppState,
    image_dir: PathBuf,
    authorized_store: Option<&str>,
) -> Result<LocalApiRotateResult, AppError> {
    if let Some(authorized) = authorized_store {
        let db = state.db.lock().await;
        if local_api::resolve_store_id(&db) != authorized {
            return Err(AppError::PermissionDenied(
                "the store this rotation was authorized for is no longer the served store".into(),
            ));
        }
    }
    // Validate before mutating (same shape as the store switch): when
    // the server is running, rotation restarts it, so first prove the
    // restart inputs still resolve — persisted port readable, served
    // store openable. Rotating first and restarting into the failure
    // would kill the working API AND silently change the credential
    // while reporting Err: old tokens/admin key dead, server down.
    // Stopped rotation needs no preflight: it is also the recovery
    // path for a leaked secret and must not depend on store health.
    // That holds even when LAN is running: refusing here would leave
    // the leaked secret serving on LAN, so rotate first and let the
    // LAN restart below stop LAN (surfacing the error) if it cannot
    // come back up on the new secret.
    if state.local_api.lock().await.is_some() {
        prepare(state, bound_slice(&authorized_store)).await?;
    }

    let (old_secret, revoked_api_keys) = {
        let db = state.db.lock().await;
        let old = local_api::load_or_create_secret(&db).map_err(AppError::Internal)?;
        let revoked = local_api::rotate_secret(&db).map_err(AppError::Internal)?;
        (old, revoked.revoked_api_keys)
    };
    // ADR-87 D5: the count the confirm copy names, carried in the
    // IPC return (4C) and logged for the rollback path, whose Err
    // cannot carry it.
    tracing::info!(revoked_api_keys, "secret rotated; keys revoked");

    // Running server still holds the OLD secret in its AppState —
    // restart it so the new key takes effect immediately; a restart
    // failure restores the old secret + old server.
    let status = restart_or_roll_back(
        state,
        image_dir,
        None,
        bound_slice(&authorized_store),
        bound_slice(&authorized_store),
        authorized_store,
        async {
            // The secret rolls back; the key revocations do not. Rotation
            // is the compromise-recovery act — resurrecting keys the
            // operator just killed because a bind raced would undo the
            // point of rotating. Re-minting is the remedy, and the count
            // is logged so the operator can tell what died.
            tracing::warn!(revoked_api_keys, "rolled back; keys stay revoked");
            let db = state.db.lock().await;
            kasirmu_core::Settings::set_local_api_secret(&db, &old_secret)
                .map_err(|e| AppError::Internal(format!("restoring secret: {e}")))
        },
    )
    .await?;
    // LAN holds the old secret in its serve state too, independent
    // of loopback: restart it onto the new secret (no-op when LAN
    // is stopped). On failure the rotation stands and LAN is
    // stopped — never silently serving the rotated-away secret.
    restart_lan_after_served_change(state, "secret rotation", None, authorized_store).await?;
    Ok(LocalApiRotateResult {
        status,
        revoked_api_keys: u32::try_from(revoked_api_keys).unwrap_or(u32::MAX),
    })
}

/// Store selection. Logic body of the scoped command. `store_id` empty
/// = back to the primary store. When the server is running it restarts
/// against the newly selected store's database (the served DB lives in
/// the serve state, not the socket — same restart shape as a port
/// change). A running LAN listener restarts onto the new store too,
/// even when loopback is stopped or already serves it (LAN may have
/// diverged); LAN already serving the target is left untouched.
#[cfg(test)]
async fn run_set_store(
    state: &AppState,
    image_dir: PathBuf,
    store_id: &str,
) -> Result<LocalApiStatus, AppError> {
    let _op = state.local_api_op.lock().await;
    run_set_store_locked(state, image_dir, store_id, None).await
}

/// `run_set_store` body for callers already holding the op lock.
/// `authorized_target` is the store the door's branch gate judged:
/// the empty reset re-resolves the primary here, and a primary
/// reassignment landing between gate and act (the locations door
/// takes no op lock) must not switch the API onto a branch the
/// gate never judged, so a moved target refuses whole.
async fn run_set_store_locked(
    state: &AppState,
    image_dir: PathBuf,
    store_id: &str,
    authorized_target: Option<&str>,
) -> Result<LocalApiStatus, AppError> {
    let store_id = store_id.trim();
    let (target, previous, previous_resolved) = {
        let db = state.db.lock().await;
        // The store a rollback restart must re-serve, resolved
        // before the switch persists: the raw previous selection
        // may be empty (primary-following), and a primary move
        // during the switch must not let the rollback resurrect
        // the server onto the foreign branch.
        let previous_resolved = local_api::resolve_store_id(&db);
        // Exact previous selection (empty/absent = primary) so a
        // rollback restores it verbatim, not an assumed primary.
        let previous = kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE)
            .ok()
            .flatten()
            .unwrap_or_default();
        let target = if store_id.is_empty() {
            local_api::primary_store_id(&db)
        } else if local_api::store_exists(&db, store_id) {
            store_id.to_string()
        } else {
            return Err(AppError::Invalid(format!("unknown store: {store_id}")));
        };
        (target, previous, previous_resolved)
    };
    if let Some(authorized) = authorized_target
        && authorized != target
    {
        return Err(AppError::PermissionDenied(
            "the store this switch was authorized for is no longer the target".into(),
        ));
    }
    // Already serving the requested store: persist (aligning a
    // diverged stored value for the next boot) and report status,
    // without preflight, stop, or restart — a no-change save must
    // not drop in-flight clients, turn into a bind race, or error
    // reopening a store the running server already holds. Keyed on
    // the SERVING store, not the persisted one: persisted-but-not-
    // serving is the recovery path and still restarts below, as
    // does a stopped set (which only persists for enable/boot).
    if state.local_api_serves(&target).await {
        persist(state, local_api::SETTINGS_STORE, store_id).await?;
        // Loopback needs no restart, but a diverged LAN listener
        // still serves the old store: move it (skipped when LAN
        // already serves the target, so a true no-change save
        // drops neither listener's clients).
        restart_lan_after_served_change(state, "store switch", Some(&target), Some(&target))
            .await?;
        return build_status_bound(state, Some(&target)).await;
    }
    // Validate before mutating: a registered store whose database
    // cannot be opened must be refused here, while the working
    // server and the persisted setting still describe each other.
    // Persisting first and restarting into the failure would kill
    // the API and leave boot auto-start retrying the dead store.
    local_api::open_api_store_connection(&state.db_manager, &target).map_err(AppError::Internal)?;
    persist(state, local_api::SETTINGS_STORE, store_id).await?;

    // If the restart still fails after preflight (bind race), restore
    // the previous selection and restart the old server: a failed
    // switch must not kill the working API or leave boot auto-start
    // retrying the new store while the port is dead. LAN is only
    // restarted after the switch stands: a rolled-back switch
    // leaves LAN serving the restored store, which is correct.
    // Both restarts bound: the forward restart must serve the
    // judged target even if the primary moved after the check
    // above (empty reset), and the rollback must re-serve the
    // previous selection as resolved before the switch — or the
    // persisted target when the restore itself failed.
    let status = restart_or_roll_back(
        state,
        image_dir,
        None,
        &[&target],
        &[&previous_resolved, &target],
        Some(&target),
        async { persist(state, local_api::SETTINGS_STORE, &previous).await },
    )
    .await?;
    restart_lan_after_served_change(state, "store switch", Some(&target), Some(&target)).await?;
    Ok(status)
}

/// Report whether the local API is enabled/running and on which port.
#[tauri::command]
#[specta::specta]
pub async fn local_api_status_scoped(
    session_token: String,
    state: tauri::State<'_, AppState>,
) -> Result<LocalApiStatus, AppError> {
    // Gate inside the op lock: status names the served store, and a
    // store switch landing between gate and read must not leak the
    // foreign branch now served.
    let _op = state.local_api_op.lock().await;
    let authorized =
        require_permission_on_served_store(&state, &session_token, permissions::SETTINGS_READ)
            .await?;
    run_status_locked(&state, Some(&authorized)).await
}

/// Status body for the gated door, which holds the op lock and
/// passes the store its branch gate judged as `authorized_store`.
/// The snapshot re-resolves the served store (the running
/// handle's, else the persisted selection / primary), and a
/// primary reassignment landing between gate and read (the
/// locations door takes no lifecycle op lock) must not leak the
/// foreign branch now served — its id, port, or base URL — to a
/// caller only authorized on the old store, so a snapshot naming
/// any other store refuses whole (the mint rule). A running
/// server diverged from the persisted selection still reports
/// the store it serves, which is the store the gate judged, so
/// that read stays legitimate.
async fn run_status_locked(
    state: &AppState,
    authorized_store: Option<&str>,
) -> Result<LocalApiStatus, AppError> {
    let status = build_status(state).await?;
    if let Some(authorized) = authorized_store
        && status.store_id != authorized
    {
        return Err(AppError::PermissionDenied(
            "the store this status was authorized for is no longer the served store".into(),
        ));
    }
    Ok(status)
}

/// Enable or disable the local API server (persisted across restarts).
///
/// Enabling binds `127.0.0.1:<port>` against the PRIMARY STORE's
/// database; a port conflict returns an error and leaves the setting
/// off. A failure to persist the enabled intent likewise leaves the
/// prior state intact in both directions: a failed disable keeps the
/// server up and enabled, a failed enable stops what it just started.
/// Loopback-only by design — LAN exposure is not part of this surface
/// (see the guide §10).
#[tauri::command]
#[specta::specta]
pub async fn local_api_set_enabled_scoped(
    session_token: String,
    enabled: bool,
    state: tauri::State<'_, AppState>,
) -> Result<LocalApiStatus, AppError> {
    // The registered wrapper gates BEFORE the door body. The door gates too
    // (it is callable from tests without an AppHandle), but the registration
    // sweep reads the wrapper's own body: a gate that lives only in a local
    // helper reads as ungated and inflates the debt ceiling, so the visible
    // check stays here as well. Both call the same predicate.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    set_enabled_door(&state, &session_token, enabled, || image_dir_for(&state)).await
}

/// Door body of `local_api_set_enabled_scoped`: session + served-store
/// `settings:edit` gate, then the lifecycle helper. Split from the wrapper (which only
/// resolves the image dir) so the gate is testable without an
/// `AppHandle`; the dir closure runs only after auth succeeds, so a
/// refused caller never reaches path resolution or any mutation.
async fn set_enabled_door(
    state: &AppState,
    token: &str,
    enabled: bool,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LocalApiStatus, AppError> {
    // Gate inside the op lock: the branch check judges the served
    // store, and a store switch landing while this door waits must
    // not leave it authorised against the previous store while it
    // acts on the API now serving another branch.
    let _op = state.local_api_op.lock().await;
    let authorized =
        require_permission_on_served_store(state, token, permissions::SETTINGS_EDIT).await?;
    run_set_enabled_locked(state, image_dir()?, enabled, Some(&authorized)).await
}

/// Change the listen port. Setting the port the server already
/// serves only re-persists it and reports status — no restart, so
/// in-flight clients survive a no-change save. Otherwise, when the
/// server is running it is restarted
/// on the new port; a failed restart returns an error and rolls back
/// to the previous port with the old server restored, so a taken port
/// never kills a working API. When the restart inputs no longer
/// resolve (e.g. the served store became unopenable), the change is
/// refused before the persisted port or the running server is
/// touched. When stopped, the new port is simply persisted for the
/// next enable/boot.
#[tauri::command]
#[specta::specta]
pub async fn local_api_set_port_scoped(
    session_token: String,
    port: u16,
    state: tauri::State<'_, AppState>,
) -> Result<LocalApiStatus, AppError> {
    // The registered wrapper gates BEFORE the door body. The door gates too
    // (it is callable from tests without an AppHandle), but the registration
    // sweep reads the wrapper's own body: a gate that lives only in a local
    // helper reads as ungated and inflates the debt ceiling, so the visible
    // check stays here as well. Both call the same predicate.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    set_port_door(&state, &session_token, port, || image_dir_for(&state)).await
}

/// Door body of `local_api_set_port_scoped` (see `set_enabled_door`).
async fn set_port_door(
    state: &AppState,
    token: &str,
    port: u16,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LocalApiStatus, AppError> {
    // Gate inside the op lock, as in set_enabled_door.
    let _op = state.local_api_op.lock().await;
    let authorized =
        require_permission_on_served_store(state, token, permissions::SETTINGS_EDIT).await?;
    run_set_port_locked(state, image_dir()?, port, Some(&authorized)).await
}

/// Branch-scope gate for a store target under `permission`; returns
/// the resolved target. `empty_is_primary` is true only for a caller-
/// supplied target (empty = primary, padding trimmed). A bound store
/// off a stored row passes false, authorized verbatim: blank/padded
/// names no branch, since downstream keys it verbatim or normalize-
/// then-matches (trimmed authorization promised unreachable doors and
/// lost a key-revoke audit row). Unrestricted editors still clean up.
/// Shared by the served-store switch, the API-key doors, the
/// webhook doors, and (via the served-store helper below) the
/// lifecycle and mint doors.
///
/// The command wrapper's session gate evaluates the SESSION store; a
/// target store named by (or served for) the call must ALSO sit
/// inside the caller's assignment branches — otherwise a
/// branch-scoped `settings:edit` holder could point the loopback
/// API, or mint a token for it, at another branch's database. Empty
/// means the primary store, so the reset is gated on the primary it
/// resolves to, not skipped. Global assignments and legacy users
/// stay unrestricted (the scoped checker's documented carve-outs),
/// mirroring the terminals binding fix.
pub(crate) async fn authorize_store_target(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    store_id: &str,
    permission: &str,
    empty_is_primary: bool,
) -> Result<String, AppError> {
    let db = state.db.lock().await;
    let target = match (empty_is_primary, store_id.trim()) {
        (true, "") => local_api::primary_store_id(&db),
        (true, trimmed) => trimmed.to_string(),
        (false, _) => store_id.to_string(),
    };
    let store = kasirmu_core::db::Store::new(&db);
    require_permission_for_user_scoped(
        &store,
        &session.user_id,
        permission,
        Some(&target),
        Some(&session.type_key),
    )?;
    Ok(target)
}

/// `permission` on the session store AND the served store (running
/// handle's, else persisted selection): lifecycle/mint doors drive or
/// credential that store and status names it with port/base URL, so
/// branch-scoped holders need the grant inside its branches too. The
/// served id is stored/resolved, never caller-supplied, so it is
/// authorized verbatim like a bound store (LAN twin): a padded
/// primary names no branch while downstream keys it verbatim.
async fn require_permission_on_served_store(
    state: &AppState,
    token: &str,
    permission: &str,
) -> Result<String, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permission).await?;
    let served = state.local_api_served_store_id().await;
    authorize_store_target(state, &session, &served, permission, false).await
}

/// Choose which store the local API serves. Empty string resets to the
/// primary store. Setting the store already served only re-persists
/// it and reports status — no restart, so in-flight clients survive
/// a no-change save. Otherwise running servers restart against the
/// new target; a
/// target whose database cannot be opened is refused before the
/// persisted setting or the running server is touched, and a restart
/// failure restores the previous selection + old server. A running
/// LAN listener restarts onto the new store as well (even when
/// loopback is stopped); if that restart fails, the switch stands,
/// LAN is stopped with its last error set, and the failure is
/// reported instead of a silent success over the old store.
#[tauri::command]
#[specta::specta]
pub async fn local_api_set_store_scoped(
    session_token: String,
    store_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<LocalApiStatus, AppError> {
    // The registered wrapper gates BEFORE the door body. The door gates too
    // (it is callable from tests without an AppHandle), but the registration
    // sweep reads the wrapper's own body: a gate that lives only in a local
    // helper reads as ungated and inflates the debt ceiling, so the visible
    // check stays here as well. Both call the same predicate.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    set_store_door(&state, &session_token, &store_id, || image_dir_for(&state)).await
}

/// Door body of `local_api_set_store_scoped` (see `set_enabled_door`):
/// session gate, then the branch-scope gate on the caller-supplied
/// target, then the lifecycle helper.
async fn set_store_door(
    state: &AppState,
    token: &str,
    store_id: &str,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LocalApiStatus, AppError> {
    // Gate inside the op lock, as in set_enabled_door: the target
    // resolution (empty = primary) and the switch then judge and
    // act on the same served state a queued switch cannot move.
    let _op = state.local_api_op.lock().await;
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let target =
        authorize_store_target(state, &session, store_id, permissions::SETTINGS_EDIT, true).await?;
    run_set_store_locked(state, image_dir()?, store_id, Some(&target)).await
}

/// Rotate the per-install signing secret.
///
/// Every previously minted token stops validating immediately, every
/// live named API key is revoked (ADR-87 D5; the revoked count is
/// returned with the status), and the
/// operator `X-Admin-Key` changes with it — the UI confirms this with
/// the merchant before calling. A restart failure restores the old
/// secret and server, but the key revocations stand. When the
/// server is running it restarts on the same port with the new
/// secret (the secret lives in the serve
/// state, not the socket); minted tokens must be regenerated from the
/// panel afterwards. When the restart inputs no longer resolve (e.g.
/// the served store became unopenable), rotation is refused before the
/// persisted secret or the running server is touched; if the restart
/// itself fails (bind race), the old secret is restored and the old
/// server restarted before the error is reported. If restoring the
/// old secret also fails, the rotated secret stands persisted and
/// the server is restarted serving it, still reporting the failure.
/// A running LAN listener restarts onto the new secret too (even
/// when loopback is stopped); if that restart fails, the rotation
/// stands, LAN is stopped with its last error set, and the failure
/// is reported instead of a silent success over the old secret.
#[tauri::command]
#[specta::specta]
pub async fn local_api_rotate_secret_scoped(
    session_token: String,
    state: tauri::State<'_, AppState>,
) -> Result<LocalApiRotateResult, AppError> {
    // See local_api_set_enabled_scoped: the wrapper carries the visible gate
    // as well as the door body, because the registration sweep reads the
    // registered function's own body.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    rotate_secret_door(&state, &session_token, || image_dir_for(&state)).await
}

/// Door body of `local_api_rotate_secret_scoped` (see
/// `set_enabled_door`).
async fn rotate_secret_door(
    state: &AppState,
    token: &str,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LocalApiRotateResult, AppError> {
    // Gate inside the op lock, as in set_enabled_door.
    let _op = state.local_api_op.lock().await;
    let authorized =
        require_permission_on_served_store(state, token, permissions::SETTINGS_EDIT).await?;
    run_rotate_secret_locked(state, image_dir()?, Some(&authorized)).await
}

/// Mint a long-lived API token signed with the per-install secret.
///
/// Scope (ADR-87 D9 Stage A): `preset` names a
/// `kasirmu_api::read_tiers::PRESET_NAMES` entry, `full_access:
/// true` alone is the explicit legacy opt-in, and neither
/// defaults to the `dashboard` read preset. Returns the JWT +
/// expiry; the secret itself never crosses the IPC boundary.
/// Master-data writes additionally need `X-Admin-Key: <secret>`
/// — the UI explains this and the secret is available to
/// operators via the settings table only (deny-listed from
/// `get_setting`).
#[tauri::command]
#[specta::specta]
pub async fn local_api_mint_token_scoped(
    session_token: String,
    label: String,
    expiry_hours: Option<i64>,
    preset: Option<String>,
    full_access: Option<bool>,
    state: tauri::State<'_, AppState>,
) -> Result<kasirmu_api::auth::TokenResponse, AppError> {
    // The token is a credential for the SERVED store and carries no
    // store binding: this judges the store served at mint time, and
    // secret rotation revokes outstanding tokens. Gate inside the
    // op lock so a store switch cannot land between gate and mint
    // and leave the token credentialing the foreign branch. A
    // primary reassignment bypasses that lock, so the judged
    // store is bound through to issuance in the helper below.
    let _op = state.local_api_op.lock().await;
    let authorized =
        require_permission_on_served_store(&state, &session_token, permissions::SETTINGS_EDIT)
            .await?;
    let scope = local_api::resolve_mint_permissions(preset.as_deref(), full_access)
        .map_err(AppError::Invalid)?;
    run_mint_token_locked(&state, &label, expiry_hours, scope, Some(&authorized)).await
}

/// Mint body for the gated door, which holds the op lock and
/// passes the store its branch gate judged as `authorized_store`.
/// The token carries no store binding, so it credentials whichever
/// store the API serves when presented — including after a restart
/// onto a reassigned primary. The op lock cannot stop that
/// reassignment (the locations door takes no lifecycle op lock),
/// so issuance re-resolves the served store and refuses whole,
/// before the secret is created or read, when it no longer names
/// the authorized store (the rotate-secret rule). Check, secret
/// load, and signing share one global-DB lock hold, so a primary
/// flip through that DB cannot land between check and issuance.
async fn run_mint_token_locked(
    state: &AppState,
    label: &str,
    expiry_hours: Option<i64>,
    scope: Option<&[&str]>,
    authorized_store: Option<&str>,
) -> Result<kasirmu_api::auth::TokenResponse, AppError> {
    let db = state.db.lock().await;
    if let Some(authorized) = authorized_store
        && local_api::resolve_store_id(&db) != authorized
    {
        return Err(AppError::PermissionDenied(
            "the store this mint was authorized for is no longer the served store".into(),
        ));
    }
    let secret = local_api::load_or_create_secret(&db).map_err(AppError::Internal)?;
    local_api::mint_token_scoped(&secret, label, expiry_hours, scope).map_err(AppError::Internal)
}

// ── Named API keys (ADR-87 D4/D5): IPC-only doors ──────────────────
//
// Mint/list/revoke live here and nowhere else — there is no HTTP
// door, so a script holding the admin key cannot create a
// persistent credential. Logic (presets, expiry, audit rows) is in
// `kasirmu_local_api::api_key_doors`; these wrappers only gate:
// `settings:edit` to create/revoke, `settings:read` to list, plus
// the branch-scope check against the key's bound store (mirroring
// `authorize_store_target`). Creation fails closed on audit:
// the bound store is opened before minting, and an audit failure
// revokes the just-created key rather than leaving an unaudited
// live credential. Revocation is the opposite asymmetry — it is
// never blocked by an audit failure (a compromised key must die
// even if its store DB is broken); the failure is logged.

/// Authorize `permission` against the resolved target store
/// (empty = primary) and require it to be a registered store.
/// Permission refusal precedes the existence answer, so a
/// branch-scoped caller cannot probe other branches.
pub(crate) async fn resolve_registered_store(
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

/// Best-effort audit into the bound store (revoke paths; creation
/// uses the fail-closed inline form in `create_key_door`).
async fn audit_key_best_effort(
    state: &AppState,
    actor: &str,
    action: &str,
    key: Option<&ApiKeyDto>,
    store_id: &str,
    revoked_count: Option<u32>,
) {
    let result = async {
        let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id)
            .map_err(|e| e.to_string())?;
        let conn = conn.lock().await;
        match (key, revoked_count) {
            (Some(key), _) => key_doors::write_key_audit(&conn, actor, action, Some(key), None),
            (None, Some(count)) => key_doors::write_revoke_all_audit(&conn, actor, store_id, count),
            (None, None) => Ok(()),
        }
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, action, "API key audit row failed; revocation stands");
    }
}

/// Door body of `local_api_create_key_scoped`.
#[allow(clippy::too_many_arguments)]
async fn create_key_door(
    state: &AppState,
    token: &str,
    name: &str,
    store_id: &str,
    preset: Option<String>,
    permissions: Option<Vec<String>>,
    never_expires: bool,
    expires_in_days: Option<u32>,
) -> Result<CreatedApiKeyDto, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let target =
        resolve_registered_store(state, &session, store_id, permissions::SETTINGS_EDIT).await?;
    // Preflight the audit home before minting (see section doc).
    let (store_conn, _path) = local_api::open_api_store_connection(&state.db_manager, &target)
        .map_err(AppError::Internal)?;
    let created = {
        let db = state.db.lock().await;
        key_doors::create_key(
            &db,
            name,
            &target,
            preset.as_deref(),
            permissions,
            never_expires,
            expires_in_days,
            &session.user_id,
            chrono::Utc::now(),
        )?
    };
    let audit = {
        let conn = store_conn.lock().await;
        key_doors::write_key_audit(
            &conn,
            &session.user_id,
            key_doors::ACTION_KEY_CREATE,
            Some(&created.key),
            None,
        )
    };
    if let Err(e) = audit {
        let db = state.db.lock().await;
        let msg = match key_doors::revoke_key(&db, &created.key.id, chrono::Utc::now()) {
            Ok(true) => format!("API key creation audit failed; key revoked: {e}"),
            Ok(false) => format!("API key creation audit failed ({e}); key already gone"),
            Err(r) => format!(
                "API key creation audit failed ({e}) and revoke failed: {r}; key {} may still be live -- revoke it manually",
                created.key.id
            ),
        };
        return Err(AppError::Internal(msg));
    }
    Ok(created)
}

/// Door body of `local_api_list_keys_scoped`.
async fn list_keys_door(
    state: &AppState,
    token: &str,
    store_id: &str,
) -> Result<Vec<ApiKeyDto>, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_READ).await?;
    let target =
        resolve_registered_store(state, &session, store_id, permissions::SETTINGS_READ).await?;
    let db = state.db.lock().await;
    key_doors::list_keys(&db, &target).map_err(AppError::from)
}

/// Door body of `local_api_revoke_key_scoped`.
async fn revoke_key_door(state: &AppState, token: &str, key_id: &str) -> Result<bool, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let key = {
        let db = state.db.lock().await;
        key_doors::get_key(&db, key_id)?
    };
    let Some(key) = key else { return Ok(false) };
    // Authorize against the bound store before mutating; no
    // existence requirement — revoking a key whose store profile
    // was deleted must stay possible.
    authorize_store_target(
        state,
        &session,
        &key.store_id,
        permissions::SETTINGS_EDIT,
        false,
    )
    .await?;
    let transitioned = {
        let db = state.db.lock().await;
        key_doors::revoke_key(&db, key_id, chrono::Utc::now())?
    };
    if transitioned {
        audit_key_best_effort(
            state,
            &session.user_id,
            key_doors::ACTION_KEY_REVOKE,
            Some(&key),
            &key.store_id,
            None,
        )
        .await;
    }
    Ok(transitioned)
}

/// Door body of `local_api_revoke_all_keys_scoped`.
async fn revoke_all_keys_door(
    state: &AppState,
    token: &str,
    store_id: &str,
) -> Result<u32, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permissions::SETTINGS_EDIT).await?;
    let target =
        resolve_registered_store(state, &session, store_id, permissions::SETTINGS_EDIT).await?;
    let count = {
        let db = state.db.lock().await;
        key_doors::revoke_all_keys(&db, &target, chrono::Utc::now())?
    };
    audit_key_best_effort(
        state,
        &session.user_id,
        key_doors::ACTION_KEY_REVOKE_ALL,
        None,
        &target,
        Some(count),
    )
    .await;
    Ok(count)
}

/// Mint a named API key bound to one store (ADR-87 D4). Exactly
/// one of `preset` (a `PRESET_NAMES` entry) or an explicit
/// `permissions` list from the mint allowlist; expiry defaults to
/// 365 days, `expires_in_days` (1..=3650) chooses a lifetime, and
/// `never_expires` is the explicit opt-out — never both. The
/// plaintext is returned exactly once — lists never carry it or
/// the hash.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn local_api_create_key_scoped(
    session_token: String,
    name: String,
    store_id: String,
    preset: Option<String>,
    permissions: Option<Vec<String>>,
    never_expires: bool,
    expires_in_days: Option<u32>,
    state: tauri::State<'_, AppState>,
) -> Result<CreatedApiKeyDto, AppError> {
    // Visible gate in the wrapper (see local_api_set_enabled_scoped).
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    create_key_door(
        &state,
        &session_token,
        &name,
        &store_id,
        preset,
        permissions,
        never_expires,
        expires_in_days,
    )
    .await
}

/// List named API keys bound to one store (metadata/prefix only).
#[tauri::command]
#[specta::specta]
pub async fn local_api_list_keys_scoped(
    session_token: String,
    store_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ApiKeyDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    list_keys_door(&state, &session_token, &store_id).await
}

/// Revoke one named API key by id; returns whether this call
/// transitioned a live key (unknown/already-revoked is `false`).
#[tauri::command]
#[specta::specta]
pub async fn local_api_revoke_key_scoped(
    session_token: String,
    key_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<bool, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    revoke_key_door(&state, &session_token, &key_id).await
}

/// Revoke every live named API key bound to one store; returns
/// how many transitioned.
#[tauri::command]
#[specta::specta]
pub async fn local_api_revoke_all_keys_scoped(
    session_token: String,
    store_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<u32, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    revoke_all_keys_door(&state, &session_token, &store_id).await
}

#[cfg(test)]
#[path = "local_api_command_tests.rs"]
mod tests;

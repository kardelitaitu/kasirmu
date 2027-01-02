//! IPC doors + lifecycle for LAN mode (ADR-88 D2/D3/D7/D10,
//! Slice 6 backend).
//!
//! LAN is a second listener beside loopback: its own toggle, bind,
//! port, TLS identity, and handle slot (`state.local_api_lan`),
//! sharing the loopback lifecycle op lock (`local_api_op`) so every
//! check-then-act transition serialises against boot, the loopback
//! toggles, and each other. A separate slot rather than
//! `LocalApiServers` because the loopback slot is manipulated
//! directly by `commands::local_api`; converting it would sweep
//! that file. Service logic (DTOs, tier mapping, boot decision,
//! status assembly, persistence) lives in
//! `kasirmu_local_api::lan_doors`; these doors gate and orchestrate.
//!
//! Gates mirror the loopback doors: `settings:read` for status,
//! `settings:edit` for mutations, plus branch scope against the
//! served store (the running handle's store, else the persisted
//! selection the next start will serve).
//!
//! Tier (D10): enabling refuses on a free/lapsed plan naming the
//! paid-plan remedy; disabling and saving a disabled config are
//! never tier-gated. Per-request enforcement is the mount's
//! provider, consulted on every request, so a downgrade lands
//! without a restart and this file never re-checks tier on reads.
//!
//! Discovery (ADR-88 D8) rides the handle: the advertiser is
//! owned by `LanApiHandle`, so boot/store-switch/rotation
//! restarts re-advertise from the persisted toggle and stops end
//! the broadcast; this file only resolves the save's toggle
//! value, passes it to the start, reconciles a same-config
//! toggle, and audits `discovery_toggled` on a persisted change.
//!
//! Store-switch and secret-rotation in `commands::local_api` call
//! `restart_lan_for_served_change` after either succeeds, under
//! the same op lock, so a running LAN listener moves onto the new
//! served store / secret (or stops with `last_error` set and the
//! failure surfaced) instead of silently serving its start-time
//! state. That holds even when loopback is stopped (D2).

use std::path::PathBuf;
use std::sync::Arc;

use crate::commands::authz::{require_permission_for_session, require_permission_for_user_scoped};
use crate::error::AppError;
use crate::local_api;
use crate::local_api::lan::{LanConfig, read_lan_settings, validate_lan_config, validate_lan_save};
use crate::local_api::lan_doors::{
    self, DbLanTierProvider, LanBootDecision, LanCertDto, LanRunningFacts, LanStatusDto,
};
use crate::local_api::{ApiKeyMount, StoreAuditSink};
use crate::state::AppState;
use kasirmu_api::lan_tier::LanTierAccess;
use kasirmu_core::permissions;

fn image_dir_for(state: &AppState) -> Result<PathBuf, AppError> {
    state
        .local_api_image_dir
        .clone()
        .map_err(AppError::Internal)
}

/// Branch-scope gate against the LAN served store under
/// `permission`. Duplicated from `commands::local_api` (private
/// there) so this sibling does not edit that file.
async fn authorize_served(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    permission: &str,
) -> Result<String, AppError> {
    let running_store = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| h.store_id.clone());
    let db = state.db.lock().await;
    let target = running_store.unwrap_or_else(|| local_api::resolve_store_id(&db));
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

/// Gate and return the store the branch check judged, so a
/// door that starts a listener can bind its start to that store
/// instead of discarding it and re-resolving at act time.
async fn gate(state: &AppState, token: &str, permission: &str) -> Result<String, AppError> {
    let session = state.resolve_session(token)?;
    require_permission_for_session(state, &session, permission).await?;
    authorize_served(state, &session, permission).await
}

async fn set_last_error(state: &AppState, error: Option<String>) {
    *state.local_api_lan_last_error.lock().await = error;
}

async fn build_status(state: &AppState) -> Result<LanStatusDto, AppError> {
    let running = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(LanRunningFacts::from);
    let last_error = state.local_api_lan_last_error.lock().await.clone();
    let db = state.db.lock().await;
    let settings = read_lan_settings(&db).map_err(AppError::Internal)?;
    let served = local_api::resolve_store_id(&db);
    Ok(lan_doors::build_status(
        &db,
        &settings,
        running.as_ref(),
        &served,
        last_error,
        chrono::Utc::now(),
    ))
}

/// `build_status` bound to the store a mutating door acted on.
/// The snapshot re-resolves the served store once no listener is
/// running, and a primary reassignment landing after the door's
/// gate (the locations door takes no lifecycle op lock) would
/// name the foreign branch now primary — its id beside the
/// persisted bind/port — to a caller only authorized on the
/// bound store. The mutation has already persisted when this
/// runs, so refusing would lie about the state just created;
/// instead `store_id` stays the store the gate judged (a running
/// handle still serves that store, so its base URL is the
/// caller's own). A later status read re-judges from scratch.
/// The loopback doors' `build_status_bound` twin.
async fn build_status_bound(state: &AppState, bound_store: &str) -> Result<LanStatusDto, AppError> {
    let mut status = build_status(state).await?;
    if status.store_id != bound_store {
        status.store_id = bound_store.to_string();
    }
    Ok(status)
}

/// Refuse whole, before any mutation, when the served store
/// moved after a door's branch gate judged `authorized_store`:
/// the non-exposing save (disable, saving a disabled config)
/// persists device intent for whichever store will serve next,
/// so acting after a primary reassignment would drive the
/// foreign branch the gate never judged. Judged on the SERVED
/// store (running handle, else persisted selection / primary),
/// so disabling a listener still serving the authorized store
/// stays legitimate after the primary moves; its returned
/// status is bound instead (`build_status_bound`). The exposing
/// starts are additionally bound in `start_lan_and_store`,
/// covering a move landing during the act itself.
async fn refuse_if_served_store_moved(
    state: &AppState,
    authorized_store: &str,
    action: &str,
) -> Result<(), AppError> {
    let running_store = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| h.store_id.clone());
    let served = match running_store {
        Some(store) => store,
        None => {
            let db = state.db.lock().await;
            local_api::resolve_store_id(&db)
        }
    };
    if served != authorized_store {
        return Err(AppError::PermissionDenied(format!(
            "the store this {action} was authorized for is no longer the served store"
        )));
    }
    Ok(())
}

/// Bind + register the LAN handle (callers hold the op lock).
/// The tier provider opens its own global-DB connection and is
/// consulted per request (D10 downgrade without restart).
/// `authorized_store` is the store a door's branch gate judged:
/// resolution here re-reads the persisted selection / primary, and
/// a primary reassignment landing between gate and start (the
/// locations door takes no lifecycle op lock) must not expose a
/// branch the gate never judged on the network listener, so a
/// moved target refuses whole before the secret is created or
/// the store opened. Boot / served-change restarts pass `None`:
/// no branch gate judged a store for them.
async fn start_lan_and_store(
    state: &AppState,
    image_dir: PathBuf,
    config: LanConfig,
    discovery: Option<bool>,
    authorized_store: Option<&str>,
) -> Result<(), AppError> {
    let (secret, store_id) = {
        let db = state.db.lock().await;
        let store_id = local_api::resolve_store_id(&db);
        if let Some(authorized) = authorized_store
            && authorized != store_id
        {
            return Err(AppError::PermissionDenied(
                "the store this LAN start was authorized for is no longer the served store".into(),
            ));
        }
        let secret = local_api::load_or_create_secret(&db).map_err(AppError::Internal)?;
        (secret, store_id)
    };
    let (api_db, api_db_path) = local_api::open_api_store_connection(&state.db_manager, &store_id)
        .map_err(AppError::Internal)?;
    let tier = DbLanTierProvider::open(&state.db_path).map_err(AppError::Internal)?;
    let handle = local_api::lan::start_lan_with_discovery(
        api_db.clone(),
        api_db_path,
        image_dir,
        secret,
        Some(Arc::new(StoreAuditSink::new(api_db, store_id.clone()))),
        ApiKeyMount::new(state.db_path.clone(), &store_id),
        config,
        Arc::new(tier),
        discovery,
    )
    .await
    .map_err(AppError::Internal)?;
    *state.local_api_lan.lock().await = Some(handle);
    Ok(())
}

/// Stop the running LAN listener (callers hold the op lock).
/// `emit_disabled` records `lan_disabled` through the handle's
/// sink BEFORE stopping — only a real disable emits; restarts and
/// rollbacks stop silently or the trail would claim the operator
/// turned LAN off mid-restart. The take is scoped to its own
/// statement so the slot guard never spans the stop await.
async fn stop_lan(state: &AppState, emit_disabled: bool) -> bool {
    let handle = state.local_api_lan.lock().await.take();
    match handle {
        Some(handle) => {
            if emit_disabled {
                handle.record_security_event(
                    "lan_disabled",
                    &format!("{}:{}", handle.bind, handle.port),
                );
            }
            handle.stop_async().await;
            true
        }
        None => false,
    }
}

/// Best-effort security event when no handle carries a sink
/// (rotate/export while stopped): construct the served store's
/// sink; failure is logged, the act stands (webhook precedent).
/// `bound_store` is the store the acting door's gate judged:
/// re-resolving here would audit the act into a foreign branch
/// that became primary after that gate, so bound callers name
/// their store instead. Unbound callers re-resolve as before.
async fn emit_security(state: &AppState, kind: &str, detail: &str, bound_store: Option<&str>) {
    let result = async {
        let store_id = match bound_store {
            Some(store) => store.to_string(),
            None => {
                let db = state.db.lock().await;
                local_api::resolve_store_id(&db)
            }
        };
        let (api_db, _) = local_api::open_api_store_connection(&state.db_manager, &store_id)?;
        let sink = StoreAuditSink::new(api_db, store_id);
        let now = chrono::Utc::now().timestamp();
        kasirmu_api::api_audit::AuditSink::record_security(
            &sink,
            &kasirmu_api::api_audit::LanSecurityEvent {
                kind: kind.to_string(),
                peer_ip: None,
                surface: "lan".to_string(),
                count: 1,
                first_at: now,
                last_at: now,
                detail: Some(detail.chars().take(256).collect()),
            },
        );
        // Short-lived sink: flush or the writer thread races
        // process/test teardown and the row can vanish.
        sink.flush().await;
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, kind, "LAN security audit row failed; act stands");
    }
}

/// Restart LAN onto the current served store/secret after a
/// store-switch or secret rotation in `commands::local_api`.
/// Callers hold the op lock; boot/update/rotate use their own
/// paths. A stopped or disabled LAN is left alone; a restart
/// failure leaves LAN down with `last_error` set and returns the
/// error — never a listener silently serving the old store.
/// `authorized_store` binds the restart to the store the caller's
/// gate judged (see `start_lan_and_store`), so a primary that
/// moved after that gate stops LAN instead of exposing the
/// foreign branch on the network listener.
pub(crate) async fn restart_lan_for_served_change(
    state: &AppState,
    authorized_store: Option<&str>,
) -> Result<(), AppError> {
    let running = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| LanConfig {
            bind: h.bind,
            port: h.port,
        });
    let Some(config) = running else {
        return Ok(());
    };
    stop_lan(state, false).await;
    let result = match image_dir_for(state) {
        Ok(image_dir) => {
            start_lan_and_store(state, image_dir, config, None, authorized_store).await
        }
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => {
            set_last_error(state, None).await;
            Ok(())
        }
        Err(e) => {
            set_last_error(state, Some(e.to_string())).await;
            Err(e)
        }
    }
}

/// Boot auto-start (callers hold the op lock): re-read persisted
/// intent + tier under the lock, apply the pure boot decision.
/// Independent of the loopback toggle (D2). Every refusal/failure
/// lands in `last_error` + the log; boot never blocks on LAN.
/// `start_lan` itself emits `lan_start_failed` / `lan_enabled`.
pub(crate) async fn boot_start_lan(state: &AppState, image_dir: PathBuf) {
    if let Some(decision) = boot_decision_for(state).await {
        apply_boot_decision(state, image_dir, decision).await;
    }
}

async fn boot_decision_for(state: &AppState) -> Option<LanBootDecision> {
    let running = state.local_api_lan.lock().await.is_some();
    let db = state.db.lock().await;
    let settings = match read_lan_settings(&db) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "LAN auto-start: cannot read LAN settings");
            set_last_error(state, Some(e)).await;
            return None;
        }
    };
    let (_, access) = lan_doors::current_tier(&db);
    let loopback_port = local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT);
    Some(lan_doors::boot_decision(
        &settings,
        access,
        running,
        loopback_port,
    ))
}

async fn apply_boot_decision(state: &AppState, image_dir: PathBuf, decision: LanBootDecision) {
    match decision {
        LanBootDecision::SkipDisabled | LanBootDecision::SkipRunning => {}
        LanBootDecision::RefuseTier(msg) | LanBootDecision::RefuseConfig(msg) => {
            tracing::warn!(error = %msg, "LAN auto-start refused");
            set_last_error(state, Some(msg)).await;
        }
        LanBootDecision::Start(config) => {
            match start_lan_and_store(state, image_dir, config, None, None).await {
                Ok(()) => set_last_error(state, None).await,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "LAN auto-start failed — fix it in Settings"
                    );
                    set_last_error(state, Some(e.to_string())).await;
                }
            }
        }
    }
}

/// Persist a LAN save; a discovery toggle change that actually
/// persisted audits `discovery_toggled` (ADR-88 D7/D8) — every
/// caller is a save success path, so a refused/rolled-back save
/// never claims a toggle happened. The audit is bound to
/// `authorized_store`, the store the save's gate judged:
/// re-resolving here would audit the toggle into a foreign
/// branch that became primary while the listener still served
/// the authorized store (the disable/same-config saves stay
/// legitimate then, and their status is bound the same way).
async fn persist_lan(
    state: &AppState,
    enabled: bool,
    bind: Option<&str>,
    port: u16,
    discovery: bool,
    toggled: bool,
    authorized_store: &str,
) -> Result<(), AppError> {
    let db = state.db.lock().await;
    lan_doors::persist_lan_settings(&db, enabled, bind, port, discovery)
        .map_err(AppError::Internal)?;
    drop(db);
    if toggled {
        let detail = if discovery { "enabled" } else { "disabled" };
        emit_security(state, "discovery_toggled", detail, Some(authorized_store)).await;
    }
    Ok(())
}

async fn status_door(state: &AppState, token: &str) -> Result<LanStatusDto, AppError> {
    status_door_with_after_gate(state, token, || {}).await
}

/// `status_door` body; `after_gate` runs in the gate-to-read
/// gap (the mutating doors' image-dir seam shape).
async fn status_door_with_after_gate(
    state: &AppState,
    token: &str,
    after_gate: impl FnOnce(),
) -> Result<LanStatusDto, AppError> {
    // Gate inside the op lock, as in update_config_door: status
    // names the served store, and a store switch landing between
    // gate and read must not leak the foreign branch now served.
    // The op lock does not cover a primary reassignment, so the
    // snapshot is additionally bound to the store the gate
    // judged: checked on the built DTO, so a reassignment
    // landing any time before the snapshot resolves the served
    // store refuses whole (a read persists nothing, so refusing
    // lies about nothing — unlike the mutating doors' bound
    // snapshot). A running listener still serving the authorized
    // store names that store and reads legitimately.
    let _op = state.local_api_op.lock().await;
    let authorized = gate(state, token, permissions::SETTINGS_READ).await?;
    after_gate();
    let status = build_status(state).await?;
    if status.store_id != authorized {
        return Err(AppError::PermissionDenied(
            "the store this LAN status was authorized for is no longer the served store".into(),
        ));
    }
    Ok(status)
}

/// Whether an enabling save names the exact config already
/// running, so it shape-checks only and never bind-tests against
/// our own listener. The bind is compared as a parsed address,
/// not text: an IPv6 ULA has many valid spellings (expanded,
/// upper-case hex) for one address, and a textual compare sent
/// those saves into `validate_lan_save`'s bind test, which
/// collided with the running listener and refused a no-change
/// save as "already in use by another process".
fn same_as_running(
    enabled: bool,
    bind: Option<&str>,
    port: u16,
    running: Option<LanConfig>,
) -> bool {
    enabled
        && running.is_some_and(|r| {
            bind.is_some_and(|b| b.trim().parse::<std::net::IpAddr>() == Ok(r.bind))
                && port == r.port
        })
}

/// Door body of `local_api_lan_update_config_scoped`.
/// `access_override` is the test seam for tier cases (the debug
/// caps policy promotes a genuine Free row, so deterministic
/// free/Plus doors inject access; production passes `None`).
async fn update_config_door(
    state: &AppState,
    token: &str,
    enabled: bool,
    bind: Option<String>,
    port: u16,
    discovery: Option<bool>,
    access_override: Option<LanTierAccess>,
) -> Result<LanStatusDto, AppError> {
    update_config_door_with_image_dir(
        state,
        token,
        enabled,
        bind,
        port,
        discovery,
        access_override,
        || image_dir_for(state),
    )
    .await
}

/// `update_config_door` body; `image_dir` resolves after the
/// gate, in the gate-to-act gap (the loopback doors' seam shape).
#[allow(clippy::too_many_arguments)]
async fn update_config_door_with_image_dir(
    state: &AppState,
    token: &str,
    enabled: bool,
    bind: Option<String>,
    port: u16,
    discovery: Option<bool>,
    access_override: Option<LanTierAccess>,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LanStatusDto, AppError> {
    // Gate INSIDE the op lock: the branch check judges the served
    // store, and a store switch (same lock) landing while this door
    // waits must not leave it authorised against the previous store
    // while it mutates the config now serving another branch.
    let _op = state.local_api_op.lock().await;
    let authorized = gate(state, token, permissions::SETTINGS_EDIT).await?;
    let image_dir = image_dir()?;
    // A disable (or saving a disabled config) persists device
    // intent for the store that will serve next: if that store
    // moved after the gate, refuse whole before persisting. An
    // exposing start is bound the same way by
    // `start_lan_and_store` below.
    refuse_if_served_store_moved(state, &authorized, "LAN save").await?;

    let (previous, loopback_port, access) = {
        let db = state.db.lock().await;
        let previous = read_lan_settings(&db).map_err(AppError::Internal)?;
        let loopback_port = local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT);
        let access = access_override.unwrap_or_else(|| lan_doors::current_tier(&db).1);
        (previous, loopback_port, access)
    };
    let running = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| LanConfig {
            bind: h.bind,
            port: h.port,
        });
    // `None` keeps the persisted toggle (back-compat for callers
    // that predate the discovery field); independence is the
    // point — neither toggle implies the other (D8).
    let discovery = discovery.unwrap_or(previous.discovery_enabled);
    let toggled = discovery != previous.discovery_enabled;
    let plan = LanSavePlan {
        bind_ref: bind.as_deref(),
        port,
        discovery,
        toggled,
        authorized: &authorized,
    };
    let (config, same_as_running) =
        validate_lan_save_plan(enabled, &plan, running, loopback_port, access)?;
    if !enabled {
        // Persist intent first, then stop: a crash between leaves
        // boot honouring "off" (loopback disable precedent).
        persist_lan(
            state,
            false,
            plan.bind_ref,
            plan.port,
            plan.discovery,
            plan.toggled,
            &authorized,
        )
        .await?;
        let was_on = previous.enabled || running.is_some();
        stop_lan(state, was_on).await;
        set_last_error(state, None).await;
        return build_status_bound(state, &authorized).await;
    }
    // INVARIANT: an enabled save yields Some(config) on both arms
    // (validate_lan_save returns None only when disabled).
    let config = config.expect("enabled save validated a config");
    apply_enabled_lan_save(state, image_dir, config, running, same_as_running, &plan).await?;
    build_status_bound(state, &authorized).await
}

struct LanSavePlan<'a> {
    bind_ref: Option<&'a str>,
    port: u16,
    discovery: bool,
    toggled: bool,
    /// Store the door's branch gate judged; every LAN start in
    /// the apply step is bound to it.
    authorized: &'a str,
}

fn validate_lan_save_plan(
    enabled: bool,
    plan: &LanSavePlan<'_>,
    running: Option<LanConfig>,
    loopback_port: u16,
    access: LanTierAccess,
) -> Result<(Option<LanConfig>, bool), AppError> {
    let bind_ref = plan.bind_ref;
    let port = plan.port;
    // Validate BEFORE persist/start; a refusal changes nothing.
    // Enabling onto the exact config already running shape-checks
    // only — a bind test would collide with our own listener.
    let same_as_running = same_as_running(enabled, bind_ref, port, running);
    // Shape first, then tier, then the bind test: a free plan
    // hears the tier remedy, not a bind probe result, and no
    // socket is touched for a save that will refuse anyway.
    if enabled {
        validate_lan_config(bind_ref.unwrap_or_default(), port, loopback_port)
            .map_err(AppError::Invalid)?;
        if access == LanTierAccess::NoAccess {
            return Err(AppError::Invalid(
                lan_doors::tier_refusal(access).unwrap_or_else(|| "LAN tier refusal".into()),
            ));
        }
    }
    let config = if same_as_running {
        Some(
            validate_lan_config(bind_ref.unwrap_or_default(), port, loopback_port)
                .map_err(AppError::Invalid)?,
        )
    } else {
        validate_lan_save(enabled, bind_ref, port, loopback_port).map_err(AppError::Invalid)?
    };
    Ok((config, same_as_running))
}

async fn apply_enabled_lan_save(
    state: &AppState,
    image_dir: PathBuf,
    config: LanConfig,
    running: Option<LanConfig>,
    same_as_running: bool,
    plan: &LanSavePlan<'_>,
) -> Result<(), AppError> {
    if same_as_running {
        persist_lan(
            state,
            true,
            plan.bind_ref,
            plan.port,
            plan.discovery,
            plan.toggled,
            plan.authorized,
        )
        .await?;
        if let Some(handle) = state.local_api_lan.lock().await.as_ref() {
            handle.set_discovery_enabled(plan.discovery);
        }
        set_last_error(state, None).await;
        return Ok(());
    }

    match running {
        None => {
            // Start before persist (loopback enable precedent): a
            // failed start persists nothing, so boot never inherits
            // an enabled config that has never bound.
            if let Err(e) = start_lan_and_store(
                state,
                image_dir,
                config,
                Some(plan.discovery),
                Some(plan.authorized),
            )
            .await
            {
                set_last_error(state, Some(e.to_string())).await;
                return Err(e);
            }
            if let Err(e) = persist_lan(
                state,
                true,
                plan.bind_ref,
                plan.port,
                plan.discovery,
                plan.toggled,
                plan.authorized,
            )
            .await
            {
                stop_lan(state, false).await;
                return Err(e);
            }
            set_last_error(state, None).await;
        }
        Some(old) => {
            // Restart LAN only; loopback untouched. Failure rolls
            // back to the old config/handle and surfaces the
            // ORIGINAL error; settings never moved.
            stop_lan(state, false).await;
            match start_lan_and_store(
                state,
                image_dir.clone(),
                config,
                Some(plan.discovery),
                Some(plan.authorized),
            )
            .await
            {
                Ok(()) => {
                    if let Err(e) = persist_lan(
                        state,
                        true,
                        plan.bind_ref,
                        plan.port,
                        plan.discovery,
                        plan.toggled,
                        plan.authorized,
                    )
                    .await
                    {
                        // New listener up, settings stale: roll
                        // back to the persisted config's listener.
                        stop_lan(state, false).await;
                        let _ =
                            start_lan_and_store(state, image_dir, old, None, Some(plan.authorized))
                                .await;
                        return Err(e);
                    }
                    set_last_error(state, None).await;
                }
                Err(original) => {
                    match start_lan_and_store(state, image_dir, old, None, Some(plan.authorized))
                        .await
                    {
                        Ok(()) => {
                            return Err(AppError::Internal(format!(
                                "{original} (previous LAN listener restored)"
                            )));
                        }
                        Err(rollback) => {
                            let msg = format!(
                                "{original} (rollback also failed: {rollback}; LAN is stopped)"
                            );
                            set_last_error(state, Some(msg.clone())).await;
                            return Err(AppError::Internal(msg));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Door body of `local_api_lan_rotate_identity_scoped`.
/// Rollback semantics: running + restart failure restores the
/// previous identity rows and listener, original error surfaced;
/// enabled-but-stopped rotates then attempts start as the remedy
/// (failure keeps the new identity, `last_error` set); disabled
/// rotates only. Tier never gates rotation — it is the identity
/// remedy, not an enable.
async fn rotate_identity_door(state: &AppState, token: &str) -> Result<LanStatusDto, AppError> {
    rotate_identity_door_with_image_dir(state, token, || image_dir_for(state)).await
}

/// `rotate_identity_door` body; `image_dir` resolves after the
/// gate, in the gate-to-act gap (the update door's seam shape).
async fn rotate_identity_door_with_image_dir(
    state: &AppState,
    token: &str,
    image_dir: impl FnOnce() -> Result<PathBuf, AppError>,
) -> Result<LanStatusDto, AppError> {
    // Gate inside the op lock, as in update_config_door: the branch
    // check must judge the store served when the door acts.
    let _op = state.local_api_op.lock().await;
    let authorized = gate(state, token, permissions::SETTINGS_EDIT).await?;
    let image_dir = image_dir()?;

    let (settings, loopback_port) = {
        let db = state.db.lock().await;
        // Refuse whole, before stopping the listener or rotating
        // the certificate, when the served store moved after the
        // gate judged it (a primary reassignment takes no
        // lifecycle op lock): every restart below re-resolves the
        // served store, so acting now would expose — and rotate
        // the identity of — a branch the gate never judged. The
        // starts are additionally bound to `authorized`, covering
        // a move landing during the rotation itself.
        if local_api::resolve_store_id(&db) != authorized {
            return Err(AppError::PermissionDenied(
                "the store this LAN rotation was authorized for is no longer the served store"
                    .into(),
            ));
        }
        (
            read_lan_settings(&db).map_err(AppError::Internal)?,
            local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT),
        )
    };
    let Some(bind) = settings.bind.as_deref() else {
        return Err(AppError::Invalid(
            "no LAN bind address is stored; enter and save the bind address before rotating the certificate"
                .into(),
        ));
    };
    let config =
        validate_lan_config(bind, settings.port, loopback_port).map_err(AppError::Invalid)?;
    let running = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| LanConfig {
            bind: h.bind,
            port: h.port,
        });

    let snapshot = {
        let db = state.db.lock().await;
        lan_doors::snapshot_identity_rows(&db).map_err(AppError::Internal)?
    };
    if running.is_some() {
        stop_lan(state, false).await;
    }
    // Rotate under the settings lock, but release it before any
    // restart: start_lan_and_store takes the same lock, and tokio's
    // mutex is not reentrant. Holding it across the restore below
    // deadlocked every rotation that failed while LAN was running.
    let rotated = {
        let db = state.db.lock().await;
        local_api::tls_identity::rotate_identity(&db, config.bind)
    };
    let identity = match rotated {
        Ok(identity) => identity,
        Err(e) => {
            // Rotation refused without touching rows; restore the
            // listener we stopped, if any.
            if let Some(old) = running {
                let _ = start_lan_and_store(state, image_dir, old, None, Some(&authorized)).await;
            }
            return Err(AppError::Invalid(e.to_string()));
        }
    };
    emit_security(
        state,
        "cert_rotated",
        &identity.fingerprint_sha256(),
        Some(&authorized),
    )
    .await;

    if let Some(old) = running {
        if let Err(original) =
            start_lan_and_store(state, image_dir.clone(), old, None, Some(&authorized)).await
        {
            // Roll back identity + listener to the pinned pair.
            let restored = {
                let db = state.db.lock().await;
                lan_doors::restore_identity_rows(&db, &snapshot)
            };
            match restored {
                Ok(()) => match start_lan_and_store(state, image_dir, old, None, Some(&authorized))
                    .await
                {
                    Ok(()) => {
                        return Err(AppError::Internal(format!(
                            "{original} (previous certificate and LAN listener restored)"
                        )));
                    }
                    Err(rollback) => {
                        let msg = format!(
                            "{original} (rollback restart also failed: {rollback}; LAN is stopped)"
                        );
                        set_last_error(state, Some(msg.clone())).await;
                        return Err(AppError::Internal(msg));
                    }
                },
                Err(restore_err) => {
                    let msg = format!(
                        "{original} (restoring the previous certificate also failed: {restore_err}; LAN is stopped)"
                    );
                    set_last_error(state, Some(msg.clone())).await;
                    return Err(AppError::Internal(msg));
                }
            }
        }
        set_last_error(state, None).await;
    } else if settings.enabled {
        // Enabled but down (e.g. expired cert refused boot):
        // rotation is the remedy, so attempt the start now.
        match start_lan_and_store(state, image_dir, config, None, Some(&authorized)).await {
            Ok(()) => set_last_error(state, None).await,
            Err(e) => {
                set_last_error(state, Some(e.to_string())).await;
                return Err(e);
            }
        }
    }
    build_status_bound(state, &authorized).await
}

/// Door body of `local_api_lan_export_cert_scoped`. Pinned
/// generation behaviour: an existing identity exports as-is (even
/// expired — the DTO carries expiry for the panel to warn); no
/// identity + a valid stored bind generates one (`cert_generated`
/// emitted) so pairing material exists before first enable; no
/// identity + no bind refuses naming the remedy; a corrupt
/// identity refuses naming rotation, never silently regenerates.
async fn export_cert_door(state: &AppState, token: &str) -> Result<LanCertDto, AppError> {
    export_cert_door_with_after_gate(state, token, || {}).await
}

/// `export_cert_door` body; `after_gate` runs in the
/// gate-to-act gap (the mutating doors' image-dir seam shape).
async fn export_cert_door_with_after_gate(
    state: &AppState,
    token: &str,
    after_gate: impl FnOnce(),
) -> Result<LanCertDto, AppError> {
    // Gate inside the op lock, as in update_config_door: the branch
    // check must judge the store served when the door acts. The
    // op lock does not cover a primary reassignment, so the act
    // is bound to the store the gate judged: the served-store
    // check, the identity peek, and any generation run under one
    // DB lock, so a reassignment landing after the gate refuses
    // whole before the pairing identity is generated for — or
    // disclosed while serving — a branch the gate never judged.
    // Judged on the SERVED store (running handle, else persisted
    // selection / primary), so exporting while a listener still
    // serves the authorized store stays legitimate after the
    // primary moves. The generation audit is bound to the same
    // store instead of re-resolving into the foreign branch.
    let _op = state.local_api_op.lock().await;
    let authorized = gate(state, token, permissions::SETTINGS_EDIT).await?;
    after_gate();
    let running_store = state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| h.store_id.clone());
    let identity = {
        let db = state.db.lock().await;
        let served = running_store.unwrap_or_else(|| local_api::resolve_store_id(&db));
        if served != authorized {
            return Err(AppError::PermissionDenied(
                "the store this LAN certificate export was authorized for is no longer the served store"
                    .into(),
            ));
        }
        let settings = read_lan_settings(&db).map_err(AppError::Internal)?;
        let loopback_port = local_api::resolve_port(&db).unwrap_or(local_api::DEFAULT_PORT);
        if let Some(existing) = local_api::tls_identity::peek_identity(&db)
            .map_err(|e| AppError::Invalid(e.to_string()))?
        {
            return Ok(LanCertDto::from(&existing));
        }
        let Some(bind) = settings.bind.as_deref() else {
            return Err(AppError::Invalid(
                "no LAN certificate exists yet and no bind address is stored; enter and save the bind address first"
                    .into(),
            ));
        };
        let config =
            validate_lan_config(bind, settings.port, loopback_port).map_err(AppError::Invalid)?;
        local_api::tls_identity::load_or_create_identity(&db, config.bind)
            .map_err(|e| AppError::Invalid(e.to_string()))?
    };
    emit_security(
        state,
        "cert_generated",
        &identity.fingerprint_sha256(),
        Some(&authorized),
    )
    .await;
    Ok(LanCertDto::from(&identity))
}

/// LAN status: persisted intent (LAN + discovery), running
/// state, discovery advertising state/error, bind/port,
/// suggested bind (never auto-adopted), fingerprint + cert expiry
/// (null/`none` before an identity exists — a status read never
/// generates one), last start error, and tier state/refusal.
#[tauri::command]
#[specta::specta]
pub async fn local_api_lan_status_scoped(
    session_token: String,
    state: tauri::State<'_, AppState>,
) -> Result<LanStatusDto, AppError> {
    // Visible gate in the wrapper (registration sweep reads it);
    // the door re-gates.
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    }
    status_door(&state, &session_token).await
}

/// Save LAN config `{enabled, bind, port, discoveryEnabled}`:
/// validated (bind-test when enabling) and tier-gated at enable
/// before anything persists; starts/stops/restarts LAN only,
/// rolling back on restart failure. Disabling emits
/// `lan_disabled`. `discoveryEnabled: null` keeps the persisted
/// discovery toggle (ADR-88 D8, independent of `enabled`).
#[tauri::command]
#[specta::specta]
pub async fn local_api_lan_update_config_scoped(
    session_token: String,
    enabled: bool,
    bind: Option<String>,
    port: u16,
    discovery_enabled: Option<bool>,
    state: tauri::State<'_, AppState>,
) -> Result<LanStatusDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    update_config_door(
        &state,
        &session_token,
        enabled,
        bind,
        port,
        discovery_enabled,
        None,
    )
    .await
}

/// Rotate the LAN TLS identity; restarts LAN if running with
/// rollback to the previous certificate/listener on failure.
/// Emits `cert_rotated`; returns the new status/fingerprint.
#[tauri::command]
#[specta::specta]
pub async fn local_api_lan_rotate_identity_scoped(
    session_token: String,
    state: tauri::State<'_, AppState>,
) -> Result<LanStatusDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    rotate_identity_door(&state, &session_token).await
}

/// Export the LAN certificate PEM + fingerprint for pairing.
/// Generates the identity only when a valid bind is stored.
#[tauri::command]
#[specta::specta]
pub async fn local_api_lan_export_cert_scoped(
    session_token: String,
    state: tauri::State<'_, AppState>,
) -> Result<LanCertDto, AppError> {
    {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    export_cert_door(&state, &session_token).await
}

#[cfg(test)]
#[path = "local_api_lan_tests.rs"]
mod tests;

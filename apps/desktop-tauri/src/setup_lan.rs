//! LAN phases for the desktop shell: multi-terminal event forwarding and the
//! kds-sync queue provider that drains over the store LAN.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Terminal identity
//! comes from the device_id lookup performed by `lan_server`; this module only
//! starts the forwarders once state exists.

use crate::state::AppState;
use foundation::identity::{crdt_batch_belongs_to_store, validate_optional_identity_exact};
use tauri::{Emitter, Manager};

/// The lease provider handed to the LAN forwarder: current time, then the
/// tracker's live leases.
///
/// Split out of `configure` so the provider can be driven without starting a
/// listener: the closure is only ever invoked from inside the accept task.
/// Build the LAN uplink handler from the pieces it needs, so the wiring can be
/// driven without starting a listener.
///
/// The closure only ever ran inside the forwarder's peer task: it named the
/// emit/broadcast callbacks, assembled the [`UplinkContext`] and called
/// [`apply_uplink_message`]. Nothing about that needs the accept loop.
pub(crate) fn uplink_handler_from<R: tauri::Runtime>(
    app_handle: tauri::AppHandle<R>,
    db_manager: std::sync::Arc<platform_core::StoreDatabaseManager>,
    kds_cache: std::sync::Arc<std::sync::RwLock<kasirmu_lan::KdsQueueSnapshot>>,
    table_leases: std::sync::Arc<std::sync::RwLock<kasirmu_lan::TableLeaseTracker>>,
    forwarder_handle: kasirmu_lan::LanForwarderHandle,
) -> crate::lan_server::UplinkHandler {
    std::sync::Arc::new(move |raw_msg: String| {
        let emit_kds_changed = || crate::ipc_specta::emit_kds_orders_changed(&app_handle);
        let emit = |name: &str, payload: serde_json::Value| {
            let _ = app_handle.emit(name, payload);
        };
        let broadcast = |msg: String| forwarder_handle.broadcast(msg);
        let ctx = UplinkContext {
            db_manager: &db_manager,
            kds_cache: &kds_cache,
            table_leases: &table_leases,
            broadcast: &broadcast,
            emit: &emit,
            emit_kds_changed: &emit_kds_changed,
        };
        apply_uplink_message(&raw_msg, &ctx);
    })
}

pub(crate) fn table_lease_provider_from(
    tracker: std::sync::Arc<std::sync::RwLock<kasirmu_lan::TableLeaseTracker>>,
) -> crate::lan_server::TableLeaseProvider {
    std::sync::Arc::new(move || {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        active_table_leases(&tracker, now_ms)
    })
}

/// The first-seen-peer callback handed to the LAN forwarder: persist an
/// unpinned device key as a pending peer, on the global DB lock.
///
/// Split out of `configure` for the same reason as the lease provider — the
/// callback lives inside the handshake, so nothing could invoke it.
pub(crate) fn enrolment_callback_for(
    db: std::sync::Arc<tokio::sync::Mutex<rusqlite::Connection>>,
) -> std::sync::Arc<dyn Fn(String, String) + Send + Sync> {
    std::sync::Arc::new(move |key_hex: String, peer_addr: String| {
        let db = db.clone();
        tokio::spawn(async move {
            let conn = db.lock().await;
            record_pending_lan_peer(&conn, &key_hex, &peer_addr, unix_now_secs());
        });
    })
}

/// Terminal identity for the kds-sync discovery payload.
///
/// The payload is built once at startup and served for the whole
/// session, so a single `try_lock()` that loses to a momentary holder
/// baked an EMPTY `restaurant_pos_id` into every discovery response:
/// a registered terminal became indistinguishable from an unregistered
/// one (whose identity genuinely is empty) until restart, with
/// nothing logged. Retry briefly -- the same bounded pattern the
/// kernel-lock registration below uses -- and only then fall back,
/// loudly.
fn discovery_terminal_id(
    terminal_id: &tokio::sync::Mutex<Option<String>>,
    attempts: usize,
    delay: std::time::Duration,
) -> String {
    for attempt in 0..attempts.max(1) {
        if let Ok(guard) = terminal_id.try_lock() {
            return guard.clone().unwrap_or_default();
        }
        if attempt + 1 < attempts {
            std::thread::sleep(delay);
        }
    }
    tracing::warn!(
        "terminal_id lock contended at LAN setup; discovery payload carries an empty \
         POS identity for this session"
    );
    String::new()
}

pub(crate) fn configure<R: tauri::Runtime>(
    app: &mut tauri::App<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    // ── LAN event forwarder ────────────────────────────────────
    // Read LAN server config from the settings table (C-4).
    // Default: loopback-only, no PSK. External bind requires
    // both lan_server.bind="0.0.0.0" AND a non-empty lan_server.psk.
    let (lan_bind_addr, lan_psk, lan_psk_v2) = {
        let state = app.state::<AppState>();
        let db = state.db.blocking_lock();
        // Keep the read result whole: flattening a failed read into
        // "unset" (the old unwrap_or(None)) fell back to loopback
        // with nothing logged, so an operator-configured external
        // bind silently stopped serving LAN peers and a database
        // read failure was indistinguishable from never setting the
        // bind. Resolved below, once the PSK verdict is known, via
        // resolve_lan_bind_read -- fail-closed like the unreadable
        // PSK arm, but loud.
        let bind_read = kasirmu_core::Settings::get(&db, "lan_server.bind");
        // Read through the TYPED getter, not a raw Settings::get.
        // `set_lan_server_psk` (platform/core/src/settings/typed.rs)
        // encrypts at rest, so a raw read would hand the forwarder
        // base64 ciphertext where it expects the PSK bytes.
        //
        // `get_lan_server_psk` is deliberately the *tolerant* form:
        // decrypt-or-passthrough. That tolerance exists so an install
        // that saved a plaintext PSK before this line changed keeps
        // working — it is NOT evidence that the stored value is
        // encrypted. A plaintext credential stays readable as
        // plaintext here, indefinitely and silently; do not read this
        // call as an at-rest guarantee for this key.
        // A decrypt failure is NOT the same as "no PSK set": the first
        // means the stored value is corrupt or written by another
        // install, and `decrypt_or_fail_closed` refuses to hand it back
        // as a credential. Swallowing that Err into `None` would degrade
        // an integrity failure into "unconfigured", which is the silent
        // path the fail-closed getter exists to prevent. Treated the same
        // way as an absent PSK -- external bind refused -- but LOUDLY,
        // because the operator must know the value is unreadable rather
        // than simply unset.
        // LAN-PSK-BLANK-01: the tablet classifies this same setting through
        // `Settings::lan_psk_state`, so the server must too — otherwise a
        // whitespace-only key counts as protection here and as "not configured"
        // there, and an external bind stays up behind a blank password.
        let psk = match platform_core::settings::Settings::lan_psk_state(&db) {
            platform_core::settings::LanPskState::Set(v) => Some(v),
            platform_core::settings::LanPskState::Unset => None,
            platform_core::settings::LanPskState::Unreadable => {
                tracing::error!(
                    "lan_server.psk exists but could not be decrypted; treating it as unset and \
                     refusing any external bind"
                );
                None
            }
        };
        // noise-psk-v2 (M6): derive the Argon2id key once at startup from the
        // store's persisted salt and hold this device's own static key. Both
        // live in one sealed setting (see load_or_create_psk_v2), never as
        // plaintext, and the Argon2id key is never re-derived per handshake.
        // PSK required even on loopback (owner ruling 2026-12-26): a
        // plain loopback session gave any local process full read of
        // events/snapshots plus uplink under a self-asserted device_id.
        // No own terminal dials loopback (the tablet is a LAN peer and
        // already needs the operator PSK for an external bind), so when
        // no operator PSK is set we auto-provision a random loopback
        // passphrase sealed in its own setting — no UX step, and it
        // never enables an external bind (the bind guard above already
        // fell back to 127.0.0.1 without an operator PSK). If material
        // cannot be provisioned the forwarder fails closed
        // (with_require_psk), never plain.
        let psk_v2 = match psk.as_deref() {
            Some(passphrase) => load_or_create_psk_v2(&db, passphrase),
            None => load_or_create_loopback_psk_v2(&db),
        };
        let (lan_bind_addr, bind_read_error) = resolve_lan_bind_read(bind_read, psk.is_some());
        if let Some(error) = bind_read_error {
            tracing::error!(
                error = %error,
                "lan_server.bind could not be read; treating it as unset and \
                 refusing any external bind"
            );
        }
        (lan_bind_addr, psk, psk_v2)
    };
    // ── kds-sync: discovery payload + live queue provider ──────
    // The discovery response identifies this POS terminal to
    // connecting KDS peers. `devices` stays empty for now —
    // enrolment propagation over LAN is a known residual (see
    // done-todo-kds-agents-2.md, "App wiring — 13-09-26").
    // The queue provider answers a reconnecting peer's
    // `{"op":"discover","want_queue":true}` from the in-memory
    // snapshot that `commands/kds.rs` keeps fresh after every
    // transition: it runs synchronously inside the per-peer
    // accept task, so it only ever takes the cheap `std` read
    // lock and never touches the async DB mutex.
    let (kds_discovery_json, kds_queue_provider, table_provider, table_lease_provider) = {
        let state = app.state::<AppState>();
        let restaurant_pos_id =
            discovery_terminal_id(&state.terminal_id, 10, std::time::Duration::from_millis(10));
        let discover = crate::lan_server::KdsDiscoverResponse {
            restaurant_pos_id,
            devices: Vec::new(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            // v2 only: v1 serving was removed 2026-12-26.
            transports: vec!["noise-psk-v2".into()],
            active_queue: None,
            table_states: None,
            active_leases: None,
        };
        let json = serde_json::to_string(&discover).unwrap_or_else(|e| {
            tracing::warn!(
                error = %e,
                "kds-sync discovery payload failed to serialise"
            );
            "{}".to_string()
        });
        let cache = state.kds_queue_cache.clone();
        let provider: crate::lan_server::KdsQueueProvider =
            std::sync::Arc::new(move || kds_queue_snapshot(&cache));
        let table_db_manager = state.db_manager.clone();
        let table_provider: crate::lan_server::TableStateProvider =
            std::sync::Arc::new(move || collect_table_states(&table_db_manager));
        let lease_tracker = state.table_lease_tracker.clone();
        let table_lease_provider = table_lease_provider_from(lease_tracker);
        (json, provider, table_provider, table_lease_provider)
    };
    let mut forwarder = crate::lan_server::LanEventForwarder::new(lan_bind_addr, lan_psk)
        .with_require_psk(true)
        .with_discovery(kds_discovery_json)
        .with_kds_queue(kds_queue_provider)
        .with_table_provider(table_provider)
        .with_table_leases(table_lease_provider);
    if let Some(psk_v2) = lan_psk_v2 {
        forwarder = forwarder.with_psk_v2(psk_v2);
    }
    // Pin enrolment: the accept path reports each first-seen unpinned
    // device key once; persist it as pending so an operator can
    // approve/reject it through the lan_peers doors instead of
    // copying a key out of the log. The callback runs in the peer
    // task, so persistence spawns onto the global DB lock rather
    // than blocking the handshake. A pinned key is never reported,
    // and a refused (unpinned, enrolment closed) key still is: that
    // is how a new terminal enrols without reopening enrolment.
    let enrolment_db = app.state::<AppState>().db.clone();
    let forwarder = forwarder.with_first_seen_peer_callback(enrolment_callback_for(enrolment_db));
    let handle = forwarder.handle();

    let uplink_db_manager = app.state::<AppState>().db_manager.clone();
    let uplink_app_handle = app.handle().clone();
    let uplink_kds_cache = app.state::<AppState>().kds_queue_cache.clone();
    let uplink_table_leases = app.state::<AppState>().table_lease_tracker.clone();
    let uplink_forwarder_handle = handle.clone();

    let uplink_handler = uplink_handler_from(
        app.handle().clone(),
        std::sync::Arc::new(uplink_db_manager),
        uplink_kds_cache,
        uplink_table_leases,
        uplink_forwarder_handle,
    );
    let forwarder = forwarder.with_uplink_handler(uplink_handler);
    platform_startup::spawn_daemon("LAN event forwarder", forwarder.run());

    // Subscribe event bus handlers for LAN forwarding.
    // .setup() is synchronous, so we can't use .await.
    // A single try_lock() could silently skip LAN handler
    // registration if the kernel lock is momentarily held
    // during startup. Use a bounded retry loop to give the
    // lock holder time to finish without risking a deadlock.
    const LAN_LOCK_RETRIES: usize = 10;
    {
        let state = app.state::<AppState>();
        let mut registered = false;
        for _ in 0..LAN_LOCK_RETRIES {
            if let Ok(kernel) = state.kernel.try_lock() {
                let bus = kernel.event_bus();
                bus.subscribe("sale.completed", Box::new(handle.sale_completed_handler()));
                bus.subscribe(
                    "order.course_fired",
                    Box::new(handle.course_fired_handler()),
                );
                // kds-sync: forwards the four `kds.*` transitions
                // published by commands/kds.rs to LAN KDS peers,
                // station-filtered per peer subscription.
                bus.subscribe("kds.sync", Box::new(handle.kds_sync_handler()));
                // table-sync: forwards table status changes across LAN peers.
                bus.subscribe("table.sync", Box::new(handle.table_sync_handler()));
                // crdt-sync: forwards offline mutation deltas across LAN peers.
                bus.subscribe("crdt.sync", Box::new(handle.crdt_sync_handler()));
                tracing::info!(
                    "LAN event forwarder handlers registered for sale.completed, order.course_fired, kds.sync, table.sync, and crdt.sync"
                );
                registered = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !registered {
            tracing::warn!(
                "kernel lock contended after 100ms, LAN handlers not registered — \
                         LAN event forwarding disabled for this session"
            );
        }
    }

    Ok(())
}

/// The side effects an uplink frame can reach, minus the socket.
///
/// Extracted from configure() (2026-12-30) so the frame arms -- the largest
/// body of business rules in this module -- can be driven from a test
/// without a live peer. Every effect is a closure, so a test asserts on what
/// the arm decided instead of observing it over the wire, and the production
/// wiring stays the only place that knows about Tauri.
pub(crate) struct UplinkContext<'a> {
    /// Open store databases; every frame fans out over these.
    pub db_manager: &'a platform_core::StoreDatabaseManager,
    /// KDS queue snapshot cache, rebuilt after a KDS frame lands.
    pub kds_cache: &'a std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
    /// Table-lease tracker, mutated by lease and claim frames.
    pub table_leases: &'a std::sync::RwLock<crate::lan_server::TableLeaseTracker>,
    /// Re-broadcast a frame to the other connected peers.
    pub broadcast: &'a dyn Fn(String),
    /// Emit a named UI event with a JSON payload.
    pub emit: &'a dyn Fn(&str, serde_json::Value),
    /// Announce that the KDS board changed.
    pub emit_kds_changed: &'a dyn Fn(),
}

/// Apply one uplink frame from a peer to the open stores and the UI.
///
/// A frame is re-broadcast to the other peers FIRST, except the table-lease
/// and table-claim frames: those wait for their verdict below, because
/// re-broadcasting first announced refused acquires and foreign releases to
/// every peer, and a peer whose replica had not seen the holder accepted the
/// refused terminal as holder. An implausible claim likewise propagated as a
/// handover request naming no table and no requester.
///
/// Each arm announces only what LANDED: the emits used to be unconditional,
/// so a foreign-tenant CRDT batch, a batch every store failed to apply, a
/// refused recall/bump, an unknown or stale table, and a frame received with
/// no store open all told the UI that something had changed when nothing had.
pub(crate) fn apply_uplink_message(raw_msg: &str, ctx: &UplinkContext<'_>) {
    if !uplink_rebroadcast_deferred(raw_msg) {
        (ctx.broadcast)(raw_msg.to_string());
    }

    let trimmed = raw_msg.trim();
    if trimmed.starts_with(crate::lan_server::KDS_EVENT_TAG_PREFIX) {
        if let Ok(event) = serde_json::from_str::<crate::lan_server::KdsSyncEvent>(trimmed) {
            // A KDS frame names a ticket (and, for a bump, a line) but
            // no store, so an identity two open stores both hold is
            // ambiguous: fanning the frame out to every store let one
            // store's peer move the other store's ticket too -- the
            // same ambiguity the snapshot rebuild below refuses whole
            // and table status refuses by moving neither copy. An
            // ambiguous identity moves neither row; a uniquely held
            // one applies to its holder only. A store that cannot be
            // read withholds only itself, matching table status.
            let holders = kds_event_holders(ctx.db_manager, &event);
            let mut outcomes = Vec::new();
            if holders.len() > 1 {
                tracing::warn!(
                    holders = holders.len(),
                    "refusing a replicated KDS event: the ticket id is claimed by two stores and the frame names no store"
                );
                outcomes.push(KdsStoreOutcome::NotApplied);
            } else if let Some(store_id) = holders.first()
                && let Ok(conn) = ctx.db_manager.open_store(store_id)
                && let Ok(db) = conn.lock()
            {
                outcomes.push(apply_uplink_kds_event(&db, &event));
            }

            // A partial rebuild must never replace the cache: one unreadable
            // store would wipe its tickets for every reconnecting KDS peer,
            // so any per-store failure preserves the previous snapshot,
            // matching commands/kds.rs. A genuinely empty queue from
            // fully-read stores still clears it.
            let per_store: Vec<_> = ctx
                .db_manager
                .open_store_ids()
                .into_iter()
                .map(|store_id| {
                    let conn = ctx
                        .db_manager
                        .open_store(&store_id)
                        .map_err(|e| format!("store {store_id}: {e:?}"))?;
                    let db = conn
                        .lock()
                        .map_err(|_| format!("store {store_id}: db lock poisoned"))?;
                    collect_kds_tickets(&db).map_err(|e| format!("store {store_id}: {e}"))
                })
                .collect();
            apply_kds_snapshot_rebuild(ctx.kds_cache, per_store);

            // Announce only what landed, like the CRDT, lease, and
            // table-status arms (and the mobile KDS gate): a refused
            // recall/bump, a ready the forward-only machine absorbed, a
            // placed echo this shell does not ingest, and a frame received
            // with no store open all announced a board change that never
            // landed.
            if kds_event_should_announce(outcomes) {
                (ctx.emit_kds_changed)();
            }
        }
    } else if trimmed.starts_with(crate::lan_server::CRDT_EVENT_TAG_PREFIX) {
        if let Ok(event) = serde_json::from_str::<crate::lan_server::CrdtSyncEvent>(trimmed) {
            match event {
                crate::lan_server::CrdtSyncEvent::DeltaBroadcast(delta) => {
                    // One batch belongs to one store: applying it to every
                    // open store let store A's deltas land in store B and
                    // carried the wire's tenant into B's outbox. Judge
                    // EVERY item, not just the first: apply_crdt_delta_batch
                    // inserts the whole batch into the store's outbox, so a
                    // batch led by this store's item (or a blank one)
                    // smuggled another tenant's mutations in behind it.
                    let mut outcomes = Vec::new();
                    for store_id in ctx.db_manager.open_store_ids() {
                        if let Ok(conn) = ctx.db_manager.open_store(&store_id)
                            && let Ok(db) = conn.lock()
                        {
                            // An unreadable stamp refuses the batch:
                            // flattening the read error to "unstamped"
                            // applied a foreign tenant's batch under
                            // the legacy rule (see the helper below).
                            let belongs = match crdt_batch_belongs_or_refuse(
                                kasirmu_core::Settings::get(&db, "license.tenant_id"),
                                delta.batch.iter().map(|item| item.tenant_id.as_str()),
                            ) {
                                Ok(belongs) => belongs,
                                Err(e) => {
                                    tracing::warn!(
                                        error = %e,
                                        store = %store_id,
                                        "refusing a replicated CRDT delta batch: this store's tenant stamp could not be read"
                                    );
                                    outcomes.push(CrdtStoreOutcome::ApplyFailed);
                                    continue;
                                }
                            };
                            if !belongs {
                                tracing::debug!(
                                    store = %store_id,
                                    "skipping a replicated CRDT delta for another tenant"
                                );
                                outcomes.push(CrdtStoreOutcome::ForeignTenant);
                                continue;
                            }
                            // One transaction per store, integer priority
                            // tier, and a failed write is reported rather
                            // than dropped.
                            let store = kasirmu_core::db::Store::new(&db);
                            match store.apply_crdt_delta_batch(&delta.batch) {
                                // The count is rows actually inserted:
                                // a replay (INSERT OR IGNORE) and an
                                // empty batch both insert 0, so
                                // discarding it announced a replication
                                // that landed nothing new.
                                Ok(0) => outcomes.push(CrdtStoreOutcome::AlreadyHeld),
                                Ok(_) => outcomes.push(CrdtStoreOutcome::Applied),
                                Err(e) => {
                                    tracing::warn!(
                                        error = %e,
                                        store = %store_id,
                                        "failed to apply a replicated CRDT delta batch"
                                    );
                                    outcomes.push(CrdtStoreOutcome::ApplyFailed);
                                }
                            }
                        }
                    }
                    if crdt_delta_should_announce(outcomes) {
                        (ctx.emit)(
                            "sync:crdt-delta-received",
                            serde_json::to_value(&delta).unwrap_or_default(),
                        );
                    }
                }
            }
        }
    } else if trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX) {
        if let Ok(event) = serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed) {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            match &event {
                crate::lan_server::TableSyncEvent::LockAcquired(_) => {
                    if let Some(TableLeaseAnnouncement::Acquired(lock)) =
                        apply_uplink_table_lease(ctx.table_leases, &event, now_ms)
                    {
                        // Re-broadcast the grant that landed, not the
                        // raw wire frame: the wire ttl may be the
                        // unclamped value try_acquire refused to
                        // install and its label the garbled one
                        // cleaned above, so forwarding it verbatim
                        // told peers a lease this terminal does not
                        // hold. Same landed value the UI emit carries.
                        if let Ok(frame) = serde_json::to_string(
                            &crate::lan_server::TableSyncEvent::LockAcquired(lock.clone()),
                        ) {
                            (ctx.broadcast)(frame);
                        }
                        (ctx.emit)(
                            "tables:lock-acquired",
                            serde_json::to_value(&lock).unwrap_or(serde_json::Value::Null),
                        );
                    }
                }
                crate::lan_server::TableSyncEvent::LockReleased(_) => {
                    if let Some(TableLeaseAnnouncement::Released(rel)) =
                        apply_uplink_table_lease(ctx.table_leases, &event, now_ms)
                    {
                        // Re-broadcast the release that landed, not
                        // the raw wire frame: a cart-keyed release
                        // resolved to its table here, and a peer
                        // re-judging the cart key could refuse it
                        // (same cart on two tables in its replica,
                        // or no held-cart mapping), leaving the
                        // lease live there to TTL. Same resolved
                        // value the UI emit carries.
                        if let Ok(frame) = serde_json::to_string(
                            &crate::lan_server::TableSyncEvent::LockReleased(rel.clone()),
                        ) {
                            (ctx.broadcast)(frame);
                        }
                        (ctx.emit)(
                            "tables:lock-released",
                            serde_json::to_value(&rel).unwrap_or(serde_json::Value::Null),
                        );
                    }
                }
                crate::lan_server::TableSyncEvent::ClaimRequested(claim) => {
                    // Announce -- and re-broadcast, deferred above -- only a
                    // claim that names a table, a requester, and a believable
                    // request time.
                    if table_claim_should_announce(claim, now_ms) {
                        (ctx.broadcast)(raw_msg.to_string());
                        (ctx.emit)(
                            "tables:claim-requested",
                            serde_json::to_value(claim).unwrap_or(serde_json::Value::Null),
                        );
                    } else {
                        tracing::warn!(
                            table_id = %claim.table_id,
                            requester = %claim.requester_terminal_id,
                            "refusing an implausible replicated table claim request"
                        );
                    }
                }
                crate::lan_server::TableSyncEvent::StatusChanged(change) => {
                    // The floor plan is replicated over the LAN: a status
                    // line from another terminal is the only way this
                    // terminal learns about it. Only a table this terminal
                    // already has is updated -- the event carries no store
                    // key, so creating an unknown row here would guess which
                    // store DB it belongs to; creation travels with the
                    // discovery handshake instead. The same missing key
                    // makes a table id two open stores both hold
                    // ambiguous: applying to every holder let one store's
                    // peer move the other store's table and announced
                    // whichever copy landed last, so -- like table
                    // discovery, which publishes neither copy of a
                    // duplicated id -- an ambiguous id moves neither row.
                    // A store that cannot be read withholds only itself,
                    // matching discovery's partial-union rule.
                    // The stamp must parse: core's freshness rule
                    // falls back to text order for an unparseable
                    // stamp, so one that sorts after the stored
                    // stamp ("zzzz..." beats every RFC-3339 year)
                    // applied, stored itself as `updated_at`, and
                    // beat every later legitimate transition the
                    // same way, wedging the floor plan on the
                    // garbled frame's status. No producer mints a
                    // non-RFC-3339 stamp. A parseable stamp keeps
                    // core's rule whole, including its five-minute
                    // future clamp, so only parseability gates here.
                    let stamp_parseable =
                        foundation::timestamp::parse_stamp(&change.occurred_at).is_some();
                    if !stamp_parseable {
                        tracing::warn!(
                            table_id = %change.table.id,
                            occurred_at = %change.occurred_at,
                            "refusing a replicated table status transition with a garbled stamp"
                        );
                    }
                    let mut holders = Vec::new();
                    for store_id in ctx.db_manager.open_store_ids() {
                        let holder = ctx.db_manager.open_store(&store_id).ok().and_then(|conn| {
                            conn.lock().ok().map(|db| {
                                kasirmu_core::db::Store::new(&db).get_table(&change.table.id)
                            })
                        });
                        match holder {
                            Some(Ok(Some(_))) => holders.push(store_id),
                            Some(Ok(None)) => {}
                            Some(Err(e)) => tracing::warn!(
                                error = %e,
                                store = %store_id,
                                table_id = %change.table.id,
                                "could not check a store for a replicated table status transition"
                            ),
                            None => tracing::warn!(
                                store = %store_id,
                                table_id = %change.table.id,
                                "a store was unavailable while checking a replicated table status transition"
                            ),
                        }
                    }
                    let mut applied = None;
                    let mut outcomes = Vec::new();
                    if holders.len() > 1 {
                        tracing::warn!(
                            table_id = %change.table.id,
                            holders = holders.len(),
                            "refusing a replicated table status transition: the table id is claimed by two stores and the frame names no store"
                        );
                        outcomes.push(TableStatusStoreOutcome::NotApplied);
                    } else if stamp_parseable
                        && let Some(store_id) = holders.first()
                        && let Ok(conn) = ctx.db_manager.open_store(store_id)
                        && let Ok(db) = conn.lock()
                    {
                        let store = kasirmu_core::db::Store::new(&db);
                        match store.apply_remote_table_status(&change.table, &change.occurred_at) {
                            Ok(Some(table)) => {
                                applied = Some(table);
                                outcomes.push(TableStatusStoreOutcome::Applied);
                            }
                            Ok(None) => {
                                outcomes.push(TableStatusStoreOutcome::NotApplied);
                            }
                            Err(e) => {
                                tracing::warn!(
                                    error = %e,
                                    table_id = %change.table.id,
                                    "failed to apply a remote table status transition"
                                );
                                outcomes.push(TableStatusStoreOutcome::ApplyFailed);
                            }
                        }
                    }
                    if table_status_should_announce(outcomes)
                        && let Some(table) = applied
                    {
                        let payload =
                            serde_json::to_value(&table).unwrap_or(serde_json::Value::Null);
                        (ctx.emit)("tables:status-changed", payload);
                        (ctx.emit)("tabs:changed", serde_json::Value::Null);
                    }
                }
            }
        } else {
            // A table frame this build cannot parse applied nothing, so it
            // announces nothing: the old null emits forced a floor-plan and
            // open-bills reload for a frame that was never understood.
            tracing::debug!("dropping an unparseable LAN table event frame");
        }
    }
}

#[path = "setup_lan_tables.rs"]
mod tables;
pub(crate) use tables::collect_table_states;

/// Whether an uplink frame's peer re-broadcast must wait for its
/// verdict: the lease tracker for a table-lease transition, the
/// plausibility gate for a table-claim request. Only a frame that
/// parses as one of those is judged here; every other frame --
/// including a table frame this build cannot parse, which a newer
/// peer may still understand -- keeps the immediate raw
/// re-broadcast.
fn uplink_rebroadcast_deferred(raw_msg: &str) -> bool {
    let trimmed = raw_msg.trim();
    trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX)
        && matches!(
            serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed),
            Ok(crate::lan_server::TableSyncEvent::LockAcquired(_)
                | crate::lan_server::TableSyncEvent::LockReleased(_)
                | crate::lan_server::TableSyncEvent::ClaimRequested(_))
        )
}

/// Judge a batch against the store tenant as READ, not as defaulted.
///
/// `crdt_batch_belongs_to_store` treats an unstamped store as legacy
/// and applies any single-tenant batch. Flattening a failed
/// `license.tenant_id` read to `None` therefore read a database
/// error as "never stamped" and applied another tenant's batch to
/// this store (and into its outbox). An unreadable tenant is not an
/// absent one: the error propagates and the caller refuses the
/// batch. Mirrors the mobile shell's gate of the same name.
fn crdt_batch_belongs_or_refuse<'a, E>(
    store_tenant_read: Result<Option<String>, E>,
    item_tenants: impl IntoIterator<Item = &'a str>,
) -> Result<bool, E> {
    let store_tenant = store_tenant_read?;
    Ok(crdt_batch_belongs_to_store(
        store_tenant.as_deref(),
        item_tenants,
    ))
}

/// What one open store did with a replicated CRDT delta batch. A store
/// that could not be opened or locked contributes no outcome, so an
/// empty outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CrdtStoreOutcome {
    Applied,
    /// The batch was this store's, but every row was already held
    /// (a replay) or the batch was empty: nothing new landed.
    AlreadyHeld,
    ForeignTenant,
    ApplyFailed,
}

/// Whether a replicated CRDT delta batch may be announced to the UI as
/// received: only when at least one store actually applied it. A batch
/// every store skipped as another tenant's, already held (a replay or
/// an empty batch), failed to apply, or never saw (no store open /
/// lock unavailable) landed nowhere new and must not be announced as
/// replicated.
fn crdt_delta_should_announce(outcomes: impl IntoIterator<Item = CrdtStoreOutcome>) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == CrdtStoreOutcome::Applied)
}

/// What one open store did with a replicated table-status transition.
/// A store that could not be opened or locked contributes no outcome,
/// so an empty outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableStatusStoreOutcome {
    /// The transition was newer than the local row and applied.
    Applied,
    /// Nothing to apply: the table is unknown in this store (creation
    /// travels with the discovery handshake) or the transition was
    /// stale/replayed.
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed,
}

/// Whether a replicated table-status transition may be announced to the
/// UI (`tables:status-changed` with the applied row, plus
/// `tabs:changed`): only when at least one store actually applied it.
/// In a multi-store install the table lives in one store and the rest
/// report `NotApplied` for the same frame, so one `Applied` suffices.
fn table_status_should_announce(
    outcomes: impl IntoIterator<Item = TableStatusStoreOutcome>,
) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == TableStatusStoreOutcome::Applied)
}

/// What one open store did with a replicated KDS event. A store that
/// could not be opened or locked contributes no outcome, so an empty
/// outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KdsStoreOutcome {
    /// The transition landed in this store.
    Applied,
    /// Nothing landed: a refused scope/status arm, a transition the
    /// forward-only machine absorbed, or a placed echo (the desktop
    /// is the ticket origin and does not ingest it).
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed,
}

/// Whether a replicated KDS event may be announced to the UI
/// (`kds:orders-changed`): only when at least one store actually
/// applied it. In a multi-store install the ticket lives in one
/// store and the rest report `NotApplied` for the same frame, so
/// one `Applied` suffices.
fn kds_event_should_announce(outcomes: impl IntoIterator<Item = KdsStoreOutcome>) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == KdsStoreOutcome::Applied)
}

/// Whether a replicated table-claim request may be announced to
/// the UI (`tables:claim-requested`) and re-broadcast to peers:
/// only when it names a table and a requesting terminal in the
/// producer identity shape (matched verbatim downstream, so a
/// blank or padded spelling names nothing a holder can act on)
/// and carries a believable request time. A claim is a request,
/// not a state change, so no tracker or store verdict applies --
/// plausibility is the whole gate, and an implausible claim
/// announces and propagates nothing. Believable means the same
/// bound the lease doors apply: parseable, at or after the stamp
/// floor, and no more than the table-status family's five-minute
/// skew tolerance ahead of this clock -- a far-future claim is
/// not a request anyone minted honestly.
fn table_claim_should_announce(
    claim: &crate::lan_server::TableClaimRequested,
    now_ms: u64,
) -> bool {
    foundation::identity::classify_identity(&claim.table_id).is_ok()
        && foundation::identity::classify_identity(&claim.requester_terminal_id).is_ok()
        && stamp_believable(&claim.requested_at, now_ms)
}

/// Whether a replicated table-family stamp may be believed:
/// parseable, at or after the stamp floor, and no more than the
/// family's five-minute skew tolerance ahead of this clock. The
/// acquire, release, and claim doors all judge by this one bound.
fn stamp_believable(stamp: &str, now_ms: u64) -> bool {
    chrono::DateTime::from_timestamp_millis(now_ms as i64)
        .is_some_and(|now| foundation::timestamp::bounded_stamp_at(stamp, now, 300).is_ok())
}

/// A table-lease transition the tracker accepted, to announce to the UI.
#[derive(Debug, PartialEq, Eq)]
enum TableLeaseAnnouncement {
    Acquired(crate::lan_server::TableLockAcquired),
    Released(crate::lan_server::TableLockReleased),
}

/// The cached KDS queue snapshot for a reconnecting peer, recovering
/// a poisoned guard for the same reason `active_table_leases` does:
/// the provider used to map a poisoned read to an empty snapshot,
/// which a peer cannot tell from a genuinely empty queue. The
/// snapshot is replaced whole under the write guard, so a panic
/// there cannot leave a ticket half-written.
fn kds_queue_snapshot(
    cache: &std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
) -> crate::lan_server::KdsQueueSnapshot {
    match cache.read() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => {
            tracing::warn!(
                "kds-sync queue cache lock poisoned; recovering guard to serve snapshot"
            );
            poisoned.into_inner().clone()
        }
    }
}

/// Active leases for the discovery payload, recovering a poisoned
/// tracker guard for the same reason `apply_uplink_table_lease` does.
/// The provider used to map a poisoned read to an empty list, which a
/// reconnecting peer cannot tell from "no table is held": it then
/// acquired a table another terminal still held, and this terminal
/// dropped the conflicting frame it could no longer judge. An empty
/// answer must mean genuinely no live lease.
fn active_table_leases(
    tracker: &std::sync::RwLock<crate::lan_server::TableLeaseTracker>,
    now_ms: u64,
) -> Vec<crate::lan_server::TableLease> {
    match tracker.read() {
        Ok(trk) => trk.active_leases(now_ms),
        Err(poisoned) => {
            tracing::warn!(
                "table lease tracker lock poisoned; recovering guard to serve active leases"
            );
            poisoned.into_inner().active_leases(now_ms)
        }
    }
}

/// The holder label a lease may carry into the tracker, the UI
/// announcement, and the discovery payload served from the tracker,
/// or `None` when the wire label is garbled.
///
/// `terminal_label` is display-only -- no tracker verdict keys on
/// it, and the UI falls back to `terminal_id` when it is absent --
/// so unlike a garbled stamp or held cart it must not refuse the
/// lease whole: the table would read free while the holder edits.
/// But a present-but-blank/padded/control label is not a name: a
/// whitespace-only label is truthy in the UI, so the conflict
/// warning named an invisible holder staff cannot find, and a
/// control/newline label can forge extra warning text. Drop such
/// labels to absent; interior whitespace ("Waiter Tablet 1") is a
/// legitimate label and survives verbatim. The mobile lease door
/// applies the same rule on its receive and discovery arms.
fn clean_terminal_label(label: Option<String>) -> Option<String> {
    label.filter(|label| {
        validate_optional_identity_exact("terminal_label", Some(label.as_str())).is_ok()
    })
}

/// Apply one replicated table-lease event to the lease tracker.
///
/// Extracted from the uplink closure so the receive arms are testable
/// without a Tauri app. Only a transition the tracker ACCEPTED is
/// returned for announcement: the arms used to emit the raw frame
/// regardless, so a refused acquire (another terminal holds the lease)
/// showed the refused terminal as holder on the floor plan, and a
/// foreign release could clear the holder's conflict warning on screen,
/// while the tracker and the discovery payload kept naming the holder.
fn apply_uplink_table_lease(
    tracker: &std::sync::RwLock<crate::lan_server::TableLeaseTracker>,
    event: &crate::lan_server::TableSyncEvent,
    now_ms: u64,
) -> Option<TableLeaseAnnouncement> {
    // Recover a poisoned guard instead of dropping the event: the
    // tracker is a plain map of whole leases mutated by single
    // insert/remove/retain steps, so a panic under the guard cannot
    // leave a lease half-written -- at worst a transition did not land,
    // which event ordering already allows. Dropping made this terminal
    // lease-blind for the rest of the session (every later acquire and
    // release discarded) while peers kept acting on their holders.
    let mut trk = match tracker.write() {
        Ok(trk) => trk,
        Err(poisoned) => {
            tracing::warn!(
                "table lease tracker lock poisoned; recovering guard to apply lease event"
            );
            poisoned.into_inner()
        }
    };
    match event {
        crate::lan_server::TableSyncEvent::LockAcquired(lock) => {
            // The stamp must parse, like the release gate's
            // `released_at` and the claim gate's `requested_at`:
            // the tracker judges an acquire stamp only for
            // stale-replay ordering and fails open when it cannot
            // parse, so a garbled `acquired_at` installed a live
            // lease that was announced and re-broadcast, and the
            // garbled stamp then sat in the tracker as the lease
            // epoch both ordering guards fail open against -- a
            // replayed prior-epoch claim overwrote the lease and a
            // stale prior-epoch release cleared it. No producer
            // mints a non-RFC-3339 stamp, so refusing whole loses
            // no legitimate claim; a garbled renewal likewise
            // leaves the live lease and its parseable epoch intact.
            // A parseable stamp must also be believable: one far
            // ahead of this clock (or before the stamp floor)
            // installs an epoch the holder's real-stamped renewal
            // and release both lose against, wedging the table to
            // TTL while the announcement, re-broadcast, and
            // discovery payload carry the future stamp -- the
            // bound is the table-status family's five-minute skew
            // tolerance, refused whole like the garbled stamp.
            // Likewise a present held_cart_id, matched verbatim
            // downstream, must name a tab: blank/padded/control
            // refuses whole instead of squatting uncheckably.
            if !stamp_believable(&lock.acquired_at, now_ms)
                || validate_optional_identity_exact("cart", lock.held_cart_id.as_deref()).is_err()
            {
                tracing::warn!(
                    table_id = %lock.table_id,
                    acquired_at = %lock.acquired_at,
                    "refusing a replicated table acquire with an unbelievable stamp or held cart id"
                );
                return None;
            }
            let mut lock = lock.clone();
            lock.terminal_label = clean_terminal_label(lock.terminal_label);
            match trk.try_acquire(lock.clone(), now_ms) {
                Ok(granted) => {
                    // Announce the grant the tracker actually holds,
                    // not the wire ttl: zero defaults and an
                    // over-long ttl clamps in try_acquire, and the
                    // UI counts the announced lease_ttl_ms from
                    // receipt -- announcing the raw value disagreed
                    // with the installed lease in both directions.
                    // The mobile live arm already announces the
                    // granted ttl; this arm must match it.
                    let mut lock = lock;
                    lock.lease_ttl_ms = granted.lease_ttl_ms;
                    Some(TableLeaseAnnouncement::Acquired(lock))
                }
                Err(holder) => {
                    tracing::warn!(
                        table_id = %lock.table_id,
                        holder = %holder.terminal_id,
                        requester = %lock.terminal_id,
                        "refusing a replicated table lock held by another terminal"
                    );
                    None
                }
            }
        }
        crate::lan_server::TableSyncEvent::LockReleased(rel) => {
            if let Some(released) = release_tracked_lease(&mut trk, rel, now_ms) {
                Some(TableLeaseAnnouncement::Released(released))
            } else {
                tracing::warn!(
                    table_id = %rel.table_id,
                    terminal = %rel.terminal_id,
                    "refusing a replicated table release from a non-holder"
                );
                None
            }
        }
        _ => None,
    }
}

/// Release the tracked lease a release frame names, holder-checked.
///
/// A claim is keyed by the table id, but the release door carries
/// only the cart/tab id, which the claim named in `held_cart_id`.
/// Producers resolve that to the table when they can, yet publish
/// the cart key when they cannot (a desktop tracker that lost the
/// lease to restart/expiry, a tablet whose claim-key map forgot
/// the table) on the expectation that receivers resolve it there
/// -- the mobile receive arm does. Exact-matching only refused a
/// legitimate holder release as foreign, so it was never announced
/// or re-broadcast and the lease lingered to TTL refusing the
/// next holder meanwhile.
///
/// The cart resolution must name exactly ONE lease of the
/// releasing terminal, and the frame id must not name a live
/// table lease. One terminal can hold the same cart against two
/// tables, where picking the first tracker match would free an
/// arbitrary table in hash order; a foreign cart release must not
/// clear another holder's conflict warning; and `held_cart_id`
/// is wire-supplied, so a peer can claim its own table while
/// naming a victim's table id as its held cart -- reinterpreting
/// its refused foreign release as a cart release would announce
/// `Released` for the victim's table while that lease stays
/// live. An ambiguous, foreign, or colliding frame is refused
/// whole; the leases linger until a table-keyed release or TTL
/// expiry, the safe side.
///
/// The stamp must be believable, like the claim gate's
/// requested_at and the acquire gate's acquired_at: the tracker
/// fails open on an unparseable `released_at` (it proves no
/// stale-replay ordering), so a garbled stamp cleared the live
/// lease and was announced and re-broadcast even though no
/// producer mints a non-RFC-3339 stamp and the frame cannot prove
/// which lease epoch it belongs to. A far-future stamp proves no
/// more -- it passes the tracker's predates-the-lease ordering
/// against every epoch -- and no producer stamps beyond the
/// family's five-minute skew tolerance (a holder whose clock ran
/// that far ahead had its acquire refused whole). Refusing whole
/// leaves the lease to TTL, the same safe side as the cases
/// above.
/// Returns the release to announce -- naming the table that
/// actually freed, which for a cart-keyed frame is the resolved
/// table, not the cart key the frame carried -- or `None` when
/// the frame was refused whole.
fn release_tracked_lease(
    tracker: &mut crate::lan_server::TableLeaseTracker,
    rel: &crate::lan_server::TableLockReleased,
    now_ms: u64,
) -> Option<crate::lan_server::TableLockReleased> {
    if !stamp_believable(&rel.released_at, now_ms) {
        tracing::warn!(
            table_id = %rel.table_id,
            terminal = %rel.terminal_id,
            released_at = %rel.released_at,
            "refusing a replicated table release with an unbelievable stamp"
        );
        return None;
    }
    if tracker.release(rel) {
        return Some(rel.clone());
    }
    let active = tracker.active_leases(now_ms);
    if active.iter().any(|lease| lease.table_id == rel.table_id) {
        // The id names a live table lease the exact release just
        // refused (foreign holder, or a stale-stamped replay):
        // that judgement stands, never reinterpret the frame as
        // a cart id.
        return None;
    }
    let mut matches = active.into_iter().filter(|lease| {
        lease.held_cart_id.as_deref() == Some(rel.table_id.as_str())
            && lease.terminal_id == rel.terminal_id
    });
    let Some(held) = matches.next() else {
        return None;
    };
    if matches.next().is_some() {
        tracing::warn!(
            cart_id = %rel.table_id,
            terminal = %rel.terminal_id,
            "refusing an ambiguous cart-keyed table release matching multiple leases"
        );
        return None;
    }
    let resolved = crate::lan_server::TableLockReleased {
        table_id: held.table_id,
        terminal_id: rel.terminal_id.clone(),
        released_at: rel.released_at.clone(),
    };
    tracker.release(&resolved).then_some(resolved)
}

/// The open stores holding the identity a KDS frame names: the
/// (ticket, line) pair for a bump, the ticket alone for a ready or
/// recall. `OrderPlaced` names no row this shell ingests, so it has
/// no holders and applies nowhere, as before. A store that cannot
/// be opened, locked or read withholds only itself and logs, rather
/// than flattening its read error into "does not hold it" silently.
fn kds_event_holders(
    db_manager: &platform_core::StoreDatabaseManager,
    event: &crate::lan_server::KdsSyncEvent,
) -> Vec<String> {
    let (order_id, line_id) = match event {
        crate::lan_server::KdsSyncEvent::LineItemBumped(bump) => {
            (bump.kds_order_id.as_str(), Some(bump.line_item_id.as_str()))
        }
        crate::lan_server::KdsSyncEvent::OrderReady(ready) => (ready.kds_order_id.as_str(), None),
        crate::lan_server::KdsSyncEvent::Recalled(recalled) => {
            (recalled.kds_order_id.as_str(), None)
        }
        crate::lan_server::KdsSyncEvent::OrderPlaced(_) => return Vec::new(),
    };
    let mut holders = Vec::new();
    for store_id in db_manager.open_store_ids() {
        let held = db_manager.open_store(&store_id).ok().and_then(|conn| {
            conn.lock().ok().map(|db| {
                let store = kasirmu_core::db::Store::new(&db);
                match line_id {
                    Some(line_id) => store
                        .get_kds_order_lines(order_id)
                        .map(|lines| lines.iter().any(|line| line.id == line_id)),
                    None => store.get_kds_order(order_id).map(|order| order.is_some()),
                }
            })
        });
        match held {
            Some(Ok(true)) => holders.push(store_id),
            Some(Ok(false)) => {}
            Some(Err(e)) => tracing::warn!(
                error = %e,
                store = %store_id,
                order = %order_id,
                "could not check a store for a replicated KDS event"
            ),
            None => tracing::warn!(
                store = %store_id,
                order = %order_id,
                "a store was unavailable while checking a replicated KDS event"
            ),
        }
    }
    holders
}

/// Apply one replicated KDS event to one open store database.
///
/// Extracted from the uplink closure so the receive arms are testable
/// against a real store without a Tauri app. `OrderPlaced` is a no-op
/// here: the desktop is the ticket origin and its queue snapshot is
/// rebuilt from its own database after every event.
fn apply_uplink_kds_event(
    db: &rusqlite::Connection,
    event: &crate::lan_server::KdsSyncEvent,
) -> KdsStoreOutcome {
    let store = kasirmu_core::db::Store::new(db);
    match event {
        crate::lan_server::KdsSyncEvent::LineItemBumped(bump) => {
            // The wire contract scopes this event by (kds_order_id,
            // line_item_id): the producer always names the line's parent
            // ticket. This arm used only line_item_id, so a bump claiming
            // one ticket moved a line on another — and a blank or unknown
            // ticket scope moved it too. The caller holds the db lock
            // across the arm, so the membership check and the write cannot
            // be split by another LAN event.
            let belongs = store
                .get_kds_order_lines(&bump.kds_order_id)
                .map(|lines| lines.iter().any(|l| l.id == bump.line_item_id))
                .unwrap_or(false);
            if !belongs {
                tracing::warn!(
                    order = %bump.kds_order_id,
                    line = %bump.line_item_id,
                    "refusing a KDS line bump whose line does not belong to the named ticket"
                );
                return KdsStoreOutcome::NotApplied;
            }
            match store.try_apply_remote_kds_line_bump(&bump.line_item_id, &bump.to_status) {
                // A refusal is a stale replay the state machine absorbed
                // (`Ok(false)`); only a real failure deserves a log line.
                Ok(true) => KdsStoreOutcome::Applied,
                Ok(false) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        line = %bump.line_item_id,
                        "failed to apply a replicated KDS line bump"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::OrderReady(ready) => {
            match store.try_apply_remote_kds_status(&ready.kds_order_id, "ready") {
                // A refusal is the forward-only machine doing its job on a late
                // or replayed event; only a real failure is worth a log.
                Ok(true) => KdsStoreOutcome::Applied,
                Ok(false) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        order = %ready.kds_order_id,
                        "failed to apply a replicated KDS ready"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::Recalled(recalled) => {
            // The wire contract scopes this event by `line_item_id`:
            // `Some(..)` recalls ONE line, `None` the whole ticket. This
            // arm used to ignore the field and always run the
            // whole-ticket writer, so a peer recalling a single dish
            // un-served the entire ticket here. There is no core
            // line-recall writer to route to yet (the line writer is
            // forward-only), so a line-scoped recall is refused loudly
            // rather than silently escalated to whole-ticket scope;
            // `Some(blank)` names no line and is refused the same way.
            if let Some(line_item_id) = &recalled.line_item_id {
                tracing::warn!(
                    order = %recalled.kds_order_id,
                    line = %line_item_id,
                    "refusing a line-scoped KDS recall: no line-recall writer, not escalating it to a whole-ticket recall"
                );
                return KdsStoreOutcome::NotApplied;
            }
            // Both producers publish Recalled only for a resulting
            // status of preparing or pending (ready has its own
            // OrderReady event; served/cancelled publish nothing).
            // The core router sends a non-served ticket through the
            // forward-only writer, so an implausible recall_to was
            // not refused there: cancelled cancelled a live ticket,
            // served served a ready one, and ready un-served a
            // served ticket under a spelling no producer emits.
            // Refuse wire drift whole, like the mobile
            // placed/discovered status-plausibility gate.
            if !matches!(recalled.recall_to.as_str(), "preparing" | "pending") {
                tracing::warn!(
                    order = %recalled.kds_order_id,
                    recall_to = %recalled.recall_to,
                    "refusing a KDS recall with an implausible target status"
                );
                return KdsStoreOutcome::NotApplied;
            }
            // KDS-03: route a served ticket through the recall writer; the
            // forward-only writer silently rejected the backward move, so a
            // recall never reached a peer board. The writer also returns
            // Ok with the unchanged row for a stale recall (served after
            // the event) and a same-status no-op, so Applied means the
            // header status actually moved.
            let before = store
                .get_kds_order(&recalled.kds_order_id)
                .ok()
                .flatten()
                .map(|order| order.status);
            match store.apply_remote_kds_recall_at(
                &recalled.kds_order_id,
                &recalled.recall_to,
                Some(recalled.occurred_at.as_str()),
            ) {
                Ok(order) if before.as_deref() != Some(order.status.as_str()) => {
                    KdsStoreOutcome::Applied
                }
                Ok(_) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        order = %recalled.kds_order_id,
                        "failed to apply a replicated KDS recall"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::OrderPlaced(_) => KdsStoreOutcome::NotApplied,
    }
}

/// Resolve the `lan_server.bind` setting as READ, not as defaulted.
///
/// An absent bind and an unreadable bind both fail closed to
/// loopback, but they are not the same operator state: absent is a
/// deliberate loopback-only install, unreadable means a configured
/// external bind may exist and LAN peers just lost their listener.
/// The read error therefore rides back beside the address for the
/// caller to log loudly, mirroring the unreadable-PSK arm in
/// `configure`; only a genuinely unset or PSK-refused bind carries
/// no error.
fn resolve_lan_bind_read<E: std::fmt::Display>(
    read: Result<Option<String>, E>,
    has_operator_psk: bool,
) -> (String, Option<String>) {
    match read {
        Ok(Some(bind)) => (resolve_lan_bind_addr(&bind, has_operator_psk), None),
        Ok(None) => (resolve_lan_bind_addr("127.0.0.1", false), None),
        Err(e) => (
            resolve_lan_bind_addr("127.0.0.1", false),
            Some(e.to_string()),
        ),
    }
}

/// Resolve the configured LAN bind host to a socket address.
///
/// External bind requires an operator PSK for EVERY non-loopback
/// spelling, not only the exact string "0.0.0.0": a LAN IP, "::", or a
/// padded value used to slip past the exact-string guard, after which
/// the forwarder refused to serve at all and even loopback peers lost
/// the listener. Unparseable values (hostnames, host:port, blank) fail
/// closed to loopback rather than producing a malformed or widened
/// listener address.
fn resolve_lan_bind_addr(bind: &str, has_operator_psk: bool) -> String {
    const LOOPBACK: &str = "127.0.0.1:9180";
    let trimmed = bind.trim();
    if trimmed.eq_ignore_ascii_case("localhost") {
        return LOOPBACK.to_string();
    }
    let Ok(ip) = trimmed.parse::<std::net::IpAddr>() else {
        tracing::warn!(
            bind = %bind,
            "lan_server.bind is not an IP literal — falling back to 127.0.0.1"
        );
        return LOOPBACK.to_string();
    };
    if !ip.is_loopback() && !has_operator_psk {
        tracing::warn!(
            bind = %bind,
            "lan_server.bind is external but lan_server.psk is empty — falling back to 127.0.0.1"
        );
        return LOOPBACK.to_string();
    }
    std::net::SocketAddr::new(ip, 9180).to_string()
}

#[path = "setup_lan_identity.rs"]
mod identity;
#[cfg(test)]
use identity::{
    LOOPBACK_NOISE_V2_SETTING, LOOPBACK_PSK_SETTING, NOISE_V2_SETTING, apply_pinned_peers,
    create_sealed_setting, decode_loopback_passphrase, load_or_create_psk_v2_material,
};
use identity::{load_or_create_loopback_psk_v2, load_or_create_psk_v2};

/// Unix seconds now, for pending-entry timestamps.
fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Persist one first-seen unpinned device key as pending enrolment.
///
/// The pending setting, this structured log line, and a catalogued
/// `lan.peer.*` security event (Wave 7) are the enrolment record:
/// `lan.peer.first_seen` while enrolment is open, and
/// `lan.peer.pin_mismatch` (failure) when a pin list is in force
/// and this key was refused. A malformed
/// pending value is left untouched (evidence, and the bridge doors
/// refuse until an operator fixes it); a malformed or unreadable pin
/// list records nothing, because that state is closed enrolment gone
/// wrong — the identity loader refuses LAN peers for it — not the
/// documented open-enrolment mode an empty list means. Falling back
/// to an empty list would persist an approvable pending entry and
/// catalogue a refused key as a successful first sighting.
fn record_pending_lan_peer(db: &rusqlite::Connection, key_hex: &str, peer_addr: &str, now: i64) {
    use kasirmu_lan::enrolment::{
        PENDING_PEERS_SETTING, PendingRecordOutcome, parse_pending_peers, record_pending_peer,
        serialize_pending_peers,
    };
    let pinned_raw = match kasirmu_core::Settings::get(
        db,
        kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
    ) {
        Ok(raw) => raw,
        Err(e) => {
            tracing::error!(error = %e, peer = %peer_addr, "could not read LAN peer pin list; first-seen key not recorded");
            return;
        }
    };
    let pinned: Vec<String> =
        match kasirmu_lan::PskV2Config::parse_pinned_peers(pinned_raw.as_deref()) {
            Ok(keys) => keys.iter().map(hex::encode).collect(),
            Err(e) => {
                tracing::error!(
                    error = %e,
                    peer = %peer_addr,
                    peer_key = %key_hex,
                    "LAN peer pin list is malformed; not recording this key as pending"
                );
                return;
            }
        };
    let pending_raw = match kasirmu_core::Settings::get(db, PENDING_PEERS_SETTING) {
        Ok(raw) => raw,
        Err(e) => {
            tracing::error!(error = %e, peer = %peer_addr, "could not read pending LAN peers; first-seen key not recorded");
            return;
        }
    };
    let mut pending = match parse_pending_peers(pending_raw.as_deref()) {
        Ok(pending) => pending,
        Err(e) => {
            tracing::error!(
                error = %e,
                peer = %peer_addr,
                peer_key = %key_hex,
                "pending LAN peer list is malformed; leaving it untouched and not recording this key"
            );
            return;
        }
    };
    match record_pending_peer(&mut pending, &pinned, key_hex, peer_addr, now) {
        Ok(outcome) => {
            if let Err(e) = kasirmu_core::Settings::set(
                db,
                PENDING_PEERS_SETTING,
                &serialize_pending_peers(&pending),
            ) {
                tracing::error!(error = %e, peer = %peer_addr, "could not persist pending LAN peer");
                return;
            }
            if outcome == PendingRecordOutcome::Added {
                let (action, outcome_str) = if pinned.is_empty() {
                    (
                        kasirmu_core::db::audit_security::SECURITY_ACTION_LAN_PEER_FIRST_SEEN,
                        "success",
                    )
                } else {
                    (
                        kasirmu_core::db::audit_security::SECURITY_ACTION_LAN_PEER_PIN_MISMATCH,
                        "failure",
                    )
                };
                let store = kasirmu_core::db::Store::new(db);
                // Desktop tier policy matches the bridge doors
                // (debug_upgrade true; cfg-gated inside core).
                if let Err(e) = store.record_security_event(
                    &kasirmu_core::db::audit_security::SecurityEvent::lan_peer(
                        kasirmu_core::db::audit_security::SYSTEM_ACTOR,
                        action,
                        outcome_str,
                        key_hex.to_lowercase(),
                        Some(peer_addr),
                    ),
                    true,
                ) {
                    tracing::warn!(error = %e, peer = %peer_addr, "LAN peer security event write failed");
                }
            }
            match outcome {
                PendingRecordOutcome::Added => tracing::warn!(
                    peer = %peer_addr,
                    peer_key = %key_hex,
                    "LAN peer pending pin approval: approve or reject it in settings; \
                     it expires from the pending list in 7 days"
                ),
                PendingRecordOutcome::Updated => tracing::info!(
                    peer = %peer_addr,
                    peer_key = %key_hex,
                    "LAN peer pending pin approval seen again"
                ),
                PendingRecordOutcome::SkippedPinned => {}
                PendingRecordOutcome::Full => tracing::warn!(
                    peer = %peer_addr,
                    peer_key = %key_hex,
                    "pending LAN peer list is full; first-seen key not recorded"
                ),
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, peer = %peer_addr, "first-seen LAN peer key not recorded");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_hex(byte: u8) -> String {
        hex::encode([byte; 32])
    }

    fn pending_keys(db: &rusqlite::Connection) -> Vec<String> {
        let raw =
            kasirmu_core::Settings::get(db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING).unwrap();
        kasirmu_lan::enrolment::parse_pending_peers(raw.as_deref())
            .unwrap()
            .into_iter()
            .map(|peer| peer.key)
            .collect()
    }

    fn pending_entries(db: &rusqlite::Connection) -> Vec<kasirmu_lan::enrolment::PendingLanPeer> {
        let raw =
            kasirmu_core::Settings::get(db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING).unwrap();
        kasirmu_lan::enrolment::parse_pending_peers(raw.as_deref()).unwrap()
    }

    fn pending_peer(
        key: String,
        first_seen: i64,
        addr: &str,
    ) -> kasirmu_lan::enrolment::PendingLanPeer {
        kasirmu_lan::enrolment::PendingLanPeer {
            key,
            first_seen,
            last_seen: first_seen,
            addr: addr.to_string(),
        }
    }

    fn seed_pending(db: &rusqlite::Connection, peers: &[kasirmu_lan::enrolment::PendingLanPeer]) {
        kasirmu_core::Settings::set(
            db,
            kasirmu_lan::enrolment::PENDING_PEERS_SETTING,
            &kasirmu_lan::enrolment::serialize_pending_peers(peers),
        )
        .unwrap();
    }

    fn full_pending_list(now: i64) -> Vec<kasirmu_lan::enrolment::PendingLanPeer> {
        (0..kasirmu_lan::enrolment::MAX_PENDING_LAN_PEERS as u64)
            .map(|i| {
                let mut bytes = [0u8; 32];
                bytes[..8].copy_from_slice(&i.to_be_bytes());
                pending_peer(hex::encode(bytes), now, "192.168.1.40:51000")
            })
            .collect()
    }

    #[test]
    fn first_seen_key_is_persisted_as_pending_once() {
        let db = kasirmu_core::migrations::fresh_db();
        record_pending_lan_peer(&db, &key_hex(1), "192.168.1.40:51000", 1_800_000_000);
        record_pending_lan_peer(&db, &key_hex(1), "192.168.1.40:51001", 1_800_000_060);
        assert_eq!(pending_keys(&db), vec![key_hex(1)]);
    }

    #[test]
    fn malformed_pin_list_refuses_lan_identity() {
        // The operator set a pin list intending closed enrolment; a
        // malformed value must fail closed (no LAN identity), never
        // silently reopen enrolment to any passphrase holder. The
        // bridge enrolment doors already refuse a malformed list.
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            "[\"zz\"]",
        )
        .unwrap();
        assert!(
            load_or_create_psk_v2(&db, "operator-passphrase").is_none(),
            "malformed pin list must refuse the LAN identity"
        );
    }

    #[test]
    fn valid_pin_list_is_adopted_and_empty_stays_open() {
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(9)),
        )
        .unwrap();
        let config =
            load_or_create_psk_v2(&db, "operator-passphrase").expect("valid pin list loads");
        assert_eq!(config.pinned_peers_hex(), vec![key_hex(9)]);

        let db = kasirmu_core::migrations::fresh_db();
        let config = load_or_create_psk_v2(&db, "operator-passphrase")
            .expect("no pin list is documented open enrolment");
        assert!(config.pinned_peers_hex().is_empty());
    }

    #[test]
    fn pinned_key_is_not_recorded_as_pending() {
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(2)),
        )
        .unwrap();
        record_pending_lan_peer(&db, &key_hex(2), "192.168.1.41:51000", 1_800_000_000);
        assert!(pending_keys(&db).is_empty());
    }

    #[test]
    fn full_pending_list_refuses_new_key_without_evicting_or_auditing() {
        // A flood of junk keys must not push a legitimate terminal
        // awaiting an operator decision out of the pending list, and
        // a key that was never recorded must not be catalogued as a
        // first sighting or a pin mismatch either.
        let now = 1_800_000_000;
        let db = kasirmu_core::migrations::fresh_db();
        let seeded = full_pending_list(now);
        let seeded_keys: Vec<String> = seeded.iter().map(|peer| peer.key.clone()).collect();
        seed_pending(&db, &seeded);
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(0xdd)),
        )
        .unwrap();
        record_pending_lan_peer(&db, &key_hex(0xee), "192.168.1.99:51000", now);
        assert_eq!(
            pending_keys(&db),
            seeded_keys,
            "a full pending list refuses the new key and evicts nobody"
        );
        assert!(
            lan_audit_actions(&db).is_empty(),
            "an unrecorded key gets no first_seen/pin_mismatch event"
        );
    }

    #[test]
    fn expired_entry_in_a_full_pending_list_frees_its_slot_for_a_new_key() {
        // Expiry is pruned before the cap is judged, and the pruned
        // list is what persists: one entry at its window edge must
        // not keep a full list full for a returning terminal.
        let now = 1_800_000_000;
        let db = kasirmu_core::migrations::fresh_db();
        let mut seeded = full_pending_list(now);
        seeded[0].first_seen = now - kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS;
        seeded[0].last_seen = now - 60;
        let expired_key = seeded[0].key.clone();
        seed_pending(&db, &seeded);
        record_pending_lan_peer(&db, &key_hex(0xee), "192.168.1.99:51000", now);
        let keys = pending_keys(&db);
        assert_eq!(keys.len(), kasirmu_lan::enrolment::MAX_PENDING_LAN_PEERS);
        assert!(
            keys.contains(&key_hex(0xee)),
            "the new key takes the freed slot"
        );
        assert!(!keys.contains(&expired_key), "the expired entry is pruned");
        assert_eq!(
            lan_audit_actions(&db),
            vec![(
                "lan.peer.first_seen".to_string(),
                key_hex(0xee),
                "success".to_string()
            )]
        );
    }

    #[test]
    fn pinned_key_drops_its_stale_pending_row_and_keeps_other_entries() {
        // A key approved through another path can still hold a stale
        // pending row; re-announcing (in any hex case, from a new
        // address) must drop that row from the persisted list, not
        // refresh it, and must leave other pending entries untouched.
        let now = 1_800_000_000;
        let db = kasirmu_core::migrations::fresh_db();
        seed_pending(
            &db,
            &[
                pending_peer(key_hex(2), now, "192.168.1.41:51000"),
                pending_peer(key_hex(3), now, "192.168.1.42:51000"),
            ],
        );
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(2)),
        )
        .unwrap();
        record_pending_lan_peer(
            &db,
            &key_hex(2).to_uppercase(),
            "192.168.1.41:51099",
            now + 60,
        );
        assert_eq!(
            pending_entries(&db),
            vec![pending_peer(key_hex(3), now, "192.168.1.42:51000")],
            "the pinned key's stale row is dropped and persisted as dropped"
        );
        assert!(
            lan_audit_actions(&db).is_empty(),
            "a pinned key re-announcing is not a first sighting or mismatch"
        );
    }

    #[test]
    fn clock_step_back_prunes_future_dated_entries_and_rerecords_at_the_new_time() {
        // Current enrolment semantics, pinned at the shell boundary:
        // a future-dated entry is outside its window, so a sighting
        // stamped after a clock step back prunes every entry dated
        // after the new time and re-records the returning key fresh
        // at that time, with a second first_seen event. An operator
        // therefore loses other pending entries to a clock step
        // until those devices reconnect; changing that is a core
        // enrolment decision, not a shell one.
        let now = 1_800_000_000;
        let db = kasirmu_core::migrations::fresh_db();
        record_pending_lan_peer(&db, &key_hex(7), "192.168.1.47:51000", now);
        record_pending_lan_peer(&db, &key_hex(8), "192.168.1.48:51000", now);
        record_pending_lan_peer(
            &db,
            &key_hex(7).to_uppercase(),
            "192.168.1.47:51001",
            now - 3600,
        );
        let entries = pending_entries(&db);
        assert_eq!(entries.len(), 1, "the other future-dated entry is pruned");
        assert_eq!(entries[0].key, key_hex(7));
        assert_eq!(entries[0].first_seen, now - 3600);
        assert_eq!(entries[0].last_seen, now - 3600);
        assert_eq!(entries[0].addr, "192.168.1.47:51001");
        assert_eq!(
            lan_audit_actions(&db),
            vec![
                (
                    "lan.peer.first_seen".to_string(),
                    key_hex(7),
                    "success".to_string()
                ),
                (
                    "lan.peer.first_seen".to_string(),
                    key_hex(8),
                    "success".to_string()
                ),
                (
                    "lan.peer.first_seen".to_string(),
                    key_hex(7),
                    "success".to_string()
                ),
            ],
            "the re-recorded key is catalogued as a fresh first sighting"
        );
    }

    #[test]
    fn malformed_pin_list_records_no_pending_peer() {
        // A malformed pin list is closed enrolment gone wrong, not open
        // enrolment: apply_pinned_peers refuses the LAN identity for it
        // and the bridge doors refuse to manage peers against it. The
        // recorder must not fall back to an empty pin list, which would
        // persist an approvable pending entry and catalogue the refused
        // key as a successful first_seen instead of a pin mismatch.
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            "[\"zz\"]",
        )
        .unwrap();
        record_pending_lan_peer(&db, &key_hex(4), "192.168.1.43:51000", 1_800_000_000);
        assert!(
            pending_keys(&db).is_empty(),
            "no pending entry may be recorded against a malformed pin list"
        );
        assert!(
            lan_audit_actions(&db).is_empty(),
            "no first_seen success event may be catalogued for it"
        );
    }

    #[test]
    fn malformed_pending_list_is_left_untouched() {
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::enrolment::PENDING_PEERS_SETTING,
            "[{\"key\":\"zz\"}]",
        )
        .unwrap();
        record_pending_lan_peer(&db, &key_hex(3), "192.168.1.42:51000", 1_800_000_000);
        let raw = kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
            .unwrap();
        assert_eq!(raw.as_deref(), Some("[{\"key\":\"zz\"}]"));
    }

    fn lan_audit_actions(db: &rusqlite::Connection) -> Vec<(String, String, String)> {
        let mut stmt = db
            .prepare(
                "SELECT action, target_id, outcome FROM audit_log \
                 WHERE action LIKE 'lan.peer.%' ORDER BY created_at, rowid",
            )
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn first_seen_key_writes_a_catalogued_security_event() {
        let db = kasirmu_core::migrations::fresh_db();
        record_pending_lan_peer(&db, &key_hex(21), "192.168.1.40:51000", 1_800_000_000);
        assert_eq!(
            lan_audit_actions(&db),
            vec![(
                "lan.peer.first_seen".to_string(),
                key_hex(21),
                "success".to_string()
            )]
        );
    }

    #[test]
    fn unpinned_key_under_a_closed_pin_list_is_a_pin_mismatch_event() {
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(
            &db,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(22)),
        )
        .unwrap();
        record_pending_lan_peer(&db, &key_hex(23), "192.168.1.41:51000", 1_800_000_000);
        assert_eq!(
            lan_audit_actions(&db),
            vec![(
                "lan.peer.pin_mismatch".to_string(),
                key_hex(23),
                "failure".to_string()
            )]
        );
    }
}

/// Collect one store's active KDS tickets for the snapshot cache.
///
/// Every read propagates: a failed queue, line, or station read is an
/// error for the whole store, never an empty queue, a line-less
/// ticket, or broadcast routing (empty `stations`). The caller keeps
/// the previous snapshot on any such failure.
fn collect_kds_tickets(
    db: &rusqlite::Connection,
) -> Result<Vec<crate::lan_server::KdsQueueTicket>, String> {
    let store = kasirmu_core::db::Store::new(db);
    let orders = store
        .get_kds_queue(None)
        .map_err(|e| format!("active-queue query failed: {e}"))?;
    let mut tickets = Vec::with_capacity(orders.len());
    for order in orders {
        let line_items = store
            .get_kds_order_lines(&order.id)
            .map_err(|e| format!("line query failed for {}: {e}", order.id))?;
        let mut stmt = db
            .prepare("SELECT target_instance_id FROM kds_order_targets WHERE kds_order_id = ?1")
            .map_err(|e| format!("station query failed for {}: {e}", order.id))?;
        let stations = stmt
            .query_map(rusqlite::params![&order.id], |r| r.get::<_, String>(0))
            .map_err(|e| format!("station query failed for {}: {e}", order.id))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("station row failed for {}: {e}", order.id))?;
        tickets.push(crate::lan_server::KdsQueueTicket {
            order,
            line_items,
            stations,
        });
    }
    Ok(tickets)
}

/// Whether a ticket's line positions are a shape the producer
/// mints: it enumerates the ticket's lines, so positions are
/// 0-based and unique, and the peer board orders by course then
/// position with no tiebreak. A negative or duplicated position
/// is a ticket the peer refuses whole on discovery, so neither
/// snapshot writer may publish it. Gaps are not refused.
fn kds_line_positions_plausible(lines: &[kasirmu_core::KdsLineItem]) -> bool {
    let mut positions = std::collections::HashSet::with_capacity(lines.len());
    lines
        .iter()
        .all(|item| item.line_position >= 0 && positions.insert(item.line_position))
}

/// Whether a snapshot status is in the kitchen vocabulary a
/// producer can store (`KdsStatus::as_str` values), mirroring the
/// peer's discovered-ticket gate.
fn kds_snapshot_status_known(status: &str) -> bool {
    matches!(
        status,
        "pending" | "preparing" | "ready" | "served" | "cancelled"
    )
}

/// Whether one snapshot ticket is publishable at all: ticket, line
/// and station identities are producer-minted and matched verbatim
/// downstream, so a blank or padded spelling names nothing a peer
/// bump/recall or scoped subscription can exact-match, and its
/// line positions must be a producer shape (above). The header and
/// line shapes must also be ones the peer accepts on discovery --
/// a positive header count, a display number from the daily
/// counter (or `None` legacy), a non-negative prep time, header
/// and line statuses in the kitchen vocabulary, every line naming
/// this ticket as its parent, and quantities of at least 1 whose
/// sum fits `i64` -- because publishing a ticket the peer refuses
/// whole drops it on reconnect instead of keeping the last
/// trustworthy snapshot here. The header count is not required to
/// equal the quantity sum: a summary-only update can set it
/// independently. Shared by both snapshot writers; cross-ticket
/// ambiguity stays with each caller.
pub(crate) fn kds_snapshot_ticket_plausible(ticket: &crate::lan_server::KdsQueueTicket) -> bool {
    let order = &ticket.order;
    let quantity_sum = ticket.line_items.iter().try_fold(0i64, |sum, item| {
        (item.qty >= 1).then_some(())?;
        sum.checked_add(item.qty)
    });
    foundation::identity::classify_identity(&order.id).is_ok()
        && order.item_count >= 1
        && order.display_number.is_none_or(|n| n >= 1)
        && order.prep_time_seconds >= 0
        && kds_snapshot_status_known(&order.status)
        && quantity_sum.is_some()
        && ticket.line_items.iter().all(|item| {
            foundation::identity::classify_identity(&item.id).is_ok()
                && item.kds_order_id == order.id
                && kds_snapshot_status_known(&item.item_status)
        })
        && ticket
            .stations
            .iter()
            .all(|station| foundation::identity::classify_identity(station).is_ok())
        && kds_line_positions_plausible(&ticket.line_items)
}

/// Replace the cached snapshot only from a complete rebuild.
///
/// `per_store` carries one result per open store. Any failure — or no
/// store read at all — leaves the previous snapshot in place and
/// returns `false`; a complete rebuild, including a genuinely empty
/// queue, replaces it and returns `true`. An ambiguous rebuild is
/// refused the same way: the same ticket id read from two stores,
/// one ticket carrying a line id twice, or the same line id resident
/// on two tickets, names two rows with one identity, so publishing
/// both (or silently keeping one store's lines and routing) would
/// misroute every peer bump/recall for it.
/// A malformed identity is refused too: ticket/line ids are
/// producer-minted UUIDs and station entries are device instance
/// ids, all matched verbatim downstream, so a blank or padded
/// spelling names nothing a peer bump/recall or scoped subscription
/// can exact-match — publishing it would strand the ticket (or, for
/// a blank station entry, make it look routed while no scoped peer
/// can see it) instead of keeping the last trustworthy snapshot.
/// So is an implausible `line_position` (see
/// [`kds_line_positions_plausible`]), and every other header/line
/// shape the peer refuses whole on discovery (see
/// [`kds_snapshot_ticket_plausible`]): publishing any of them would
/// drop the ticket on the peer instead of keeping the last
/// snapshot here.
fn apply_kds_snapshot_rebuild(
    cache: &std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
    per_store: Vec<Result<Vec<crate::lan_server::KdsQueueTicket>, String>>,
) -> bool {
    if per_store.is_empty() {
        tracing::warn!("kds-sync cache refresh: no open store read; keeping previous snapshot");
        return false;
    }
    let mut tickets = Vec::new();
    for store_tickets in per_store {
        match store_tickets {
            Ok(mut store_tickets) => tickets.append(&mut store_tickets),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "kds-sync cache refresh: partial rebuild refused; keeping previous snapshot"
                );
                return false;
            }
        }
    }
    let mut ticket_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    // Snapshot-scoped, not per ticket: a line id resident on two
    // tickets is the same ambiguity as one carried twice.
    let mut line_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for ticket in &tickets {
        if !kds_snapshot_ticket_plausible(ticket)
            || !ticket_ids.insert(ticket.order.id.as_str())
            || ticket
                .line_items
                .iter()
                .any(|item| !line_ids.insert(item.id.as_str()))
        {
            tracing::warn!(
                ticket = %ticket.order.id,
                "kds-sync cache refresh: ambiguous rebuild refused; keeping previous snapshot"
            );
            return false;
        }
    }
    // Recover a poisoned guard instead of discarding the rebuild,
    // mirroring commands/kds.rs: the snapshot is replaced whole, so
    // no half-written state survives, while discarding wedged the
    // cache for the session. Clearing the poison under the write
    // guard heals the provider read with the swap.
    let mut guard = cache.write().unwrap_or_else(|poisoned| {
        tracing::warn!("kds-sync cache refresh: snapshot lock poisoned; recovering guard");
        poisoned.into_inner()
    });
    *guard = crate::lan_server::KdsQueueSnapshot {
        generated_at: chrono::Utc::now().to_rfc3339(),
        tickets,
    };
    cache.clear_poison();
    true
}

#[cfg(test)]
#[path = "setup_lan_tests.rs"]
mod setup_lan_tests;

#[cfg(test)]
#[path = "setup_lan_db_tests.rs"]
mod db_tests;

//! Tablet LAN phases: the background image-download cache and the LAN peer
//! client that connects the tablet to the store's desktop terminal.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). The image
//! downloader keeps `$APPCACHE/images/` within its 256 MB budget on a jittered
//! cadence; the peer client is what makes multi-terminal sync real on a tablet
//! and it only runs when a LAN server was configured.

use crate::lan_backoff::{LAN_BACKOFF_BASE, reconnect_delay};
use crate::lan_crdt::{CrdtDeltaOutcome, crdt_batch_belongs_or_refuse, run_crdt_delta};
use crate::lan_discovery::{
    DiscoveredQueueOutcome, DiscoveredTablesOutcome, applyable_discovered_tables,
};
use crate::lan_identity::load_or_create_noise_static;
use crate::lan_kds::KdsEventOutcome;
use crate::lan_raw_event::{RawLanEvent, classify_raw_lan_event};
use crate::lan_table_lease::{
    TableLeaseAnnouncement, apply_table_lease_event, reconcile_discovered_leases,
};
use crate::lan_table_status::{TableStatusOutcome, table_status_may_apply};
use crate::state::AppState;
use crate::{clear_lan_client_handle, install_lan_client_handle};
use tauri::{Emitter, Manager};

/// How often a live LAN session re-reads its stored configuration.
/// The client task reconnects internally forever and nothing on
/// mobile ever stops it, so without a recheck the address and key
/// captured at boot are dialled for the life of the process: moving
/// the desktop, rotating the PSK, or clearing the pairing would
/// silently do nothing until the app restarts.
const LAN_CONFIG_RECHECK: std::time::Duration = std::time::Duration::from_secs(15);

pub(crate) fn configure<R: tauri::Runtime>(
    app: &mut tauri::App<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    let app_handle = app.handle().clone();
    // Capture what the daemons need at configure time, like the
    // sweep daemons in `setup_daemons`: state is managed before
    // this runs (app_setup), so `state()` failing here is a setup
    // ordering bug and must fail loudly at boot. The old per-pass
    // `try_state()` reads skipped silently instead -- worst in
    // `read_lan_config`, where `None` is indistinguishable from an
    // unconfigured pairing, so LAN sync stayed dead for the
    // process life with no log line, and every received event was
    // dropped unapplied. The image cache dir resolves once here
    // too: no absolute app cache dir, no cycle -- a relative
    // fallback would download into and LRU-evict from `./images`
    // under the launch CWD (the desktop image-push gate refuses
    // the same fallback), and resolving once warns once at boot
    // instead of once per jittered cycle.
    let state = app.state::<AppState>();
    let db = state.db.clone();
    let terminal_id = state.terminal_id.clone();
    let image_cache_dir = crate::image_download::resolve_image_download_cache_dir(
        state.app.as_ref().map(|h| h.path().app_cache_dir()),
    );
    drop(state);
    // ── Background image download daemon (spec 0046b §3.7) ──
    // Computes the missing-hash set at each cycle (referenced
    // minus present on disk) and downloads primaries first,
    // up to 40 images per cycle with 2 GETs in flight; LRU
    // eviction keeps the cache within the 256 MB budget.
    // Wakes on jittered cadence (configurable via OZ_IMG_PULL_*).
    let img_db = db.clone();
    platform_startup::spawn_daemon("tablet image download", async move {
        let mut manager = crate::image_download::ImageDownloadManager::new();
        // Initial delay so the daemon doesn't hammer on boot.
        tokio::time::sleep(std::time::Duration::from_secs(
            crate::image_download::jitter_min(),
        ))
        .await;
        loop {
            if let Some(cache_dir) = &image_cache_dir {
                manager.run_cycle(&img_db, cache_dir).await;
            }
            tokio::time::sleep(crate::image_download::rand_jitter(
                crate::image_download::jitter_min(),
                crate::image_download::jitter_max(),
            ))
            .await;
        }
    });

    // ── LAN peer client daemon (Track 2 / 3 multi-terminal sync) ──
    // Connects to the local store LAN server (if configured), receives
    // live table occupancy transitions, KDS order bumps, and course firing,
    // and broadcasts them to the WebView via Tauri events.
    let lan_app_handle = app_handle.clone();
    let lan_db = db;
    let lan_terminal_id = terminal_id;
    platform_startup::spawn_daemon("tablet lan client", async move {
        // LAN-RECONNECT-BACKOFF-01: the wait is decided by `lan_backoff`, not by
        // a counter that only ever grew. It used to double on every pass --
        // including passes where no peer was configured, which is not a failure
        // -- and never reset, so after a few desktop restarts the tablet sat on
        // a 30-second reconnect cadence for the life of the process.
        let mut backoff = LAN_BACKOFF_BASE;
        // Logged once per streak, not once per pass: the ladder retries on the
        // base cadence while the key stays unreadable, and a 2-second error line
        // for the life of the process is how a real alert gets muted.
        let mut unreadable_psk_logged = false;
        // Same log-once discipline for a failed server_addr read:
        // it sits the pass out like an unconfigured pairing, but
        // must not look like one in the log.
        let mut unreadable_config_logged = false;
        // Same log-once discipline for a malformed stored address:
        // it sits the pass out like an unconfigured pairing, but a
        // pairing that can never dial must not look like one.
        let mut malformed_config_logged = false;
        // Same log-once discipline for an unavailable Noise identity:
        // the loader runs on every config recheck, so a corrupt sealed
        // row must not error-log every 15 s for the life of the process.
        let mut noise_identity_unavailable_logged = false;
        // Replica of the store's table-lease tracker, carried across
        // reconnects and reconciled from each discovery snapshot. The
        // desktop server re-broadcasts raw uplink frames to peers before
        // judging them, so refused acquires and foreign releases arrive
        // here too; only transitions this replica accepts are announced
        // to the UI (see `lan_table_lease`).
        let mut table_leases = kasirmu_lan::TableLeaseTracker::new();
        let now_epoch_ms = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64
        };
        loop {
            let config_opt = read_lan_config(
                &lan_db,
                &lan_terminal_id,
                &mut unreadable_psk_logged,
                &mut unreadable_config_logged,
                &mut malformed_config_logged,
                &mut noise_identity_unavailable_logged,
            )
            .await;

            let had_config = config_opt.is_some();
            let attempt_started = std::time::Instant::now();
            let mut config_changed = false;
            if let Some(config) = config_opt {
                let (client_handle, mut rx) = kasirmu_lan::start_lan_client(config.clone());
                install_lan_client_handle(client_handle.clone());
                let mut recheck = tokio::time::interval(LAN_CONFIG_RECHECK);
                recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                recheck.tick().await;
                'events: loop {
                    let event = tokio::select! {
                        event = next_lan_event(&mut rx) => match event {
                            Some(event) => event,
                            None => break 'events,
                        },
                        _ = recheck.tick() => {
                            let current = read_lan_config(
                                &lan_db,
                                &lan_terminal_id,
                                &mut unreadable_psk_logged,
                                &mut unreadable_config_logged,
                                &mut malformed_config_logged,
                                &mut noise_identity_unavailable_logged,
                            )
                            .await;
                            if lan_config_changed(&config, current.as_ref()) {
                                config_changed = true;
                                break 'events;
                            }
                            continue 'events;
                        }
                    };
                    match event {
                        kasirmu_lan::LanEvent::Table(
                            kasirmu_lan::TableSyncEvent::StatusChanged(sc),
                        ) => {
                            // Same replica rule as the desktop uplink arm: a
                            // transition from another terminal is the only way this
                            // store DB hears about it, because tables never travel
                            // through the cloud. Emitting to the UI alone left the
                            // row stale in the DB, so the next list_tables_scoped
                            // put the old status back on the floor plan (LAN-01).
                            // Announce only a transition this store actually
                            // applied, like the CRDT and lease arms below:
                            // the emits used to run unconditionally, so an
                            // unknown/stale table and a failed apply
                            // both announced a null payload
                            // (ignored by the floor-plan listener) plus a
                            // `tabs:changed` that forced a pointless reload
                            // of the floor plan and the open bills. The
                            // decision lives in `lan_table_status`.
                            // A garbled stamp, an unknown status, or
                            // an inconsistent (status, sale link) pair
                            // refuses whole before the store: core's
                            // text-order fallback would apply the
                            // stamp, store it as `updated_at`, and
                            // wedge the floor plan against every later
                            // legitimate transition, and it stores the
                            // pair verbatim, wedging the row
                            // occupied-yet-unopenable or
                            // free-yet-owned. The decision lives in
                            // `lan_table_status`.
                            let outcome = if !table_status_may_apply(
                                &sc.table.status,
                                sc.table.active_sale_id.as_deref(),
                                &sc.occurred_at,
                            ) {
                                tracing::warn!(
                                    table_id = %sc.table.id,
                                    occurred_at = %sc.occurred_at,
                                    "refusing a replicated table status transition with a garbled stamp or inconsistent status pair"
                                );
                                TableStatusOutcome::NotApplied
                            } else {
                                let db = lan_db.lock().await;
                                let store = kasirmu_core::db::Store::new(&db);
                                TableStatusOutcome::from_apply_result(
                                    store.apply_remote_table_status(&sc.table, &sc.occurred_at),
                                )
                            };
                            if let TableStatusOutcome::ApplyFailed(e) = &outcome {
                                tracing::warn!(
                                    error = %e,
                                    table_id = %sc.table.id,
                                    "failed to apply a remote table status transition"
                                );
                            }
                            if outcome.should_announce()
                                && let Some(table) = outcome.into_announcement()
                            {
                                let payload =
                                    serde_json::to_value(&table).unwrap_or(serde_json::Value::Null);
                                let _ = lan_app_handle.emit("tables:status-changed", payload);
                                let _ =
                                    lan_app_handle.emit("tabs:changed", serde_json::Value::Null);
                            }
                        }
                        // Lease traffic. TableSyncEvent gained these three
                        // variants in 9d46d3912 while this match kept only
                        // StatusChanged, so the arm set was non-exhaustive and
                        // the Android build died at E0004 (the whole crate is
                        // one match arm short of compiling). Acquire/release
                        // frames are judged by the tracker replica first and
                        // announced only when accepted: the desktop server
                        // re-broadcasts raw uplink frames before its own
                        // tracker verdict, so forwarding whole announced
                        // refused acquires as held and foreign releases as
                        // released. The accepted payload still carries the
                        // acquiring terminal id the UI needs to tell whether
                        // a lock belongs to this terminal.
                        kasirmu_lan::LanEvent::Table(
                            event @ kasirmu_lan::TableSyncEvent::LockAcquired(_),
                        ) => {
                            if let Some(TableLeaseAnnouncement::Acquired(lock)) =
                                apply_judged_table_lease_event(
                                    &mut table_leases,
                                    &event,
                                    now_epoch_ms(),
                                )
                            {
                                let _ = lan_app_handle.emit("tables:lock-acquired", &lock);
                            }
                        }
                        kasirmu_lan::LanEvent::Table(
                            event @ kasirmu_lan::TableSyncEvent::LockReleased(_),
                        ) => {
                            if let Some(TableLeaseAnnouncement::Released(rel)) =
                                apply_judged_table_lease_event(
                                    &mut table_leases,
                                    &event,
                                    now_epoch_ms(),
                                )
                            {
                                let _ = lan_app_handle.emit("tables:lock-released", &rel);
                            }
                        }
                        kasirmu_lan::LanEvent::Table(
                            kasirmu_lan::TableSyncEvent::ClaimRequested(claim),
                        ) => {
                            // Announce only a claim that names a table, a
                            // requester, and a believable request time, like
                            // the desktop uplink arm: this emit used to run
                            // unconditionally, so an implausible claim
                            // announced a handover nobody could act on.
                            // The decision lives in
                            // `table_claim_should_announce` below.
                            if table_claim_should_announce(&claim, now_epoch_ms()) {
                                let _ = lan_app_handle.emit("tables:claim-requested", &claim);
                            } else {
                                tracing::warn!(
                                    table_id = %claim.table_id,
                                    requester = %claim.requester_terminal_id,
                                    "refusing an implausible replicated table claim request"
                                );
                            }
                        }
                        kasirmu_lan::LanEvent::Kds(kds_ev) => {
                            // Announce only an event this store attempted
                            // or applied, like the CRDT, lease, table-status,
                            // and discovery arms: the emit used to run
                            // unconditionally, so an order-ready the
                            // forward-only machine refused announced a
                            // board change that never landed. The decision
                            // lives in `lan_kds`.
                            let outcome = {
                                let db = lan_db.lock().await;
                                let store = kasirmu_core::db::Store::new(&db);
                                match &kds_ev {
                                    kasirmu_lan::KdsSyncEvent::OrderPlaced(placed) => {
                                        // Plausibility, then the landed
                                        // verdict, not the attempt: a
                                        // ticket naming no order or sale,
                                        // carrying no lines, or stamped
                                        // unparseably is refused or lands
                                        // nothing announceable, like an
                                        // implausible table claim, and a
                                        // plausible ticket refused for a
                                        // line resident on another ticket
                                        // (or lost at ingest) landed
                                        // nothing either. Apply still
                                        // runs; only the announcement is
                                        // gated.
                                        let outcome =
                                            KdsEventOutcome::from_placed_plausibility(placed);
                                        if !outcome.should_announce() {
                                            tracing::warn!(
                                                order = %placed.kds_order_id,
                                                "refusing to announce an implausible replicated KDS ticket"
                                            );
                                        }
                                        outcome.with_landed(crate::kds_ticket::apply_placed(
                                            &db, placed,
                                        ))
                                    }
                                    kasirmu_lan::KdsSyncEvent::LineItemBumped(bump) => {
                                        // The verdict, not the attempt: a
                                        // replayed bump the forward-only
                                        // machine absorbs changed nothing.
                                        KdsEventOutcome::from_apply_verdict(
                                            crate::kds_ticket::apply_line_bumped(&db, bump),
                                        )
                                    }
                                    kasirmu_lan::KdsSyncEvent::OrderReady(ready) => {
                                        let result = store.try_apply_remote_kds_status(
                                            &ready.kds_order_id,
                                            "ready",
                                        );
                                        if let Err(e) = &result {
                                            // A refusal is the forward-only machine
                                            // doing its job on a late or replayed
                                            // event; only a real failure is worth
                                            // a log, and neither changed the board.
                                            tracing::warn!(
                                                error = %e,
                                                order = %ready.kds_order_id,
                                                "failed to apply a replicated KDS ready"
                                            );
                                        }
                                        KdsEventOutcome::from_ready_result(&result)
                                    }
                                    kasirmu_lan::KdsSyncEvent::Recalled(recalled) => {
                                        // The verdict, not the attempt: a
                                        // refused line-scoped recall and a
                                        // stale recall changed nothing.
                                        KdsEventOutcome::from_apply_verdict(
                                            crate::kds_ticket::apply_recalled(&db, recalled),
                                        )
                                    }
                                }
                            };
                            if outcome.should_announce() {
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            }
                        }
                        kasirmu_lan::LanEvent::Crdt(
                            kasirmu_lan::CrdtSyncEvent::DeltaBroadcast(delta),
                        ) => {
                            // Announce only a batch this store accepted, like the
                            // table-lease arm above: the emit used to run
                            // unconditionally, so a foreign tenant's skipped
                            // batch and a batch whose apply failed were both
                            // announced as `sync:crdt-delta-received` even
                            // though nothing landed in this store.
                            let mut announce = false;
                            {
                                let db = lan_db.lock().await;
                                // LAN-DELTA-APPLIED-TO-EVERY-STORE-01: one batch belongs
                                // to one tenant. The desktop lane has compared the batch's
                                // tenant with each open store's `license.tenant_id` since
                                // `ec928a409`; mobile applied every delta to its single
                                // store regardless, so another tenant's batch landed here
                                // (and carried the wire's tenant into this store's outbox).
                                // An unstamped store or batch keeps applying — the legacy
                                // behaviour — so replication does not stop on installs that
                                // were never stamped.
                                // Judge EVERY item, not just the first:
                                // apply_crdt_delta_batch inserts the whole
                                // batch into this store's outbox, so a
                                // batch led by this store's item (or a
                                // blank one) smuggled another tenant's
                                // mutations in behind it. Blank items are
                                // unstamped and keep the legacy apply; a
                                // batch mixing two stamped tenants
                                // belongs to no single store. Trimming
                                // both sides keeps a padded stored/wire
                                // tenant matching the same tenant
                                // unpadded.
                                // An unreadable stamp refuses the batch:
                                // flattening the read error to "unstamped"
                                // applied a foreign tenant's batch under
                                // the legacy rule (see `lan_crdt`).
                                match crdt_batch_belongs_or_refuse(
                                    kasirmu_core::Settings::get(&db, "license.tenant_id"),
                                    delta.batch.iter().map(|item| item.tenant_id.as_str()),
                                ) {
                                    Ok(belongs) => {
                                        // One transaction for the batch, integer
                                        // priority tier, and a failed write is
                                        // reported rather than dropped.
                                        // `run_crdt_delta` never applies a foreign
                                        // batch and its outcome decides the
                                        // announcement.
                                        let store = kasirmu_core::db::Store::new(&db);
                                        let (outcome, landed) =
                                            run_crdt_delta_counting(belongs, || {
                                                store.apply_crdt_delta_batch(&delta.batch)
                                            });
                                        match &outcome {
                                            CrdtDeltaOutcome::Applied => {}
                                            CrdtDeltaOutcome::SkippedForeignTenant => {
                                                tracing::debug!(
                                                    "skipping a replicated CRDT delta for another tenant"
                                                );
                                            }
                                            CrdtDeltaOutcome::ApplyFailed(e) => {
                                                tracing::warn!(
                                                    error = %e,
                                                    "failed to apply a replicated CRDT delta batch"
                                                );
                                            }
                                        }
                                        announce = landed;
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            error = %e,
                                            "refusing a replicated CRDT delta batch: this store's tenant stamp could not be read"
                                        );
                                    }
                                }
                            }
                            if announce {
                                let _ = lan_app_handle.emit(
                                    "sync:crdt-delta-received",
                                    serde_json::to_value(&delta).unwrap_or_default(),
                                );
                            }
                        }
                        kasirmu_lan::LanEvent::RawJson(raw) => match classify_raw_lan_event(&raw) {
                            RawLanEvent::CourseFired(val) => {
                                let _ = lan_app_handle.emit("kds:course-fired", &val);
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            }
                            RawLanEvent::SaleCompleted => {
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            }
                            RawLanEvent::Other => {}
                        },
                        kasirmu_lan::LanEvent::Discovery(discovery) => {
                            // Announce only a snapshot this store applied
                            // or attempted to ingest, like the CRDT,
                            // lease, and table-status arms above: the
                            // emits used to run whenever a snapshot field
                            // was present, so a failed table apply, a
                            // zero-row table
                            // snapshot, an empty queue, and a queue whose
                            // every ticket ingest would refuse all announced
                            // a change that never landed. The decisions
                            // live in `lan_discovery`.
                            if let Some(queue) = discovery.active_queue {
                                let outcome = {
                                    let db = lan_db.lock().await;
                                    // Same wire-quantity gate as the placed
                                    // event above, applied per ticket in
                                    // `kds_ticket` where it is testable: a
                                    // snapshot ticket reaches ingest whole,
                                    // so impossible quantities would land
                                    // verbatim on the kitchen queue. The
                                    // landed count folds into the outcome:
                                    // a snapshot whose every ticket was
                                    // refused (a line resident on another
                                    // ticket, a store failure) landed
                                    // nothing to announce.
                                    let landed = crate::kds_ticket::apply_discovered_queue(
                                        &db,
                                        &queue.tickets,
                                    );
                                    DiscoveredQueueOutcome::from_snapshot_tickets(
                                        true,
                                        &queue.tickets,
                                    )
                                    .with_landed_count(landed)
                                };
                                if outcome.should_announce() {
                                    crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                                }
                            }
                            if let Some(tables) = discovery.table_states {
                                let outcome = {
                                    let db = lan_db.lock().await;
                                    let store = kasirmu_core::db::Store::new(&db);
                                    // LAN-01 follow-up (1): apply the snapshot
                                    // monotonically (unknown rows created, known
                                    // rows only when newer) instead of
                                    // overwriting unconditionally. Rows
                                    // carrying a garbled table id or sale
                                    // link are refused per row first, in
                                    // `lan_discovery`: core stores the link
                                    // verbatim and mints a fresh UUID for a
                                    // blank id, so such a row wedged the
                                    // floor plan or spawned a phantom
                                    // table on every reconnect.
                                    let tables = applyable_discovered_tables(&tables);
                                    DiscoveredTablesOutcome::from_apply_result(
                                        store.apply_discovered_tables(&tables),
                                    )
                                };
                                if let DiscoveredTablesOutcome::ApplyFailed(e) = &outcome {
                                    tracing::warn!(
                                        error = %e,
                                        "failed to apply a discovered table snapshot"
                                    );
                                }
                                if outcome.should_announce() {
                                    // `tabs:changed` is the floor plan's
                                    // reload signal. The old announce was
                                    // a null `tables:status-changed`
                                    // payload, which the floor-plan
                                    // listener ignores (it maps a carried
                                    // row by id), so an applied snapshot
                                    // never refreshed the floor plan.
                                    let _ = lan_app_handle
                                        .emit("tabs:changed", serde_json::Value::Null);
                                }
                            }
                            if let Some(leases) = discovery.active_leases {
                                // The snapshot is the desktop tracker's
                                // accepted set: reconcile the replica to it
                                // (dropping pre-drop leases, keeping each
                                // lease's remaining ttl) and announce the
                                // releases and acquires it decided.
                                let reconciliation = reconcile_discovered_leases(
                                    &mut table_leases,
                                    &leases,
                                    now_epoch_ms(),
                                );
                                // Releases first: a lease gone while
                                // disconnected (or re-claimed under a
                                // new holder/cart) must clear its old
                                // UI entry before any new acquire
                                // lands, or the phantom holder warns
                                // until its announced TTL runs out.
                                for release in &reconciliation.released {
                                    let _ = lan_app_handle.emit("tables:lock-released", release);
                                }
                                for lease in &reconciliation.acquired {
                                    let _ = lan_app_handle.emit("tables:lock-acquired", lease);
                                }
                            }
                        }
                    }
                }
                if config_changed {
                    // Stop the old client before the next pass dials:
                    // left running it would keep reconnecting with the
                    // stale configuration beside its replacement, and
                    // the uplink handle would point at whichever of
                    // the two was stored last.
                    client_handle.stop();
                    clear_lan_client_handle();
                    tracing::info!(
                        "lan_client: stored configuration changed; restarting the LAN session"
                    );
                }
            }

            // A session that lasted decides the next wait: healthy resets the
            // ladder, a flap doubles it, and "nothing configured" holds it at the
            // base so a later configuration is picked up within seconds.
            backoff = if config_changed {
                LAN_BACKOFF_BASE
            } else {
                reconnect_delay(backoff, had_config, attempt_started.elapsed())
            };
            tokio::time::sleep(backoff).await;
        }
    });
    Ok(())
}

/// Read the stored LAN configuration and run the dial decision.
/// `None` is "sit this pass out": no server configured, or the
/// unreadable-key refusal. The db and terminal id are the Arcs
/// captured at configure time, so a missing AppState can no
/// longer masquerade as an unconfigured pairing. Pass top and
/// in-session recheck share this, so a live session is judged
/// against exactly the bytes a fresh dial would use.
async fn read_lan_config(
    db: &std::sync::Arc<tokio::sync::Mutex<rusqlite::Connection>>,
    terminal_id: &std::sync::Arc<tokio::sync::Mutex<Option<String>>>,
    unreadable_psk_logged: &mut bool,
    unreadable_config_logged: &mut bool,
    malformed_config_logged: &mut bool,
    noise_identity_unavailable_logged: &mut bool,
) -> Option<kasirmu_lan::LanClientConfig> {
    // Snapshot the terminal id BEFORE locking db, and release it
    // before the db guard exists: the bridge feature toggle holds
    // the terminal-id guard across its global-db acquisition over
    // these same Arcs, so holding db while awaiting the terminal
    // id inverts that order and deadlocks both -- with every POS
    // command queued behind the db lock. This read runs on the
    // 15 s recheck and every reconnect pass, so it must never be
    // the inverter. Normalize, never verbatim: the cache can hold
    // blank/padded legacy provisioning id adopted after boot, which
    // as device_id would share a blank LAN identity or never match
    // the trimmed id peers pin.
    let terminal_id = crate::state::normalize_terminal_id(terminal_id.lock().await.clone());
    let db = db.lock().await;
    // Trim before dialling: a pasted address with surrounding
    // whitespace passed the blank filter but failed every
    // TcpStream::connect verbatim, leaving LAN sync dead. A failed
    // read is classified in `lan_dial`: it sits the pass out (and
    // ends a live session on recheck) like an unconfigured
    // pairing, but logs once per streak instead of looking like one.
    let addr_read = crate::lan_dial::server_addr_from_read(
        kasirmu_core::Settings::get(&db, "lan_client.server_addr"),
        *unreadable_config_logged,
        *malformed_config_logged,
    );
    *unreadable_config_logged = addr_read.unreadable_logged;
    *malformed_config_logged = addr_read.malformed_logged;
    if addr_read.log_unreadable {
        tracing::error!(
            "lan_client: the stored LAN server address could not be read -- \
             sitting this pass out. This is a settings/database failure, \
             not an unconfigured pairing."
        );
    }
    if addr_read.log_malformed {
        tracing::error!(
            "lan_client: the stored LAN server address is not a dialable \
             host:port -- sitting this pass out. Re-enter or clear \
             lan_client.server_addr."
        );
    }
    let server_addr = addr_read.server_addr;
    // LAN-PSK-BLANK-01: one classifier, shared with the desktop's
    // bind guard, so the two halves of the handshake cannot
    // disagree about whether a key exists.
    let psk = platform_core::settings::Settings::lan_psk_state(&db);
    // The dial decision (fail-closed on an unreadable key,
    // log-once per streak) lives in `lan_dial`, where it is
    // testable; this loop only reads settings and logs. The
    // stable Noise identity for noise-psk-v2 (the only LAN
    // transport since v1 removal) — generated once, sealed at
    // rest, presented on every handshake so the desktop can pin
    // this tablet — is passed as a loader: the decision invokes
    // it only on a pass that dials, so an unpaired or refused
    // pass neither mints a sealed identity nor judges a corrupt
    // one. A dialling pass that finds the identity unavailable
    // logs once per streak (the loader decides, `lan_identity`),
    // not once per 15 s recheck. The store salt is announced by
    // the responder, so no pairing step provisions it.
    let mut identity_load = None;
    let decision = crate::lan_dial::decide_lan_dial(
        server_addr,
        psk,
        terminal_id,
        || {
            let mut load = load_or_create_noise_static(&db, *noise_identity_unavailable_logged);
            let secret = load.secret.take();
            identity_load = Some(load);
            secret
        },
        *unreadable_psk_logged,
    );
    drop(db);
    if let Some(load) = identity_load {
        *noise_identity_unavailable_logged = load.unavailable_logged;
        if load.log_unavailable {
            tracing::error!(
                reason = load.unavailable_reason.as_deref().unwrap_or("unknown"),
                "lan_client: LAN noise identity unavailable -- using an \
                 ephemeral LAN identity, which the desktop cannot pin, \
                 until the stored identity loads again"
            );
        }
    }
    *unreadable_psk_logged = decision.unreadable_psk_logged;
    if decision.log_unreadable_psk {
        tracing::error!(
            "lan_client: the stored LAN pre-shared key exists but cannot be \
             decrypted — refusing to dial. A None PSK connects in CLEARTEXT, \
             so retrying would silently downgrade this keyed store LAN to an \
             unauthenticated one. Re-enter or clear lan_server.psk."
        );
    }
    decision.config
}

/// Whether the stored configuration no longer matches the one a
/// live session dialled. Only stored fields compare:
/// `station_ids`/`want_queue`/`want_tables` are dial-decision
/// constants. A missing current configuration (pairing cleared, or
/// key turned unreadable) ends the session too -- a cleared
/// pairing must not stay connected applying LAN traffic.
fn lan_config_changed(
    session: &kasirmu_lan::LanClientConfig,
    current: Option<&kasirmu_lan::LanClientConfig>,
) -> bool {
    match current {
        None => true,
        Some(current) => {
            session.server_addr != current.server_addr
                || session.psk != current.psk
                || session.noise_static_secret_hex != current.noise_static_secret_hex
                || session.device_id != current.device_id
        }
    }
}

/// The next LAN event, or `None` when the client task has ended.
///
/// The client feeds this loop through a bounded broadcast channel, so
/// `recv` can also fail with `Lagged` when a burst (a discovery
/// snapshot plus a KDS rush) outruns the tablet: the oldest events
/// are dropped and the receiver resumes at the newest surviving one.
/// That is not a disconnect -- the client task is still connected --
/// so it must not end the session. Ending it here used to fall
/// through to the reconnect ladder, which started a second client
/// for the same terminal while the first kept reconnecting unstopped
/// (its handle overwritten, `stop` never called).
async fn next_lan_event(
    rx: &mut tokio::sync::broadcast::Receiver<kasirmu_lan::LanEvent>,
) -> Option<kasirmu_lan::LanEvent> {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match rx.recv().await {
            Ok(event) => return Some(event),
            Err(RecvError::Lagged(skipped)) => {
                tracing::warn!(
                    skipped,
                    "tablet LAN client lagged; dropped events, session continues"
                );
            }
            Err(RecvError::Closed) => return None,
        }
    }
}

/// Run one received CRDT batch and judge whether it may be
/// announced as received. `apply_crdt_delta_batch` counts rows
/// actually inserted: a replay (INSERT OR IGNORE) and an empty
/// batch both insert 0, so discarding that count -- the old
/// `.map(|_| ())` -- announced a replication that landed nothing
/// new, on the normal reconnect/retry shape. Only a batch that
/// belonged, applied, and inserted at least one row announces;
/// the outcome still rides back for the caller's logging. The
/// desktop arm carries the same verdict as an AlreadyHeld
/// outcome; mobile's outcome type lives in `lan_crdt`, so the
/// count is judged here instead of widening that type.
fn run_crdt_delta_counting<E>(
    belongs_to_store: bool,
    apply: impl FnOnce() -> Result<usize, E>,
) -> (CrdtDeltaOutcome<E>, bool) {
    let mut inserted = None;
    let outcome = run_crdt_delta(belongs_to_store, || {
        inserted = Some(apply()?);
        Ok(())
    });
    let landed = outcome.should_announce() && inserted.is_some_and(|rows| rows > 0);
    (outcome, landed)
}

/// Whether a replicated table-claim request may be announced to
/// the UI (`tables:claim-requested`): only when it names a table
/// and a requesting terminal in the producer identity shape
/// (matched verbatim downstream, so a blank or padded spelling
/// names nothing a holder can act on) and carries a believable
/// request time. A claim is a request, not a state change, so no
/// tracker or store verdict applies -- plausibility is the whole
/// gate, mirroring the desktop uplink arm, and an implausible
/// claim announces nothing whatever server relayed it. Believable
/// is the lease doors' bound: parseable, at or after the stamp
/// floor, and no more than five minutes ahead of this clock -- a
/// far-future or pre-floor claim is not a request anyone minted
/// honestly, and announcing it raises a handover nobody can act on.
fn table_claim_should_announce(claim: &kasirmu_lan::TableClaimRequested, now_ms: u64) -> bool {
    foundation::identity::classify_identity(&claim.table_id).is_ok()
        && foundation::identity::classify_identity(&claim.requester_terminal_id).is_ok()
        && chrono::DateTime::from_timestamp_millis(now_ms as i64).is_some_and(|now| {
            foundation::timestamp::bounded_stamp_at(&claim.requested_at, now, 300).is_ok()
        })
}

/// Judge a replicated table-lease frame's stamp, then apply it to
/// the tracker replica: only an accepted transition announces.
///
/// The stamp must parse, like the claim gate's `requested_at` and
/// the desktop uplink lease gates: the tracker judges stamps only
/// for stale-replay ordering and fails open when one cannot parse,
/// so a garbled `acquired_at` installed a live lease announced to
/// the UI and sat in the replica as the epoch both ordering guards
/// fail open against, a garbled renewal overwrote a parseable
/// epoch, and a garbled `released_at` cleared the holder's lease.
/// No producer mints a non-RFC-3339 stamp, so refusing whole loses
/// no legitimate transition; the lease is left to its TTL.
/// Likewise a present `held_cart_id`, matched verbatim downstream
/// (UI conflict key, cart-keyed release), must name a tab:
/// blank/padded/control refuses whole instead of squatting
/// uncheckably, mirroring the desktop uplink arm.
fn apply_judged_table_lease_event(
    tracker: &mut kasirmu_lan::TableLeaseTracker,
    event: &kasirmu_lan::TableSyncEvent,
    now_ms: u64,
) -> Option<TableLeaseAnnouncement> {
    let garbled = match event {
        kasirmu_lan::TableSyncEvent::LockAcquired(lock)
            if foundation::timestamp::parse_stamp(&lock.acquired_at).is_none()
                || foundation::identity::validate_optional_identity_exact(
                    "cart",
                    lock.held_cart_id.as_deref(),
                )
                .is_err() =>
        {
            Some((&lock.table_id, &lock.terminal_id, &lock.acquired_at))
        }
        kasirmu_lan::TableSyncEvent::LockReleased(rel)
            if foundation::timestamp::parse_stamp(&rel.released_at).is_none() =>
        {
            Some((&rel.table_id, &rel.terminal_id, &rel.released_at))
        }
        _ => None,
    };
    if let Some((table_id, terminal_id, stamp)) = garbled {
        tracing::warn!(
            table_id = %table_id,
            terminal = %terminal_id,
            stamp = %stamp,
            "refusing a replicated table lease frame with a garbled stamp or held cart id"
        );
        return None;
    }
    apply_table_lease_event(tracker, event, now_ms)
}

#[cfg(test)]
#[path = "setup_lan_tests.rs"]
mod tests;

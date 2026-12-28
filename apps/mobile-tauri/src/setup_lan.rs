//! Tablet LAN phases: the background image-download cache and the LAN peer
//! client that connects the tablet to the store's desktop terminal.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). The image
//! downloader keeps `$APPCACHE/images/` within its 256 MB budget on a jittered
//! cadence; the peer client is what makes multi-terminal sync real on a tablet
//! and it only runs when a LAN server was configured.

use crate::LAN_CLIENT_HANDLE;
use crate::lan_backoff::{LAN_BACKOFF_BASE, reconnect_delay};
use crate::lan_identity::load_or_create_noise_static;
use crate::state::AppState;
use foundation::identity::{crdt_batch_belongs_to_store, trimmed_identity};
use platform_core::settings::LanPskState;
use tauri::{Emitter, Manager};

pub(crate) fn configure(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let app_handle = app.handle().clone();
    // ── Background image download daemon (spec 0046b §3.7) ──
    // Computes the missing-hash set at each cycle (referenced
    // minus present on disk) and downloads primaries first,
    // up to 40 images per cycle with 2 GETs in flight; LRU
    // eviction keeps the cache within the 256 MB budget.
    // Wakes on jittered cadence (configurable via OZ_IMG_PULL_*).
    let img_app_handle = app_handle.clone();
    platform_startup::spawn_daemon("tablet image download", async move {
        let mut manager = crate::image_download::ImageDownloadManager::new();
        // Initial delay so the daemon doesn't hammer on boot.
        tokio::time::sleep(std::time::Duration::from_secs(
            crate::image_download::jitter_min(),
        ))
        .await;
        loop {
            match img_app_handle.try_state::<AppState>() {
                Some(state) => {
                    // No absolute app cache dir, no cycle: a relative
                    // fallback would download into and LRU-evict from
                    // `./images` under the launch CWD (the desktop
                    // image-push gate refuses the same fallback).
                    if let Some(cache_dir) = crate::image_download::resolve_image_download_cache_dir(
                        state.app.as_ref().map(|h| h.path().app_cache_dir()),
                    ) {
                        manager.run_cycle(&state.db, &cache_dir).await;
                    }
                }
                None => {
                    tracing::warn!("tablet image download: AppState not available — skipping");
                }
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
        loop {
            let config_opt = if let Some(state) = lan_app_handle.try_state::<AppState>() {
                let db = state.db.lock().await;
                // Trim before dialling: a pasted address with surrounding
                // whitespace passed the blank filter but failed every
                // TcpStream::connect verbatim, leaving LAN sync dead.
                let server_addr = trimmed_identity(
                    kasirmu_core::Settings::get(&db, "lan_client.server_addr")
                        .ok()
                        .flatten(),
                );
                // LAN-PSK-BLANK-01: one classifier, shared with the desktop's
                // bind guard, so the two halves of the handshake cannot
                // disagree about whether a key exists.
                let psk = platform_core::settings::Settings::lan_psk_state(&db);
                // Normalize, never verbatim: the cache can hold a
                // blank/padded legacy provisioning id adopted after
                // boot, which as device_id would share a blank LAN
                // identity or never match the trimmed id peers pin.
                let terminal_id =
                    crate::state::normalize_terminal_id(state.terminal_id.lock().await.clone());
                // Stable Noise identity for noise-psk-v2 (the only LAN
                // transport since v1 removal): generated once, sealed
                // at rest, presented on every handshake so the desktop
                // can pin this tablet. The store salt is announced by
                // the responder, so no pairing step provisions it.
                let noise_static_secret_hex = load_or_create_noise_static(&db);
                drop(db);
                match psk {
                    // MOBILE-LAN-PSK-CLEARTEXT-01: refuse the pass. Dialling
                    // with `psk: None` would carry KDS, table and CRDT traffic
                    // in cleartext off a credential that exists but cannot be
                    // read — the desktop's bind guard answers the same failure
                    // by refusing an external bind, and both sides must be loud.
                    LanPskState::Unreadable => {
                        if !unreadable_psk_logged {
                            tracing::error!(
                                "lan_client: the stored LAN pre-shared key exists but cannot be \
                                 decrypted — refusing to dial. A None PSK connects in CLEARTEXT, \
                                 so retrying would silently downgrade this keyed store LAN to an \
                                 unauthenticated one. Re-enter or clear lan_server.psk."
                            );
                            unreadable_psk_logged = true;
                        }
                        None
                    }
                    psk => {
                        unreadable_psk_logged = false;
                        server_addr.map(|addr| kasirmu_lan::LanClientConfig {
                            server_addr: addr,
                            psk: match psk {
                                LanPskState::Set(v) => Some(v),
                                _ => None,
                            },
                            noise_static_secret_hex: noise_static_secret_hex.clone(),
                            device_id: terminal_id,
                            station_ids: vec![],
                            want_queue: true,
                            want_tables: true,
                        })
                    }
                }
            } else {
                None
            };

            let had_config = config_opt.is_some();
            let attempt_started = std::time::Instant::now();
            if let Some(config) = config_opt {
                let (client_handle, mut rx) = kasirmu_lan::start_lan_client(config);
                if let Ok(mut guard) = LAN_CLIENT_HANDLE.write() {
                    *guard = Some(client_handle);
                }
                while let Ok(event) = rx.recv().await {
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
                            let applied = match lan_app_handle.try_state::<AppState>() {
                                Some(state) => {
                                    let db = state.db.lock().await;
                                    let store = kasirmu_core::db::Store::new(&db);
                                    match store
                                        .apply_remote_table_status(&sc.table, &sc.occurred_at)
                                    {
                                        Ok(applied) => applied,
                                        Err(e) => {
                                            tracing::warn!(
                                                error = %e,
                                                table_id = %sc.table.id,
                                                "failed to apply a remote table status transition"
                                            );
                                            None
                                        }
                                    }
                                }
                                None => None,
                            };
                            let payload = applied
                                .as_ref()
                                .and_then(|table| serde_json::to_value(table).ok())
                                .unwrap_or(serde_json::Value::Null);
                            let _ = lan_app_handle.emit("tables:status-changed", payload);
                            let _ = lan_app_handle.emit("tabs:changed", serde_json::Value::Null);
                        }
                        // Lease traffic. TableSyncEvent gained these three
                        // variants in 9d46d3912 while this match kept only
                        // StatusChanged, so the arm set was non-exhaustive and
                        // the Android build died at E0004 (the whole crate is
                        // one match arm short of compiling). Each is forwarded
                        // whole rather than filtered: the UI is what decides
                        // whether a lock belongs to this terminal, and it needs
                        // the acquiring terminal id to tell.
                        kasirmu_lan::LanEvent::Table(
                            kasirmu_lan::TableSyncEvent::LockAcquired(lock),
                        ) => {
                            let _ = lan_app_handle.emit("tables:lock-acquired", &lock);
                        }
                        kasirmu_lan::LanEvent::Table(
                            kasirmu_lan::TableSyncEvent::LockReleased(lock),
                        ) => {
                            let _ = lan_app_handle.emit("tables:lock-released", &lock);
                        }
                        kasirmu_lan::LanEvent::Table(
                            kasirmu_lan::TableSyncEvent::ClaimRequested(claim),
                        ) => {
                            let _ = lan_app_handle.emit("tables:claim-requested", &claim);
                        }
                        kasirmu_lan::LanEvent::Kds(kds_ev) => {
                            if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                let db = state.db.lock().await;
                                let store = kasirmu_core::db::Store::new(&db);
                                match &kds_ev {
                                    kasirmu_lan::KdsSyncEvent::OrderPlaced(placed) => {
                                        // Wire quantities are validated in
                                        // `kds_ticket`: a zero, negative or
                                        // overflowing line quantity refuses
                                        // the whole ticket rather than
                                        // landing a wrapped item_count on
                                        // the kitchen queue.
                                        match crate::kds_ticket::order_from_placed(&placed) {
                                            Some(order) => {
                                                if let Err(e) = store.ingest_kds_order(
                                                    &order,
                                                    &placed.items,
                                                    &placed.stations,
                                                ) {
                                                    tracing::warn!(error = %e, order = %order.id, "failed to ingest a replicated KDS ticket");
                                                }
                                            }
                                            None => {
                                                tracing::warn!(
                                                    order = %placed.kds_order_id,
                                                    "refusing a replicated KDS ticket with impossible line quantities"
                                                );
                                            }
                                        }
                                    }
                                    kasirmu_lan::KdsSyncEvent::LineItemBumped(bump) => {
                                        match store.try_apply_remote_kds_line_bump(
                                            &bump.line_item_id,
                                            &bump.to_status,
                                        ) {
                                            // A refusal is a stale replay the state machine absorbed
                                            // (`Ok(false)`); only a real failure deserves a log line.
                                            Ok(_) => {}
                                            Err(e) => tracing::warn!(
                                                error = %e,
                                                line = %bump.line_item_id,
                                                "failed to apply a replicated KDS line bump"
                                            ),
                                        }
                                    }
                                    kasirmu_lan::KdsSyncEvent::OrderReady(ready) => {
                                        match store.try_apply_remote_kds_status(
                                            &ready.kds_order_id,
                                            "ready",
                                        ) {
                                            // A refusal is the forward-only machine doing its job on a late
                                            // or replayed event; only a real failure is worth a log.
                                            Ok(_) => {}
                                            Err(e) => tracing::warn!(
                                                error = %e,
                                                order = %ready.kds_order_id,
                                                "failed to apply a replicated KDS ready"
                                            ),
                                        }
                                    }
                                    kasirmu_lan::KdsSyncEvent::Recalled(recalled) => {
                                        // KDS-03: a served ticket must take
                                        // the recall writer, not the
                                        // forward-only one.
                                        if let Err(e) = store.apply_remote_kds_recall_at(
                                            &recalled.kds_order_id,
                                            &recalled.recall_to,
                                            Some(recalled.occurred_at.as_str()),
                                        ) {
                                            tracing::warn!(
                                                error = %e,
                                                order = %recalled.kds_order_id,
                                                "failed to apply a replicated KDS recall"
                                            );
                                        }
                                    }
                                }
                            }
                            crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                        }
                        kasirmu_lan::LanEvent::Crdt(
                            kasirmu_lan::CrdtSyncEvent::DeltaBroadcast(delta),
                        ) => {
                            if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                let db = state.db.lock().await;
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
                                let store_tenant = trimmed_identity(
                                    kasirmu_core::Settings::get(&db, "license.tenant_id")
                                        .ok()
                                        .flatten(),
                                );
                                if !crdt_batch_belongs_to_store(
                                    store_tenant.as_deref(),
                                    delta.batch.iter().map(|item| item.tenant_id.as_str()),
                                ) {
                                    tracing::debug!(
                                        "skipping a replicated CRDT delta for another tenant"
                                    );
                                } else {
                                    // One transaction for the batch, integer priority tier,
                                    // and a failed write is reported rather than dropped.
                                    let store = kasirmu_core::db::Store::new(&db);
                                    if let Err(e) = store.apply_crdt_delta_batch(&delta.batch) {
                                        tracing::warn!(
                                            error = %e,
                                            "failed to apply a replicated CRDT delta batch"
                                        );
                                    }
                                }
                            }
                            let _ = lan_app_handle.emit(
                                "sync:crdt-delta-received",
                                serde_json::to_value(&delta).unwrap_or_default(),
                            );
                        }
                        kasirmu_lan::LanEvent::RawJson(raw) => {
                            if raw.contains("order.course_fired") {
                                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                                    let _ = lan_app_handle.emit("kds:course-fired", &val);
                                }
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            } else if raw.contains("sale.completed") {
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            }
                        }
                        kasirmu_lan::LanEvent::Discovery(discovery) => {
                            if let Some(queue) = discovery.active_queue {
                                if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                    let db = state.db.lock().await;
                                    let store = kasirmu_core::db::Store::new(&db);
                                    for ticket in queue.tickets {
                                        // Same wire-quantity gate as the
                                        // placed event above: a snapshot
                                        // ticket reaches ingest whole, so
                                        // impossible quantities would land
                                        // verbatim on the kitchen queue.
                                        if !crate::kds_ticket::discovered_quantities_plausible(
                                            &ticket.order,
                                            &ticket.line_items,
                                        ) {
                                            tracing::warn!(
                                                order = %ticket.order.id,
                                                "refusing a discovered KDS ticket with impossible line quantities"
                                            );
                                            continue;
                                        }
                                        if let Err(e) = store.ingest_kds_order(
                                            &ticket.order,
                                            &ticket.line_items,
                                            &ticket.stations,
                                        ) {
                                            tracing::warn!(error = %e, order = %ticket.order.id, "failed to ingest a discovered KDS ticket");
                                        }
                                    }
                                }
                                crate::ipc_specta::emit_kds_orders_changed(&lan_app_handle);
                            }
                            if let Some(tables) = discovery.table_states {
                                if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                    let db = state.db.lock().await;
                                    let store = kasirmu_core::db::Store::new(&db);
                                    // LAN-01 follow-up (1): apply the snapshot
                                    // monotonically (unknown rows created, known
                                    // rows only when newer) instead of
                                    // overwriting unconditionally.
                                    if let Err(e) = store.apply_discovered_tables(&tables) {
                                        tracing::warn!(
                                            error = %e,
                                            "failed to apply a discovered table snapshot"
                                        );
                                    }
                                }
                                let _ = lan_app_handle
                                    .emit("tables:status-changed", serde_json::Value::Null);
                            }
                            if let Some(leases) = discovery.active_leases {
                                for lease in &leases {
                                    let _ = lan_app_handle.emit("tables:lock-acquired", lease);
                                }
                            }
                        }
                    }
                }
            }

            // A session that lasted decides the next wait: healthy resets the
            // ladder, a flap doubles it, and "nothing configured" holds it at the
            // base so a later configuration is picked up within seconds.
            backoff = reconnect_delay(backoff, had_config, attempt_started.elapsed());
            tokio::time::sleep(backoff).await;
        }
    });
    Ok(())
}

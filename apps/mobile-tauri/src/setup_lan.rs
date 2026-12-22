//! Tablet LAN phases: the background image-download cache and the LAN peer
//! client that connects the tablet to the store's desktop terminal.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). The image
//! downloader keeps `$APPCACHE/images/` within its 256 MB budget on a jittered
//! cadence; the peer client is what makes multi-terminal sync real on a tablet
//! and it only runs when a LAN server was configured.

use crate::LAN_CLIENT_HANDLE;
use crate::state::AppState;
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
                    let cache_dir = state
                        .app
                        .as_ref()
                        .map(|h| {
                            h.path()
                                .app_cache_dir()
                                .unwrap_or_else(|_| std::path::PathBuf::from("."))
                        })
                        .unwrap_or_else(|| std::path::PathBuf::from("."));
                    manager.run_cycle(&state.db, &cache_dir).await;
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
        let mut backoff_check = std::time::Duration::from_secs(5);
        loop {
            let config_opt = if let Some(state) = lan_app_handle.try_state::<AppState>() {
                let db = state.db.lock().await;
                let server_addr = kasirmu_core::Settings::get(&db, "lan_client.server_addr")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty());
                let psk = platform_core::settings::Settings::get_lan_server_psk(&db)
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty());
                let terminal_id = state.terminal_id.lock().await.clone();
                drop(db);
                server_addr.map(|addr| kasirmu_lan::LanClientConfig {
                    server_addr: addr,
                    psk,
                    device_id: terminal_id,
                    station_ids: vec![],
                    want_queue: true,
                    want_tables: true,
                })
            } else {
                None
            };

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
                                        let order = kasirmu_core::KdsOrder {
                                            id: placed.kds_order_id.clone(),
                                            sale_id: placed.sale_id.clone(),
                                            store_id: placed.store_id.clone(),
                                            target_instance_id: placed.stations.first().cloned(),
                                            status: "pending".to_string(),
                                            items_summary: placed
                                                .items
                                                .iter()
                                                .map(|i| format!("{}x {}", i.qty, i.display_name))
                                                .collect::<Vec<_>>()
                                                .join(", "),
                                            item_count: placed.items.iter().map(|i| i.qty).sum(),
                                            display_number: placed.display_number,
                                            ticket_prefix: placed.ticket_prefix.clone(),
                                            received_at: placed.occurred_at.clone(),
                                            started_at: None,
                                            ready_at: None,
                                            served_at: None,
                                            prep_time_seconds: 0,
                                            kitchen_zone: Some("kitchen".to_string()),
                                            notes: placed.notes.clone(),
                                            table_number: placed.table_number.clone(),
                                            priority: placed.priority,
                                        };
                                        if let Err(e) = store.ingest_kds_order(
                                            &order,
                                            &placed.items,
                                            &placed.stations,
                                        ) {
                                            tracing::warn!(error = %e, order = %order.id, "failed to ingest a replicated KDS ticket");
                                        }
                                    }
                                    kasirmu_lan::KdsSyncEvent::LineItemBumped(bump) => {
                                        let _ = store.update_kds_line_item_status(
                                            &bump.line_item_id,
                                            &bump.to_status,
                                        );
                                    }
                                    kasirmu_lan::KdsSyncEvent::OrderReady(ready) => {
                                        let _ =
                                            store.update_kds_status(&ready.kds_order_id, "ready");
                                    }
                                    kasirmu_lan::KdsSyncEvent::Recalled(recalled) => {
                                        // KDS-03: a served ticket must take
                                        // the recall writer, not the
                                        // forward-only one.
                                        if let Err(e) = store.apply_remote_kds_recall(
                                            &recalled.kds_order_id,
                                            &recalled.recall_to,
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
                            let _ =
                                lan_app_handle.emit("kds:orders-changed", serde_json::Value::Null);
                        }
                        kasirmu_lan::LanEvent::Crdt(
                            kasirmu_lan::CrdtSyncEvent::DeltaBroadcast(delta),
                        ) => {
                            if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                let mut db = state.db.lock().await;
                                if let Ok(tx) = db.transaction() {
                                    for item in &delta.batch {
                                        let _ = tx.execute(
                                                        "INSERT OR IGNORE INTO offline_queue
                                                         (id, action, payload, status, retry_count, tenant_id, created_at, priority, origin_terminal_id)
                                                         VALUES (?1, ?2, ?3, 'pending', 0, ?4, ?5, ?6, ?7)",
                                                        rusqlite::params![
                                                            item.id,
                                                            item.action,
                                                            item.payload,
                                                            item.tenant_id,
                                                            item.created_at,
                                                            item.priority.as_str(),
                                                            item.origin_terminal_id,
                                                        ],
                                                    );
                                    }
                                    let _ = tx.commit();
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
                                let _ = lan_app_handle
                                    .emit("kds:orders-changed", serde_json::Value::Null);
                            } else if raw.contains("sale.completed") {
                                let _ = lan_app_handle
                                    .emit("kds:orders-changed", serde_json::Value::Null);
                            }
                        }
                        kasirmu_lan::LanEvent::Discovery(discovery) => {
                            if let Some(queue) = discovery.active_queue {
                                if let Some(state) = lan_app_handle.try_state::<AppState>() {
                                    let db = state.db.lock().await;
                                    let store = kasirmu_core::db::Store::new(&db);
                                    for ticket in queue.tickets {
                                        if let Err(e) = store.ingest_kds_order(
                                            &ticket.order,
                                            &ticket.line_items,
                                            &ticket.stations,
                                        ) {
                                            tracing::warn!(error = %e, order = %ticket.order.id, "failed to ingest a discovered KDS ticket");
                                        }
                                    }
                                }
                                let _ = lan_app_handle
                                    .emit("kds:orders-changed", serde_json::Value::Null);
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

            tokio::time::sleep(backoff_check).await;
            backoff_check = std::cmp::min(backoff_check * 2, std::time::Duration::from_secs(30));
        }
    });
    Ok(())
}

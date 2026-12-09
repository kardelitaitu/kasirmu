/*
last audited 25-07-26 by RSA-Agent (desktop-tauri slice C: lib verified)
crate: desktop-tauri | status: SAFE | lint: CLEAN
findings: clean — Tauri builder with plugin registrations, documented invoke_handler ordering convention, test-only Windows manifest link_section with full documentation; no unsafe in production paths
next: none | perf: N/A
*/
//! Tauri v2 application entry point.
//!
//! Wires the [`AppState`] (DB connection, driver registry, config) into the
//! Tauri builder, registers all `#[tauri::command]` handlers, and starts the
//! runtime. Mobile builds use the same code via `#[cfg_attr(mobile,
//! tauri::mobile_entry_point)]`.
//!
//! Adding a new command:
//! 1. Define `pub async fn` with `#[tauri::command]` in `commands/<feature>.rs`.
//! 2. Add it to the `invoke_handler!` macro below in the same order as the
//!    `commands` module re-exports.
//! 3. Document the command in the `tauri-ipc` skill.
//!
//! After the Wave E/F extraction, `kasirmu-bridge` carries the command logic; this
//! shell keeps the daemon-residue modules (local_api, pg_sync) and the 453-entry
//! `tauri::generate_handler` list (measured 2026-09-14) — re-measure it with
//! `python scripts/verify-ipc-parity.py` instead of trusting the number here.

/// All `#[tauri::command]` handlers, organised by domain.
pub mod commands;
/// Background email report scheduler.
pub mod email_scheduler;
/// Single error type for every Tauri command.
pub mod error;
/// Image push scheduler daemon (spec 0046b §3.6) — drains the local
/// `image_push_queue` to the cloud batch endpoint on a jittered cadence.
mod image_push;
/// LAN event forwarding for multi-terminal setups.
///
/// Multi-terminal: each POS terminal runs its own process with its own
/// AppState. The LAN server broadcasts events (KDS orders, stock changes)
/// to all connected terminals in the same store. Terminal identification
/// happens at startup via device_id lookup (see state.rs).
pub mod lan_server;
/// Loopback local REST API server (embedded `kasirmu-api` router) — lets
/// merchants run their own scripts against this register. Off by
/// default; enabled via Settings → Local API.
pub mod local_api;
/// Boot-time consumer of a pending restore request (C8, slice S4a).
///
/// Runs from the setup closure below, BEFORE [`state::AppState::new`] opens the
/// database — the only moment a restore swap is safe, because nothing has yet
/// cloned the connection into the detached daemons that cannot be forced closed.
mod recovery;
// The young-instance guard lives in platform-instance-guard now: the tablet shell calls
// the same implementation from its own entry point.
/// Global application state (DB, kernel, sync daemon, registry).
pub mod state;

/// Debug-only bootstrap that connects the desktop client to the local
/// dev sync server (`scripts/start-local-sync.bat` → `:3099`) without
/// manual Settings configuration. Excluded from release builds.
///
/// TEMPORARILY DISABLED (2026-08-16): the auto-provision call site in
/// `setup` is commented out while testing against the deployed cloud
/// server, so this module's entry points are dead in non-test builds. The
/// module stays compiled (with `#[allow(dead_code)]`) so its unit tests
/// keep running; remove this attribute when the call site is restored.
#[cfg(debug_assertions)]
#[allow(dead_code)]
mod sync_bootstrap;

/// Embed `Microsoft.Windows.Common-Controls` v6 dependency into the
/// test binary's manifest via an MSVC `.drectve` linker directive
/// section.  Required by `WebView2Loader.dll` at startup, which the
/// test binary otherwise lacks (it bypasses `tauri-bundler`).
///
/// `/MANIFESTINPUT` causes `CVT1100: duplicate resource` on `[[bin]]`
/// test targets; `/MANIFESTDEPENDENCY` in `build.rs` fails with
/// `LNK1181` because Cargo splits the argument on spaces.  The
/// `.drectve` section injects the directives directly into the object
/// file, bypassing Cargo's argument parsing entirely.
///
/// See: https://github.com/orgs/tauri-apps/discussions/11179
///
/// **NOTE:** If you modify the byte string below, update the array size
/// (currently 168).  The compiler error message will report the exact
/// expected size if there's a mismatch.
// SAFETY: `link_section = ".drectve"` is a Windows-MSVC linker directive
// section. `unsafe` is required only because the attribute names a raw
// section; nothing here dereferences a pointer or crosses an FFI boundary.
// The static is `#[used]`, `#[cfg(test)]`-gated and never read by Rust code —
// it exists so the test binary links the Common-Controls v6 manifest.
#[cfg(all(test, windows, target_env = "msvc"))]
#[used]
#[unsafe(link_section = ".drectve")]
#[rustfmt::skip]
static TEST_MANIFEST_DIRECTIVES: [u8; 168] = *b" /MANIFESTDEPENDENCY:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\"\x00";

use crate::error::AppError;
use crate::state::AppState;
use kasirmu_security::mask::mask_token;
use tauri::{Emitter, Manager};

/// Application entry point, called by `main.rs`.
///
/// Initialises logging, loads the database, starts the sync daemon,
/// registers all Tauri commands, and starts the event loop. Mobile
/// builds use the same code via `#[cfg_attr(mobile, tauri::mobile_entry_point)]`.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[allow(deprecated)]
pub fn run() {
    // Claim the process-level instance guard before the Tauri runtime, the WebView or the
    // store open, so a second launch exits instead of racing for the same EBWebView profile
    // and the same kasir.db.
    let _instance_guard = match platform_instance_guard::acquire() {
        platform_instance_guard::Acquisition::Acquired(guard) => guard,
        platform_instance_guard::Acquisition::AlreadyRunning => {
            std::process::exit(0);
        }
    };

    // Initialise tokio-console before any other tracing setup.
    platform_startup::console::init_console_subscriber();

    // Structured logging is initialised in the `setup` closure below — see
    // the note there. It used to live here, as `kasirmu_logging::try_init()`,
    // which writes to stdout only: captured nowhere on a double-clicked
    // install. The file sink needs a writable per-install directory, and the
    // only resolver that knows the right path on every platform needs an
    // `AppHandle`, which does not exist until `setup`. Nothing logs between
    // here and there.

    let result: Result<(), AppError> = tauri::Builder::default()
        // NOTE: the single-instance guard is NOT a plugin. `single_instance::acquire()` above runs
        // before the runtime exists, which is the only place it can be reliable: the plugin checked
        // `GetLastError()` and then guarded its own exit on `FindWindowW` finding a window, so during
        // a fast reload it fell through and the second process went on to race for `EBWebView` and
        // `kasir.db` (journal, 2026-09-28). Keeping both would leave the unreliable one in the tree.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // ── Structured logging: file sink first, stdout fallback ──────
            // Wiring landed 2026-09-29. `try_init_with_file_or_stdout` runs
            // the LOG-2 directory pre-flight and keeps the first working sink:
            // the platform-resolved log dir (rolling hourly files, 30-day
            // retention) when it is writable, stdout when it is not. This is
            // the first statement so every later log line in `setup` — recovery,
            // at-rest key, migrations — reaches the file.
            let log_dir = match app.path().app_log_dir() {
                Ok(dir) => Some(dir),
                Err(error) => {
                    eprintln!(
                        "[kasirmu] app log dir unavailable ({error}); logging to stdout only"
                    );
                    None
                }
            };
            let _ = kasirmu_logging::try_init_with_file_or_stdout(
                log_dir.as_deref(),
                "kasirmu",
                30,
            );

            // ── Crash telemetry panic hook (Phase 2.2) ────────────────────
            kasirmu_bridge::diagnostics::install_panic_hook(log_dir.clone());

            // ── Pending restore request (C8, slice S4a) ───────────────────
            // Consumed BEFORE `AppState::new` below, which opens the database
            // and runs migrations. This is the only moment the swap is safe:
            // the live `Arc<Mutex<Connection>>` is cloned into daemons spawned
            // detached with no handle registry, so a later in-process swap
            // would fight every one of them.
            //
            // A failed recovery must never become a failure to start. The
            // module returns an outcome rather than an error, every outcome is
            // logged here, and a refusal leaves the request in place for an
            // operator while the app boots on the existing database.
            match state::resolve_db_path(app.handle()) {
                Ok(db_path) => match recovery::consume_pending_restore(&db_path) {
                    recovery::Outcome::NothingPending => {}
                    recovery::Outcome::AlreadyClaimed => {
                        tracing::warn!(
                            db = %db_path.display(),
                            "a restore request is pending but another boot holds the lock; leaving it alone"
                        );
                    }
                    recovery::Outcome::Restored { candidate, snapshot } => {
                        tracing::info!(
                            db = %db_path.display(),
                            candidate = %candidate.display(),
                            snapshot = %snapshot.display(),
                            "pending restore request consumed — the database was replaced before it was opened"
                        );
                    }
                    recovery::Outcome::Refused { reason } => {
                        tracing::error!(
                            db = %db_path.display(),
                            reason = %reason,
                            "a pending restore request was refused; booting on the existing database and leaving the request in place"
                        );
                    }
                },
                Err(error) => {
                    tracing::error!(
                        error = %error,
                        "cannot resolve the database path to check for a pending restore request; booting normally"
                    );
                }
            }

            // ── Per-install at-rest key (C1, slice S2b-2b) ────────────────
            // Installed BEFORE `AppState::new` below, which opens the database
            // and is followed by the daemons that decrypt portable credentials
            // (sync API key, terminal secret, PG password, rate key, LAN PSK,
            // SMTP password, and the two PII columns).
            //
            // ORDER IS LOAD-BEARING. `portable_key` selects the derivation at
            // call time, so a read that happens before this line uses the legacy
            // derivation; on an install that already has rows written under the
            // per-install key, that read FAILS for data which is perfectly
            // intact. Installing late is worse than not installing at all.
            //
            // Synchronous, and every outcome is logged rather than propagated: a
            // machine with no usable keychain must still start, because with no
            // key installed the at-rest families derive exactly as they did
            // before this seam existed. See `kasirmu_bridge::security`.
            match kasirmu_bridge::security::install_at_rest_key() {
                kasirmu_bridge::security::InstallKeyOutcome::Ready { installed_now, source } => {
                    tracing::info!(
                        installed_now,
                        source = ?source,
                        "per-install at-rest key installed"
                    );
                }
                kasirmu_bridge::security::InstallKeyOutcome::RefusedNonDurableKeyring => {
                    // Hazard H3. Not an error: the keyring on this machine
                    // cannot hold a key across a restart, so generating one
                    // would orphan every row written under it — including two
                    // families that have no production setter to re-enter.
                    tracing::warn!(
                        "the OS keychain is not durable on this machine, so no \
                         per-install at-rest key was created; at-rest values keep \
                         using the previous derivation"
                    );
                }
                kasirmu_bridge::security::InstallKeyOutcome::Unavailable(reason) => {
                    tracing::warn!(
                        reason = %reason,
                        "could not reach the OS keychain for the per-install at-rest \
                         key; at-rest values keep using the previous derivation"
                    );
                }
                // `InstallKeyOutcome` is `#[non_exhaustive]`, so a future variant
                // must not break this build. Nothing here is fatal by design, so
                // an unknown arm degrades to the same safe statement as the two
                // above rather than aborting a boot it cannot classify.
                other => {
                    tracing::warn!(
                        outcome = ?other,
                        "unrecognised per-install at-rest key outcome; at-rest values \
                         keep using the previous derivation"
                    );
                }
            }

            let state = AppState::new(app.handle())
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;

            // ── Module system lifecycle (shared startup) ──────────────
            platform_startup::init_module_system(&state.kernel, &state.db_path)?;

            // ── Exchange-rate auto-sync daemon (started for the first time) ─
            // Landed 2026-09-29: `init_rate_sync` had zero callers in every
            // shell, so the daemon existed, was audited, and never ran. It is
            // inert until `rate_sync.enabled` is on (default "0", so no
            // network call on an untouched install), re-reads that setting and
            // `rate_sync.interval` every cycle, and ticks before sleeping —
            // details in `platform/startup/src/rate_sync.rs`. Opening its own
            // WAL connection rather than sharing `AppState.db`: see
            // `platform_startup::init_rate_sync_at`.
            platform_startup::init_rate_sync_at(&state.db_path);

            // ── settings_updated → Tauri event bridge (ADR #22 Phase 0e) ─
            // The frontend SettingsContext subscribes to `settings_updated`
            // and triggers a debounced scoped refetch. Without this the
            // SettingsUpdated handler only logs "settings_updated Tauri
            // bridge not yet wired" and settings changes never reach the
            // UI via the event bus (the save-handler markSettingsUpdated
            // path covers same-terminal saves; this closes the loop for
            // the EventBus-published events).
            let app_handle = app.handle().clone();
            platform_startup::event_handlers::set_settings_emit_fn(Box::new(
                move |event_name, payload| {
                    let _ = app_handle.emit(event_name, payload);
                },
            ));

            app.manage(state);

            // Recover a journaled cross-database topology Apply at startup,
            // before the user can issue another mutation. The Apply mutex
            // also serializes this recovery with any early UI request.
            let recovery_app_handle = app.handle().clone();
            platform_startup::spawn_once("topology recovery", async move {
                let state = recovery_app_handle.state::<AppState>();
                if let Err(error) = commands::topology::recover_pending_topology_apply_at_startup(&state).await {
                    tracing::error!(error = %error, "topology recovery failed; Apply remains blocked until recovery succeeds");
                }
            });

            // ── Hardware registry bootstrap ───────────────────────────
            // AppState builds an empty DriverRegistry; until this ran,
            // nothing ever registered into it, so receipt printing, KDS,
            // drawer and display commands all resolved None at runtime
            // while the setup wizard could still list devices.
            //
            // Config-driven only, on purpose. DriverRegistry::discover() is
            // deliberately not called here: it binds whatever is attached
            // under hardware-derived ids and opens serial and Bluetooth
            // ports nobody named, which is the same reason card terminals
            // stay out of discovery. An operator configures hardware on the
            // settings screen; this turns that into drivers.
            let hardware_app_handle = app.handle().clone();
            platform_startup::spawn_once("hardware bootstrap", async move {
                let state = hardware_app_handle.state::<AppState>();
                let registry = state.registry.clone();
                let base_dir = state
                    .db_path
                    .parent()
                    .unwrap_or(std::path::Path::new("."))
                    .to_path_buf();
                // Same resolution the settings screen uses, so the profile
                // this reads is the one the operator edits.
                let terminal_id = state
                    .terminal_id
                    .lock()
                    .await
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string());
                let (profile, terminals) = {
                    let conn = state.db.lock().await;
                    let store = kasirmu_core::db::Store::new(&conn);
                    (
                        platform_startup::hardware::load_profile(&conn, &terminal_id, &base_dir),
                        store.list_active_edc_terminals().unwrap_or_else(|e| {
                            tracing::warn!(
                                error = %e,
                                "could not read configured card terminals; \
                                 the card tender will fail closed"
                            );
                            Vec::new()
                        }),
                    )
                }; // Connection is !Send; the guard is dropped before any await.

                let mut report = match profile {
                    Some(profile) => {
                        platform_startup::hardware::register_hardware(&registry, &profile).await
                    }
                    None => {
                        tracing::info!(
                            terminal_id = %terminal_id,
                            "no hardware profile saved yet; nothing to register"
                        );
                        kasirmu_hal::BootstrapReport::default()
                    }
                };
                let terminals =
                    platform_startup::hardware::register_card_terminals(&registry, &terminals).await;
                report.registered.extend(terminals.registered);
                report.skipped.extend(terminals.skipped);
                report.rejected.extend(terminals.rejected);

                tracing::info!(%report, "hardware registry bootstrap complete");
                for (id, reason) in &report.rejected {
                    tracing::warn!(
                        device = %id,
                        reason = %reason,
                        "configured device could not be registered"
                    );
                }
            });

            // ── Show the main window after state restore ────────────
            // The window starts with visible:false to prevent initial
            // position flash while window-state restores its position/size.
            // After setup completes we explicitly show it. If the window
            // is not found (e.g. headless/CI), this is a no-op.
            if let Some(main_window) = app.get_webview_window("main") {
                let _ = main_window.show();
            }

            // ── Auto-provision cloud sync (debug builds only) ────────
            // A fresh dev DB ships with an empty `sync_server_url` and sync
            // disabled, so the background daemon silently no-ops until the
            // user manually configures Settings → Sync. If the cloud server
            // (`DEBUG_SYNC_ORIGIN` — the local Docker stack) is up, request a JWT and
            // persist the connection. Spawned BEFORE the sync daemon so the
            // daemon's first tick (60–120s out) sees the fresh config. Never
            // runs in release builds — an existing configuration is never
            // touched.
            #[cfg(debug_assertions)]
            {
                let bootstrap_db = app.state::<AppState>().db.clone();
                platform_startup::spawn_once("sync auto-provision", async move {
                    crate::sync_bootstrap::auto_provision_local_sync(bootstrap_db).await;
                });
            }

            // ── Attest the server origin (ADR #55) ──────────────────────
            // The cascade is what makes `main -> fallback` real: it asks each
            // compiled origin to prove it holds the license keypair and caches the
            // winner for the process, which `license_server_url()` then prefers.
            // Fire-and-forget on purpose: boot is never blocked on a probe, and an
            // unreachable MAIN degrades to the canonical default exactly as it does
            // today until the cascade resolves to the fallback.
            // Captured by the attestation coroutine below; cloned here because
            // `app` is still borrowed by later closures in this block.
            let derive_db = app.state::<AppState>().db.clone();
            platform_startup::spawn_once("server origin attestation", async move {
                let nonce = kasirmu_core::attestation::generate_nonce();
                match kasirmu_core::attestation::resolve_attested_origin(&nonce).await {
                    Some(resolved) => tracing::info!(
                        origin = %resolved.url,
                        source = resolved.source.as_str(),
                        "server origin attested"
                    ),
                    None => tracing::warn!(
                        "no server origin could be attested; staying on the compiled default"
                    ),
                }
                // ── Point sync at the origin we just resolved ─────────
                // Auth and sync are one host (ADR #55), so the sync URL is a
                // fact this device already holds. This is NOT the debug-only
                // `sync auto-provision` above: that one writes a loopback URL
                // and a token, and is gated off in release. This writes the
                // real attested origin and nothing else — no credential, and
                // deliberately not `enabled`, because the status probe asks a
                // public endpoint and enabling sync without a working
                // credential would draw a green pill over failing pushes.
                // `derive_sync_url_if_unset` leaves an operator's URL alone.
                let conn = derive_db.lock().await;
                let origin = kasirmu_core::attestation::resolved_origin().url;
                if let Err(e) = kasirmu_core::derive_sync_url_if_unset(&conn, &origin) {
                    tracing::warn!(
                        error = %e,
                        "could not derive the sync server URL from the attested origin;                          sync settings left untouched"
                    );
                }
            });
            // ── Background sync daemon ────────────────────────────────
            let db = app.state::<AppState>().db.clone();
            let app_handle = app.handle().clone();
            // SYNC-10: a settings change made on ANOTHER terminal and pulled
            // by either daemon is re-emitted as the `settings_updated` Tauri
            // event — the same wire shape the frontend SettingsContext
            // listens for — so the UI refetches the changed scope. Local
            // saves already publish the domain event; this closes the loop
            // for the sync-applied path. The sink is shared by the SQLite
            // and PostgreSQL daemons.
            // R10 #3: the sink emits through the bridge's EventSink seam, built
            // from the running AppState's BridgeCtx, not a raw handle.
            let settings_sink = commands::sync::settings_changed_sink(
                app.state::<AppState>().bridge_ctx().emitter.clone(),
            );
            let sqlite_sink = settings_sink.clone();
            let pg_sink = settings_sink.clone();
            platform_startup::spawn_daemon("sync daemon", async move {
                let state = app_handle.state::<AppState>();
                state
                    .sync_daemon
                    .start_with_sink(db, sqlite_sink)
                    .await;
            });

            // ── Background PostgreSQL sync daemon ─────────────────────
            // The optional PG transport. The daemon no-ops on every tick
            // while `pg_sync.enabled` is off and re-reads the connection
            // settings each cycle, so this unconditional spawn mirrors the
            // SQLite daemon's — the pg_sync_start / pg_sync_stop commands
            // control the same instance.
            let pg_db = app.state::<AppState>().db.clone();
            let pg_app_handle = app.handle().clone();
            platform_startup::spawn_daemon("pg sync daemon", async move {
                let state = pg_app_handle.state::<AppState>();
                state
                    .pg_sync_daemon
                    .start_with_sink(pg_db, pg_sink)
                    .await;
            });

            // ── Background prune daemon (ADR #6 Q4 / P-1 Ledger Retention) ─
            let prune_db = app.state::<AppState>().db.clone();
            platform_startup::spawn_daemon("prune daemon", async move {
                platform_sync::daemon::SyncDaemon::start_prune_task(prune_db);
            });

            // ── Background image push daemon (spec 0046b §3.6) ───────
            // Drains the local `image_push_queue` to the cloud batch
            // endpoint on a jittered cadence (60–300 s). No-ops until sync
            // is configured (SyncConfig::from_settings returns None) and
            // while the queue is empty.
            {
                let push_db = app.state::<AppState>().db.clone();
                let push_app_handle = app.handle().clone();
                platform_startup::spawn_daemon("image push", async move {
                    let cache_dir = push_app_handle
                        .path()
                        .app_cache_dir()
                        .unwrap_or_else(|e| {
                            tracing::warn!(error = %e, "image push: no app cache dir");
                            std::path::PathBuf::from(".")
                        });
                    let scheduler = crate::image_push::ImagePushScheduler::new(push_db, cache_dir);
                    scheduler.run().await;
                });
            }

            // ── Background email report scheduler ──────────────────
            let email_db = app.state::<AppState>().db.clone();
            platform_startup::spawn_daemon("email report scheduler", async move {
                crate::email_scheduler::run_scheduler_loop(email_db).await;
            });

            // ── Background session cleanup daemon (TTL expiry) ──────
            // Runs every 5 minutes to sweep expired sessions from the
            // in-memory store. Expired sessions are also caught during
            // resolve_session, so this is a safety net + memory reclaimer.
            {
                let session_store = app.state::<AppState>().session_store.clone();
                platform_startup::spawn_daemon("session cleanup", async move {
                    let mut interval = tokio::time::interval(
                        std::time::Duration::from_secs(300),
                    );
                    // Skip the first tick so startup isn't delayed.
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let Ok(mut store) = session_store.write() else {
                            tracing::warn!(
                                "session store lock poisoned — skipping cleanup cycle"
                            );
                            continue;
                        };
                        let before = store.len();
                        store.retain(|token, ctx| {
                            if ctx.is_expired() {
                                tracing::trace!(
                                    token = %mask_token(token),
                                    "session cleanup: removing expired session"
                                );
                                false
                            } else {
                                true
                            }
                        });
                        let pruned = before - store.len();
                        if pruned > 0 {
                            tracing::info!(
                                "session cleanup: pruned {pruned} expired session(s), \
                                 {remaining} remain",
                                remaining = store.len()
                            );
                        }
                    }
                });
            }

            // ── KDS device health monitoring daemon ──────────────────
            // Runs every 60 seconds, per store database, to:
            // 1. Mark connected devices as stale if they haven't pinged recently
            // 2. Deactivate devices that have been stale for too long (24h)
            // 3. Prune old KDS orders in terminal states (30-day retention)
            //
            // KDS orders and devices live in PER-STORE databases
            // (db_manager.open_store), not in the global identity DB
            // (`AppState.db`) — cycling only over the global DB made this
            // whole daemon a silent no-op (its target tables were always
            // empty there). Iterate the manager's open store IDs instead;
            // the connection map grows as stores are opened, so only
            // databases that actually exist are touched.
            {
                let db_manager = app.state::<AppState>().db_manager.clone();
                platform_startup::spawn_daemon("kds health monitoring", async move {
                    let mut interval = tokio::time::interval(
                        std::time::Duration::from_secs(60),
                    );
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        for store_id in db_manager.open_store_ids() {
                            let Ok(conn) = db_manager.open_store(&store_id) else {
                                tracing::warn!(store_id, "kds health: store db unavailable");
                                continue;
                            };
                            let Ok(db) = conn.lock() else {
                                tracing::warn!(store_id, "kds health: store db lock poisoned");
                                continue;
                            };
                            let store = kasirmu_core::db::Store::new(&db);
                            // 1. Mark stale devices (no ping in 30s).
                            if let Err(e) = store.mark_stale_kds_devices(30) {
                                tracing::warn!(error = %e, store_id, "kds health: mark_stale failed");
                            }
                            // 2. Deactivate long-offline devices (stale for 24h).
                            if let Err(e) = store.deactivate_stale_kds_devices(86400) {
                                tracing::warn!(error = %e, store_id, "kds health: deactivate_stale failed");
                            }
                            // 3. Prune old terminal-state orders (30-day retention).
                            if let Err(e) = store.cleanup_old_kds_orders(30) {
                                tracing::warn!(error = %e, store_id, "kds health: cleanup failed");
                            }
                        }
                    }
                });
            }

            // ── Memo expiry sweep daemon ───────────────────────────────
            // Runs every 5 minutes to transition published Memos past their
            // `expires_at` to `expired` — the domain's Published → Expired
            // edge — and then runs the two retention stages on the same tick:
            // ended Memos (`stopped`/`expired`) → `archived` (stamping
            // `archived_at`), and deletion of archives past the fixed 30-day
            // window (ruled 2026-09-07). The display read path already filters
            // by `expires_at`/status, so this is record hygiene: it makes
            // `expired`/`archived` live statuses rather than values that only
            // exist in the enum, keeps the partial `idx_memos_expiry`
            // (status='published') from accumulating stale rows, and enforces
            // the retention promise. Mirrors the session-cleanup and
            // KDS-retention daemons; operates on the global identity DB where
            // Memos live.
            {
                let db = app.state::<AppState>().db.clone();
                platform_startup::spawn_daemon("memo expiry sweep", async move {
                    let mut interval = tokio::time::interval(
                        std::time::Duration::from_secs(300),
                    );
                    // Skip the first tick so startup isn't delayed.
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let now = chrono::Utc::now()
                            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                        // Phase 1 — local sweeps + snapshot, under one lock
                        // acquisition with NO awaits inside the block: the
                        // `Store` borrow of the guard is not `Send`, so the
                        // guard must die here, lexically, before the HTTP
                        // await below.
                        let push_state = {
                            let conn = db.lock().await;
                            let store = kasirmu_core::db::Store::new(&conn);
                            match store.sweep_all_expired(&now) {
                                Ok(n) if n > 0 => {
                                    tracing::info!("memo expiry sweep: expired {n} memo(s)")
                                }
                                Ok(_) => {}
                                Err(e) => tracing::warn!(error = %e, "memo expiry sweep failed"),
                            }
                            match store.sweep_ended_to_archived(&now) {
                                Ok(n) if n > 0 => {
                                    tracing::info!("memo retention sweep: archived {n} memo(s)")
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    tracing::warn!(error = %e, "memo retention sweep failed")
                                }
                            }
                            match store.sweep_expired_archives(
                                &now,
                                kasirmu_core::memo::RETENTION_WINDOW_DAYS,
                            ) {
                                Ok(n) if n > 0 => tracing::info!(
                                    "memo retention sweep: deleted {n} archived memo(s)"
                                ),
                                Ok(_) => {}
                                Err(e) => {
                                    tracing::warn!(error = %e, "memo retention delete failed")
                                }
                            }
                            // Cloud reconciliation (2026-09-07 cloud-read
                            // ruling): push the tenant's COMPLETE memo
                            // state — the cloud upserts and deletes by
                            // omission, so a previously failed push
                            // self-corrects on this tick. Best-effort: a
                            // failure only logs; the next tick re-pushes.
                            match kasirmu_core::sync_client::SyncConfig::from_settings(&store) {
                                Ok(Some(config)) => match store.collect_memo_sync_snapshot() {
                                    Ok(snapshot) => Some((config, snapshot)),
                                    Err(e) => {
                                        tracing::warn!(error = %e, "memo snapshot failed");
                                        None
                                    }
                                },
                                Ok(None) => None,
                                Err(e) => {
                                    tracing::warn!(error = %e, "memo sync config read failed");
                                    None
                                }
                            }
                        };
                        // Phase 2 — HTTP push, no lock or borrow held.
                        if let Some((config, snapshot)) = push_state {
                            let ack =
                                kasirmu_core::sync_client::push_memos_to_server(&config, &snapshot)
                                    .await;
                            match ack {
                                Ok(ack) if ack.upserted > 0 || ack.deleted > 0 => {
                                    tracing::info!(
                                        "memo cloud push: {} upserted, {} deleted",
                                        ack.upserted,
                                        ack.deleted
                                    )
                                }
                                Ok(_) => {}
                                Err(e) => tracing::warn!(
                                    error = %e,
                                    "memo cloud push failed (retries next tick)"
                                ),
                            }
                        }
                    }
                });
            }

            // ── Topology revision retention (ADR #46 §4) ───────────────
            // Deflates restorable snapshots beyond the newest
            // TOPOLOGY_REVISION_RESTORABLE_KEEP per branch while keeping every
            // row's who/when/why. Shape copied from the memo expiry sweep
            // above, for two reasons that are not interchangeable:
            //
            // - `state.db` is the GLOBAL database, which is where
            //   topology_revisions lives, keyed by branch_id. The kds health
            //   loop walks per-store databases via open_store_ids() and is the
            //   wrong handle for this table.
            // - 300s is already generous for a configuration table pruned a few
            //   times a month; startup-only pruning would be worse still, since
            //   a desktop app may run for weeks without restarting.
            {
                let db = app.state::<AppState>().db.clone();
                platform_startup::spawn_daemon(
                    "topology revision retention",
                    async move {
                        let mut interval =
                            tokio::time::interval(std::time::Duration::from_secs(300));
                        // Skip the first tick so startup isn't delayed.
                        interval.tick().await;
                        loop {
                            interval.tick().await;
                            let conn = db.lock().await;
                            match commands::topology::cleanup_old_topology_revisions(
                                &conn,
                                commands::topology::TOPOLOGY_REVISION_RESTORABLE_KEEP,
                            ) {
                                Ok(n) if n > 0 => tracing::info!(
                                    "topology revision retention: deflated {n} snapshot(s)"
                                ),
                                Ok(_) => {}
                                Err(e) => tracing::warn!(
                                    error = %e,
                                    "topology revision retention sweep failed"
                                ),
                            }
                        }
                    },
                );
            }

            // ── Audit retention sweep daemon (todo-global-saas-2.md P1) ─
            // Enforces the adopted tier schedule (Free purge-all, Plus 90d,
            // Pro 180d, Premium 1y, Enterprise 3y default) on every DB that
            // carries an audit_log table: the GLOBAL database (Memos-adjacent
            // system events, api.write entries, sale/stock/product events from
            // the module handlers) AND each open per-store database (the
            // store-scoped entries the audit screen reads). Every 15 minutes —
            // audit rows expire on day boundaries, so 5-minute sweeps would
            // buy nothing. Same std-sync Mutex discipline as the KDS health
            // daemon: the guard lives only inside a lexical block.
            //
            // Fail-closed asymmetry: an unreadable/tampered subscription row
            // SKIPS the tick (a purge triggered by corrupted data would be
            // irreversible; a skipped sweep just delays deletion to a later
            // tick), while a validly-signed Free row purges everything.
            {
                let db = app.state::<AppState>().db.clone();
                let db_manager = app.state::<AppState>().db_manager.clone();
                platform_startup::spawn_daemon("audit retention sweep", async move {
                    let mut interval =
                        tokio::time::interval(std::time::Duration::from_secs(900));
                    // Skip the first tick so startup isn't delayed.
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let now = chrono::Utc::now()
                            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                        // Resolve the tier ONCE per tick from the global DB,
                        // the same read model the caps command projects from.
                        // NOT fail-closed here, deliberately inverted: a
                        // missing/tampered/unreadable row (`loaded == false`)
                        // SKIPS the whole tick, because the fail-closed
                        // projection is Free and a purge triggered by
                        // corrupted data would be irreversible — a skipped
                        // sweep only delays deletion to a later tick. A
                        // validly-signed Free row purges, as the schedule
                        // demands. debug_upgrade is false: the dev Free→Premium
                        // promotion must never widen a purge.
                        let tier = {
                            let conn = db.lock().await;
                            let store = kasirmu_core::db::Store::new(&conn);
                            let ent = kasirmu_core::entitlements::build_entitlements(
                                &store,
                                kasirmu_core::availability::UsageCounts::default(),
                                false,
                            );
                            if !ent.loaded {
                                None
                            } else {
                                Some(ent.tier)
                            }
                        };
                        let Some(tier) = tier else {
                            tracing::warn!(
                                "audit retention sweep: no valid subscription row — skipping tick (fail-closed)"
                            );
                            continue;
                        };
                        // Global DB first…
                        {
                            let conn = db.lock().await;
                            let store = kasirmu_core::db::Store::new(&conn);
                            match store.sweep_audit_retention(&tier, &now) {
                                Ok(n) if n > 0 => tracing::info!(
                                    "audit retention sweep (global): deleted {n} expired audit row(s) (tier: {})",
                                    tier.name()
                                ),
                                Ok(_) => {}
                                Err(e) => tracing::warn!(
                                    error = %e,
                                    "audit retention sweep (global) failed"
                                ),
                            }
                        }
                        // …then every open per-store DB (the audit screen's
                        // rows live there; closed stores are swept on open by
                        // the next tick after re-open).
                        for store_id in db_manager.open_store_ids() {
                            let Ok(conn) = db_manager.open_store(&store_id) else {
                                tracing::warn!(store_id, "audit retention sweep: store db unavailable");
                                continue;
                            };
                            let Ok(db) = conn.lock() else {
                                tracing::warn!(store_id, "audit retention sweep: store db lock poisoned");
                                continue;
                            };
                            let store = kasirmu_core::db::Store::new(&db);
                            match store.sweep_audit_retention(&tier, &now) {
                                Ok(n) if n > 0 => tracing::info!(
                                    store_id,
                                    "audit retention sweep: deleted {n} expired audit row(s) (tier: {})",
                                    tier.name()
                                ),
                                Ok(_) => {}
                                Err(e) => tracing::warn!(
                                    error = %e, store_id,
                                    "audit retention sweep failed"
                                ),
                            }
                        }
                    }
                });
            }

            // ── Audit log hash chain integrity verification daemon (P1) ──
            // Periodically walks every open DB's audit log hash chain and logs
            // a warning if tampering is detected. The `verify_audit_chain()`
            // method checks continuity (each entry's previous_hash matches the
            // prior entry's hash) and integrity (each entry's hash matches its
            // recomputed canonical SHA-256). A broken chain is critical — it
            // means the audit log has been tampered with.
            {
                let chain_db = app.state::<AppState>().db.clone();
                let chain_db_manager = app.state::<AppState>().db_manager.clone();
                platform_startup::spawn_daemon("audit chain verification", async move {
                    let mut interval =
                        tokio::time::interval(std::time::Duration::from_secs(3600));
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        // Verify the global DB first.
                        {
                            let conn = chain_db.lock().await;
                            let store = kasirmu_core::db::Store::new(&conn);
                            match store.verify_audit_chain() {
                                Ok(result) if result.is_valid => {
                                    tracing::debug!(
                                        checked = result.total_checked,
                                        "audit chain verification (global): hash chain is valid"
                                    );
                                }
                                Ok(result) => {
                                    tracing::error!(
                                        checked = result.total_checked,
                                        broken_at_id = ?result.broken_at_id,
                                        "CRITICAL: audit log (global) hash chain integrity check FAILED — audit tampering detected"
                                    );
                                }
                                Err(e) => {
                                    tracing::warn!(
                                        error = %e,
                                        "audit chain verification (global) query failed"
                                    );
                                }
                            }
                        }
                        // Then verify every open per-store DB.
                        for store_id in chain_db_manager.open_store_ids() {
                            let Ok(conn) = chain_db_manager.open_store(&store_id) else {
                                tracing::warn!(store_id, "audit chain verification: store db unavailable");
                                continue;
                            };
                            let Ok(db) = conn.lock() else {
                                tracing::warn!(store_id, "audit chain verification: store db lock poisoned");
                                continue;
                            };
                            let store = kasirmu_core::db::Store::new(&db);
                            match store.verify_audit_chain() {
                                Ok(result) if result.is_valid => {
                                    tracing::debug!(
                                        store_id,
                                        checked = result.total_checked,
                                        "audit chain verification: hash chain is valid"
                                    );
                                }
                                Ok(result) => {
                                    tracing::error!(
                                        store_id,
                                        checked = result.total_checked,
                                        broken_at_id = ?result.broken_at_id,
                                        "CRITICAL: audit log hash chain integrity check FAILED — audit tampering detected"
                                    );
                                }
                                Err(e) => {
                                    tracing::warn!(
                                        store_id,
                                        error = %e,
                                        "audit chain verification query failed"
                                    );
                                }
                            }
                        }
                    }
                });
            }

            // ── LAN event forwarder ────────────────────────────────────
            // Read LAN server config from the settings table (C-4).
            // Default: loopback-only, no PSK. External bind requires
            // both lan_server.bind="0.0.0.0" AND a non-empty lan_server.psk.
            let (lan_bind_addr, lan_psk) = {
                let state = app.state::<AppState>();
                let db = state.db.blocking_lock();
                let bind = kasirmu_core::Settings::get(&db, "lan_server.bind")
                    .unwrap_or(None)
                    .unwrap_or_else(|| "127.0.0.1".to_string());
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
                let psk = match platform_core::settings::Settings::get_lan_server_psk(&db) {
                    Ok(v) => v.filter(|s| !s.is_empty()),
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            "lan_server.psk could not be decrypted; treating it as unset and refusing any external bind"
                        );
                        None
                    }
                };
                // Reject external bind without a PSK.
                let bind = if bind == "0.0.0.0" && psk.is_none() {
                    tracing::warn!(
                        "lan_server.bind is 0.0.0.0 but lan_server.psk is empty — falling back to 127.0.0.1"
                    );
                    "127.0.0.1".to_string()
                } else {
                    bind
                };
                (format!("{bind}:9180"), psk)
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
                let restaurant_pos_id = state
                    .terminal_id
                    .try_lock()
                    .ok()
                    .and_then(|guard| guard.clone())
                    .unwrap_or_default();
                let discover = crate::lan_server::KdsDiscoverResponse {
                    restaurant_pos_id,
                    devices: Vec::new(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    transports: vec!["noise-psk-v1".into(), "legacy-psk-v1".into()],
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
                let provider: crate::lan_server::KdsQueueProvider = std::sync::Arc::new(move || {
                    cache
                        .read()
                        .map(|snapshot| snapshot.clone())
                        .unwrap_or_default()
                });
                let table_db_manager = state.db_manager.clone();
                let table_provider: crate::lan_server::TableStateProvider = std::sync::Arc::new(move || {
                    let mut all_tables = Vec::new();
                    for store_id in table_db_manager.open_store_ids() {
                        if let Ok(conn) = table_db_manager.open_store(&store_id)
                            && let Ok(db) = conn.lock() {
                                let store = kasirmu_core::db::Store::new(&db);
                                if let Ok(tables) = store.list_tables(None) {
                                    all_tables.extend(tables);
                                }
                            }
                    }
                    all_tables
                });
                let lease_tracker = state.table_lease_tracker.clone();
                let table_lease_provider: crate::lan_server::TableLeaseProvider = std::sync::Arc::new(move || {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    lease_tracker
                        .read()
                        .map(|t| t.active_leases(now_ms))
                        .unwrap_or_default()
                });
                (json, provider, table_provider, table_lease_provider)
            };
            let forwarder = crate::lan_server::LanEventForwarder::new(lan_bind_addr, lan_psk)
                .with_discovery(kds_discovery_json)
                .with_kds_queue(kds_queue_provider)
                .with_table_provider(table_provider)
                .with_table_leases(table_lease_provider);
            let handle = forwarder.handle();

            let uplink_db_manager = app.state::<AppState>().db_manager.clone();
            let uplink_app_handle = app.handle().clone();
            let uplink_kds_cache = app.state::<AppState>().kds_queue_cache.clone();
            let uplink_table_leases = app.state::<AppState>().table_lease_tracker.clone();
            let uplink_forwarder_handle = handle.clone();

            let uplink_handler: crate::lan_server::UplinkHandler =
                std::sync::Arc::new(move |raw_msg: String| {
                    // Re-broadcast uplink event to all other connected peers
                    uplink_forwarder_handle.broadcast(raw_msg.clone());

                    let trimmed = raw_msg.trim();
                    if trimmed.starts_with(crate::lan_server::KDS_EVENT_TAG_PREFIX) {
                        if let Ok(event) = serde_json::from_str::<crate::lan_server::KdsSyncEvent>(trimmed) {
                            match &event {
                                crate::lan_server::KdsSyncEvent::LineItemBumped(bump) => {
                                    for store_id in uplink_db_manager.open_store_ids() {
                                        if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                            && let Ok(db) = conn.lock() {
                                                let store = kasirmu_core::db::Store::new(&db);
                                                let _ = store.update_kds_line_item_status(
                                                    &bump.line_item_id,
                                                    &bump.to_status,
                                                );
                                            }
                                    }
                                }
                                crate::lan_server::KdsSyncEvent::OrderReady(ready) => {
                                    for store_id in uplink_db_manager.open_store_ids() {
                                        if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                            && let Ok(db) = conn.lock() {
                                                let store = kasirmu_core::db::Store::new(&db);
                                                let _ = store.update_kds_status(
                                                    &ready.kds_order_id,
                                                    "ready",
                                                );
                                            }
                                    }
                                }
                                crate::lan_server::KdsSyncEvent::Recalled(recalled) => {
                                    for store_id in uplink_db_manager.open_store_ids() {
                                        if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                            && let Ok(db) = conn.lock() {
                                                let store = kasirmu_core::db::Store::new(&db);
                                                let _ = store.update_kds_status(
                                                    &recalled.kds_order_id,
                                                    &recalled.recall_to,
                                                );
                                            }
                                    }
                                }
                                _ => {}
                            }

                            // Refresh KDS queue snapshot cache from open store databases
                            let mut tickets = Vec::new();
                            for store_id in uplink_db_manager.open_store_ids() {
                                if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                    && let Ok(db) = conn.lock() {
                                        let store = kasirmu_core::db::Store::new(&db);
                                        if let Ok(orders) = store.get_kds_queue(None) {
                                            for order in orders {
                                                let line_items = store
                                                    .get_kds_order_lines(&order.id)
                                                    .unwrap_or_default();
                                                let stations: Vec<String> = if let Ok(mut stmt) = db
                                                    .prepare(
                                                        "SELECT target_instance_id FROM kds_order_targets WHERE kds_order_id = ?1",
                                                    ) {
                                                    stmt.query_map(
                                                        rusqlite::params![&order.id],
                                                        |r| r.get(0),
                                                    )
                                                    .ok()
                                                    .map(|rows| {
                                                        rows.filter_map(Result::ok).collect()
                                                    })
                                                    .unwrap_or_default()
                                                } else {
                                                    Vec::new()
                                                };
                                                tickets.push(crate::lan_server::KdsQueueTicket {
                                                    order,
                                                    line_items,
                                                    stations,
                                                });
                                            }
                                        }
                                    }
                            }
                            if let Ok(mut guard) = uplink_kds_cache.write() {
                                *guard = crate::lan_server::KdsQueueSnapshot {
                                    generated_at: chrono::Utc::now().to_rfc3339(),
                                    tickets,
                                };
                            }

                            let _ = uplink_app_handle.emit("kds:orders-changed", serde_json::Value::Null);
                        }
                    } else if trimmed.starts_with(crate::lan_server::CRDT_EVENT_TAG_PREFIX) {
                        if let Ok(event) = serde_json::from_str::<crate::lan_server::CrdtSyncEvent>(trimmed) {
                            match event {
                                crate::lan_server::CrdtSyncEvent::DeltaBroadcast(delta) => {
                                    for store_id in uplink_db_manager.open_store_ids() {
                                        if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                            && let Ok(mut db) = conn.lock()
                                                && let Ok(tx) = db.transaction() {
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
                                    let _ = uplink_app_handle.emit("sync:crdt-delta-received", serde_json::to_value(&delta).unwrap_or_default());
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
                                crate::lan_server::TableSyncEvent::LockAcquired(lock) => {
                                    if let Ok(mut trk) = uplink_table_leases.write() {
                                        let _ = trk.try_acquire(lock.clone(), now_ms);
                                    }
                                    let _ = uplink_app_handle.emit("tables:lock-acquired", lock);
                                }
                                crate::lan_server::TableSyncEvent::LockReleased(rel) => {
                                    if let Ok(mut trk) = uplink_table_leases.write() {
                                        let _ = trk.release(rel);
                                    }
                                    let _ = uplink_app_handle.emit("tables:lock-released", rel);
                                }
                                crate::lan_server::TableSyncEvent::ClaimRequested(claim) => {
                                    let _ = uplink_app_handle.emit("tables:claim-requested", claim);
                                }
                                crate::lan_server::TableSyncEvent::StatusChanged(change) => {
                                    // The floor plan is replicated over the LAN, so a status
                                    // line from another terminal is the only way this terminal
                                    // learns about it: tables never travel through the cloud.
                                    // The event used to be dropped here and announced as a bare
                                    // `null`, so the desktop DB kept the old status — its own
                                    // floor plan stayed stale until reload, and the discovery
                                    // provider served that stale row back to a reconnecting
                                    // tablet, which re-applied it (LAN-01).
                                    //
                                    // Only a table this terminal already has is updated: the
                                    // event carries no store key, so creating an unknown row
                                    // here would guess which store DB it belongs to. Creation
                                    // travels with the discovery handshake instead.
                                    let mut applied = None;
                                    for store_id in uplink_db_manager.open_store_ids() {
                                        if let Ok(conn) = uplink_db_manager.open_store(&store_id)
                                            && let Ok(db) = conn.lock()
                                        {
                                            let store = kasirmu_core::db::Store::new(&db);
                                            match store.apply_remote_table_status(
                                                &change.table,
                                                &change.occurred_at,
                                            ) {
                                                Ok(Some(table)) => applied = Some(table),
                                                Ok(None) => {}
                                                Err(e) => tracing::warn!(
                                                    error = %e,
                                                    table_id = %change.table.id,
                                                    "failed to apply a remote table status transition"
                                                ),
                                            }
                                        }
                                    }
                                    match applied {
                                        Some(table) => {
                                            let payload = serde_json::to_value(&table)
                                                .unwrap_or(serde_json::Value::Null);
                                            let _ = uplink_app_handle
                                                .emit("tables:status-changed", payload);
                                        }
                                        None => {
                                            let _ = uplink_app_handle.emit(
                                                "tables:status-changed",
                                                serde_json::Value::Null,
                                            );
                                        }
                                    }
                                    let _ = uplink_app_handle
                                        .emit("tabs:changed", serde_json::Value::Null);
                                }
                            }
                        } else {
                            let _ = uplink_app_handle.emit("tables:status-changed", serde_json::Value::Null);
                            let _ = uplink_app_handle.emit("tabs:changed", serde_json::Value::Null);
                        }
                    }
                });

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
                        bus.subscribe(
                            "sale.completed",
                            Box::new(handle.sale_completed_handler()),
                        );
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

            // ── Local REST API server (loopback, default off) ─────────
            // Auto-start when the merchant enabled it in Settings
            // (`local_api.enabled = "1"`). A bind failure (port taken)
            // is logged and skipped — the Settings toggle retries on
            // demand. Loopback-only: LAN exposure is out of scope for
            // this surface (docs/guides/EXTENDING.md §10).
            {
                let enabled_at_boot = {
                    let state = app.state::<AppState>();
                    let db_guard = state.db.blocking_lock();
                    crate::local_api::is_enabled(&db_guard).unwrap_or_else(|e| {
                        tracing::warn!(error = %e, "local API auto-start: cannot read {}", "local_api.enabled");
                        false
                    })
                };
                if enabled_at_boot {
                    let app_handle = app.handle().clone();
                    platform_startup::spawn_daemon("local API server", async move {
                        let state = app_handle.state::<AppState>();
                        // Serialize with the Settings toggles (review
                        // HIGH-2) and re-read the setting UNDER the op
                        // lock: a disable that landed while we queued
                        // must win, and a concurrent enable that already
                        // bound must not be raced.
                        let _op = state.local_api_op.lock().await;
                        if state.local_api.lock().await.is_some() {
                            return; // the toggle path won the race
                        }
                        let still_enabled = {
                            let db = state.db.lock().await;
                            crate::local_api::is_enabled(&db).unwrap_or_else(|e| {
                                tracing::warn!(
                                    error = %e,
                                    "local API auto-start: cannot re-read the enabled flag"
                                );
                                false
                            })
                        };
                        if !still_enabled {
                            return; // disabled while we queued for the lock
                        }
                        let image_dir = match app_handle.path().app_cache_dir() {
                            Ok(dir) => dir.join("images"),
                            Err(e) => {
                                tracing::warn!(
                                    error = %e,
                                    "local API auto-start: cannot resolve app cache dir"
                                );
                                return;
                            }
                        };
                        // Same code path as the Settings toggle (secret
                        // generation, store resolution, bind, slot
                        // store) — no parallel logic to drift apart.
                        if let Err(e) =
                            crate::commands::local_api::start_and_store(&state, image_dir, 0).await
                        {
                            tracing::warn!(
                                error = %e,
                                "local API auto-start failed — enable it again in Settings"
                            );
                        }
                    });
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::audit::list_audit_log_scoped,
            commands::audit::get_audit_review_status_scoped,
            commands::audit::mark_audit_reviewed_scoped,
            commands::audit::export_audit_log_scoped,
            // Security-event CSV export (owner ruling D61-7): AUD-09
            // narrowed to SECURITY_ACTIONS, reading the SAME global
            // identity DB as the trail read below.
            commands::audit::export_security_events_scoped,
            // Organization-level security trail from the global identity DB
            // (todo-global-saas-2.md P1). Reads a DIFFERENT file than the
            // store-scoped audit list above — see the command doc.
            commands::audit::list_security_events_scoped,
            commands::auth::staff_login,
            commands::auth::staff_check_username,
            commands::auth::has_users,
            commands::auth::create_session,
            commands::auth::destroy_session,
            commands::auth::session_keepalive,
            commands::auth::verify_pin,
            commands::auth::refresh_picker_ticket,
            commands::auth::impersonate_user_scoped,
            // SaaS-3 L194: multi-organization user switching.
            commands::auth::list_organizations,
            commands::auth::switch_organization,
            commands::branding::get_brand_settings_scoped,
            commands::branding::get_brand_settings,
            commands::branding::pick_logo_file,
            commands::branding::pick_logo_file_scoped,
            commands::customers::list_customers_scoped,
            commands::customers::search_customers_scoped,
            commands::customers::get_customer_history_scoped,
            commands::customers::create_customer_scoped,
            commands::customers::update_customer_scoped,
            commands::customers::delete_customer_scoped,
            commands::loyalty::get_loyalty_account_scoped,
            commands::loyalty::list_loyalty_accounts_scoped,
            commands::loyalty::earn_loyalty_points_scoped,
            commands::loyalty::redeem_loyalty_points_scoped,
            commands::loyalty::list_loyalty_tiers_scoped,
            commands::loyalty::update_loyalty_tier_scoped,
            commands::loyalty::get_points_value_scoped,
            commands::loyalty::get_or_create_loyalty_account_scoped,
            commands::local_api::local_api_status_scoped,
            commands::local_api::local_api_set_enabled_scoped,
            commands::local_api::local_api_set_port_scoped,
            commands::local_api::local_api_set_store_scoped,
            commands::local_api::local_api_rotate_secret_scoped,
            commands::local_api::local_api_mint_token_scoped,
            commands::data::get_backup_status,
            commands::data::get_backup_status_scoped,
            commands::data::create_backup,
            commands::data::create_backup_scoped,
            commands::data::export_data,
            commands::data::export_data_without_session,
            commands::data::import_preview,
            commands::data::list_restore_candidates,
            commands::data::restore_status,
            commands::data::restore_prepare,
            commands::email::send_test_report,
            commands::email::get_report_schedule,
            commands::email::get_report_schedule_scoped,
            commands::email::save_report_schedule,
            commands::edc::edc_terminal_status,
            commands::edc::edc_terminal_status_scoped,
            commands::edc::edc_sale,
            commands::edc::edc_refund,
            commands::edc::edc_void,
            commands::edc::edc_settle,
            commands::edc::edc_inquiry,
            commands::edc::list_edc_terminals_scoped,
            commands::edc::create_edc_terminal_scoped,
            commands::edc::update_edc_terminal_scoped,
            commands::edc::delete_edc_terminal_scoped,
            commands::data::import_data,
            commands::staff::list_staff_scoped,
            commands::staff::list_roles_scoped,
            commands::staff::list_permission_keys_scoped,
            commands::staff::create_role_scoped,
            commands::staff::update_role_scoped,
            commands::staff::delete_role_scoped,
            commands::staff::list_role_holders_scoped,
            commands::staff::delete_staff_scoped,
            commands::staff::restore_staff_scoped,
            commands::staff::list_staff_trash_scoped,
            commands::staff::restore_role_scoped,
            commands::staff::list_role_trash_scoped,
            commands::staff::create_staff_scoped,
            commands::staff::update_staff_scoped,
            commands::staff::get_staff_profile_scoped,
            commands::staff::bootstrap_owner,
            commands::categories::list_categories_scoped,
            commands::categories::create_category_scoped,
            commands::categories::update_category_scoped,
            commands::categories::delete_category_scoped,
            commands::currencies::currency_info,
            commands::currencies::currency_info_scoped,
            commands::currencies::list_currencies_scoped,
            // Bootstrap: get_default_currency/set_default_currency are
            // pre-session commands — CurrencyProvider sits above
            // AuthProvider/WorkspaceProvider and has no session token.
            commands::currencies::get_default_currency,
            commands::currencies::get_default_currency_scoped,
            commands::currencies::set_default_currency,
            commands::currencies::set_default_currency_scoped,
            commands::exchange_rates::list_exchange_rates_scoped,
            commands::exchange_rates::list_latest_exchange_rates_scoped,
            commands::exchange_rates::create_exchange_rate_scoped,
            commands::exchange_rates::delete_exchange_rate_scoped,
            commands::exchange_rates::get_latest_exchange_rate_scoped,
            commands::features::list_all_features,
            commands::features::list_all_features_scoped,
            commands::features::set_features_bulk,
            commands::features::set_feature,
            commands::inventory_counts::create_stock_count_scoped,
            commands::inventory_counts::get_stock_count_scoped,
            commands::inventory_counts::list_stock_counts_scoped,
            commands::inventory_counts::get_count_lines_scoped,
            commands::inventory_counts::add_count_line_scoped,
            commands::inventory_counts::update_count_line_scoped,
            commands::inventory_counts::remove_count_line_scoped,
            commands::inventory_counts::complete_stock_count_scoped,
            commands::inventory_counts::update_stock_count_status_scoped,
            commands::inventory_counts::list_stock_adjustments_scoped,
            commands::stock_transfers::create_stock_transfer_scoped,
            commands::stock_transfers::get_stock_transfer_scoped,
            commands::stock_transfers::list_stock_transfers_scoped,
            commands::stock_transfers::list_in_transit_transfers_scoped,
            commands::stock_transfers::get_stock_transfer_lines_scoped,
            commands::stock_transfers::add_stock_transfer_line_scoped,
            commands::stock_transfers::remove_stock_transfer_line_scoped,
            commands::stock_transfers::send_stock_transfer_scoped,
            commands::stock_transfers::receive_stock_transfer_scoped,
            commands::stock_transfers::cancel_stock_transfer_scoped,
            commands::health::ping,
            commands::health::ping_scoped,
            // `version` was the only health command registered without its ambient twin: every
            // pair above and below is `x` + `x_scoped`. The UI calls `version` from four sites
            // (useVersionStatus, UpdateBanner, LicenseActivationScreen, SessionLockScreen), so on
            // desktop it threw "command not found" -- useVersionStatus caught that and displayed
            // the app version as 0.0.0, while UpdateBanner's throw aborted the same try block that
            // decides whether to show the rollback-recovery banner, so that feature never fired.
            // mobile-tauri has registered `version` all along (mobile-tauri/src/lib.rs:1134).
            commands::health::version,
            commands::health::version_scoped,
            commands::health::get_device_id,
            commands::health::get_device_id_scoped,
            commands::health::get_local_ip,
            commands::health::get_local_ip_scoped,
            commands::health::get_storage_health,
            commands::health::export_diagnostics,
            commands::health::record_crash_report,
            commands::pos::start_sale_scoped,
            commands::pos::add_line_scoped,
            commands::pos::set_line_course_scoped,
            commands::pos::publish_course_fired_scoped,
            commands::pos::preview_promoted_total_scoped,
            commands::pos::preview_promoted_total_from_lines_scoped,
            commands::pos::complete_sale_scoped,
            commands::pos::complete_sale_with_resolved_shortfalls_scoped,
            commands::pos::set_cart_discount_scoped,
            commands::pos::override_line_price_scoped,
            commands::pos::override_cart_deduction_location_scoped,
            commands::pos::hold_cart_scoped,
            commands::pos::list_held_carts_scoped,
            commands::pos::list_open_bills_scoped,
            commands::pos::get_held_cart_scoped,
            commands::pos::compute_cart_tax_scoped,
            commands::pos::delete_held_cart_scoped,
            commands::inventory::create_inventory_location,
            commands::inventory::list_inventory_locations,
            commands::inventory::update_inventory_location,
            commands::inventory::deactivate_inventory_location,
            commands::inventory::set_workspace_inventory_locations,
            commands::inventory::get_workspace_inventory_locations,
            commands::inventory::start_inventory_shift,
            commands::inventory::end_inventory_shift,
            commands::inventory::get_active_inventory_shift,
            commands::inventory::list_inventory_shifts,
            commands::inventory::create_inventory_transaction,
            commands::inventory::list_inventory_transactions,
            commands::inventory::list_inventory_transactions_for_shift,
            commands::inventory::get_inventory_transaction,
            commands::inventory::set_stock_threshold,
            commands::inventory::get_stock_thresholds,
            commands::inventory::delete_stock_threshold,
            commands::inventory::active_stock_alerts_scoped,
            commands::inventory::acknowledge_stock_alert_scoped,
            commands::inventory::finalize_sale,
            commands::inventory::void_pending_sale,
            commands::inventory::get_low_stock_alerts_at_location_scoped,
            commands::inventory::get_workspace_locations_scoped,
            commands::inventory::invalidate_location_cache_scoped,
            commands::kds::list_kds_orders_scoped,
            commands::kds::get_kds_queue_scoped,
            commands::kds::update_kds_status_scoped,
            commands::kds::create_kds_order_from_sale_scoped,
            commands::kds::get_kds_order_scoped,
            commands::kds::get_kds_order_lines_scoped,
            commands::kds::update_kds_line_item_status_scoped,
            commands::kds::update_kds_order_items_scoped,
            commands::kds::print_kds_chit_scoped,
            commands::kds_device::register_kds_device_scoped,
            commands::kds_device::list_kds_devices_scoped,
            commands::kds_device::get_kds_device_scoped,
            commands::kds_device::update_kds_device_status_scoped,
            commands::kds_device::deactivate_kds_device_scoped,
            commands::kds_device::ack_kds_order_scoped,
            commands::kds_routing::resolve_kds_targets_scoped,
            commands::kds_routing::get_kds_routing_rules_scoped,
            commands::kds_routing::save_kds_routing_rules_scoped,
            commands::history::list_sales_scoped,
            commands::history::get_sale_scoped,
            commands::history::stamp_faktur_pajak_scoped,
            commands::history::create_faktur_pengganti_scoped,
            commands::history::export_daily_summary_scoped,
            commands::history::export_sales_by_hour_scoped,
            commands::history::export_eod_report_scoped,
            commands::void::void_sale_scoped,
            commands::hardware::print_sales_receipt_scoped,
            commands::hardware::print_edc_settlement_slip_scoped,
            commands::hardware::print_kasbon_settlement_slip_scoped,
            commands::fiscal::get_document_number_sequence_scoped,
            commands::fiscal::upsert_document_number_sequence_scoped,
            commands::fiscal::list_document_number_sequences_scoped,
            commands::fiscal::list_document_number_sequences_for_entity_scoped,
            commands::fiscal::list_fiscal_schemes_scoped,
            commands::fiscal::issue_tax_invoice_scoped,
            commands::fiscal::get_sale_statutory_number_scoped,
            commands::settings::get_receipt_settings_scoped,
            commands::settings::set_receipt_settings_scoped,
            commands::settings::get_store_settings_scoped,
            commands::settings::set_store_settings_scoped,
            commands::settings::set_credit_settings_scoped,
            commands::settings::list_credit_sales_scoped,
            commands::settings::settle_credit_scoped,
            commands::settings::set_hardware_settings_scoped,
            commands::settings::get_user_preferences_scoped,
            commands::settings::set_user_preferences_scoped,
            commands::settings::set_setting_scoped,
            commands::settings::set_settings_scoped,
            commands::settings::get_deployment_info,
            // Unscoped settings access for pre-login IPC callers (updater
            // banner, cloud-sync token, gateway status) — mirrors the tablet
            // registration; see review finding F-004.
            commands::settings::set_setting,
            commands::setup::get_enabled_features,
            commands::setup::get_preset_features,
            commands::setup::get_first_run_state,
            commands::setup::provision_device,
            commands::products::list_products_scoped,
            commands::products::list_warehouse_products_at_location,
            commands::products::create_product_scoped,
            commands::products::update_product_scoped,
            commands::products::delete_product_scoped,
            commands::products::lookup_by_barcode_scoped,
            commands::products::lookup_product_by_sku_scoped,
            commands::products::adjust_stock_scoped,
            commands::products::get_product_track_serial_scoped,
            commands::products::get_product_track_serial_batch_scoped,
            commands::products::record_product_search_scoped,
            commands::products::get_recipe_scoped,
            commands::products::set_recipe_scoped,
            commands::products::delete_recipe_scoped,
            commands::products_images::products_set_image_scoped,
            commands::products_images::products_clear_image_scoped,
            commands::products_images::products_list_images_scoped,
            commands::avatars::set_avatar_scoped,
            commands::avatars::clear_avatar_scoped,
            commands::avatars::get_own_avatar_scoped,
            commands::browser::open_product_images_scoped,
            commands::promotions::list_promotions_scoped,
            commands::promotions::get_promotion_scoped,
            commands::promotions::create_promotion_scoped,
            commands::promotions::update_promotion_scoped,
            commands::promotions::delete_promotion_scoped,
            commands::promotions::apply_promotion_scoped,
            commands::promotions::get_sale_promotions_scoped,
            commands::setup::seed_default_roles_scoped,
            commands::tax::list_tax_rates_scoped,
            commands::tax::list_tax_rate_rounding_modes_scoped,
            commands::tax::create_tax_rate_scoped,
            commands::tax::update_tax_rate_scoped,
            commands::tax::delete_tax_rate_scoped,
            commands::tax::get_tax_rate_dependency_counts_scoped,
            commands::tax::list_category_tax_rates_scoped,
            commands::tax::set_category_tax_rates_scoped,
            // Legacy unscoped terminal commands (L-1): intentionally not
            // registered. All production calls use the authenticated
            // session-token-scoped variants below (ADR #7).
            commands::terminals::list_terminals_scoped,
            commands::terminals::get_terminal_scoped,
            commands::terminals::register_terminal_scoped,
            commands::terminals::update_terminal_scoped,
            commands::terminals::ping_terminal_scoped,
            commands::terminals::delete_terminal_scoped,
            commands::terminals::list_terminal_overrides_scoped,
            commands::terminals::set_terminal_override_scoped,
            commands::terminals::delete_terminal_override_scoped,
            commands::terminals::set_device_binding_scoped,
            commands::terminals::get_device_binding_scoped,
            commands::terminals::clear_device_binding_scoped,
            commands::terminals::get_terminal_profile_scoped,
            commands::terminals::set_terminal_profile_scoped,
            commands::terminals::list_terminal_profiles_scoped,
            commands::terminals::delete_terminal_profile_scoped,
            commands::sync::get_sync_settings_scoped,
            commands::refunds::process_refund_scoped,
            commands::refunds::list_refunds_scoped,
            commands::refunds::lookup_sale_by_receipt_barcode_scoped,
            commands::reports::get_menu_engineering_scoped,
            commands::reports::get_sale_line_margins_scoped,
            commands::reports::get_daily_revenue_scoped,
            commands::reports::get_weekly_revenue_scoped,
            commands::reports::get_monthly_revenue_scoped,
            commands::reports::get_top_products_scoped,
            commands::reports::get_category_popularity_scoped,
            commands::reports::get_category_popularity_trend_scoped,
            commands::reports::get_category_forecast_scoped,
            commands::reports::get_hourly_heatmap_scoped,
            commands::reports::get_low_stock_alerts_scoped,
            commands::reports::get_category_breakdown_scoped,
            commands::reports::get_payment_method_breakdown_scoped,
        commands::reports::get_piutang_collections_scoped,
            commands::reports::get_voided_sales_summary_scoped,
            commands::reports::get_voided_items_scoped,
            commands::reports::get_basket_size_scoped,
            commands::reports::get_basket_size_trend_scoped,
            commands::reports::get_customer_split_scoped,
            commands::reports::get_discounts_summary_scoped,
            commands::reports::get_inventory_turnover_scoped,
            commands::reports::get_inventory_trend_scoped,
            commands::reports::get_table_turnover_scoped,
            commands::reports::get_hourly_occupancy_scoped,
            commands::reports::build_custom_report_scoped,
            commands::analytics::get_staff_analytics_scoped,
            commands::analytics::get_staff_analytics_daily_scoped,
            commands::security::get_key_rotation_info,
            commands::security::get_key_rotation_info_scoped,
            commands::security::rotate_encryption_key_scoped,
            commands::shifts::open_shift_scoped,
            commands::shifts::close_shift_scoped,
            commands::shifts::get_active_shift_scoped,
            commands::shifts::list_shifts_scoped,
            commands::tables::list_tables_scoped,
            commands::tables::get_table_scoped,
            commands::tables::create_table_scoped,
            commands::tables::update_table_scoped,
            commands::tables::delete_table_scoped,
            commands::tables::update_table_status_scoped,
            commands::tables::assign_table_order_scoped,
            commands::tables::release_table_scoped,
            commands::tables::list_sections_scoped,
            commands::workspaces::list_workspaces,
            commands::workspaces::list_workspace_screens,
            commands::workspaces::list_workspaces_scoped,
            commands::workspaces::list_workspaces_for_store_scoped,
            commands::workspaces::get_workspace_instance_scoped,
            commands::workspaces::create_workspace_instance_scoped,
            commands::workspaces::update_workspace_instance_scoped,
            commands::workspaces::archive_workspace_instance_scoped,
            commands::workspaces::recover_workspace_instances_scoped,
            commands::workspaces::suspend_surplus_workspace_instances_scoped,
            commands::workspaces::list_all_workspaces_scoped,
            commands::workspaces::set_user_workspace_instances_scoped,
            commands::workspaces::get_user_workspace_instances_scoped,
            commands::workspaces::resolve_boot_store,
            commands::workspaces::list_workspace_screens_scoped,
            commands::license::activate_license,
            commands::desktop_link::link_device_google,
        commands::desktop_link::link_device_email_request,
        commands::desktop_link::link_device_email_consume,
        commands::desktop_link::request_email_login_code,
        commands::desktop_link::verify_email_login_code,
        commands::desktop_link::login_with_email_password,
        commands::desktop_link::start_device_pairing,
        commands::desktop_link::poll_device_pairing,
        commands::license::get_machine_id,
            commands::license::get_machine_id_scoped,
            commands::license::get_hardware_fingerprint,
            commands::license::get_hardware_fingerprint_scoped,
            commands::license::renew_license,
            commands::license::renew_license_scoped,
            commands::license::pause_subscription,
            commands::license::pause_subscription_scoped,
            commands::license::resume_subscription,
            commands::license::resume_subscription_scoped,
            commands::license::get_license_status,
            commands::license::get_license_status_scoped,
            commands::license::check_license_status,
            commands::license::check_license_status_scoped,
            commands::license::test_auth_connection,
            commands::license::test_auth_connection_scoped,
            commands::subscription::get_subscription_capabilities,
            commands::subscription::explain_feature_availability_scoped,
            commands::subscription::get_over_quota_report,
            commands::subscription::get_over_quota_report_scoped,
            // The legacy unscoped save_topology command is intentionally not
            // registered. All production writes use the authenticated,
            // revision-aware apply_topology_diff command.
            commands::topology::load_topology,
            commands::topology::can_save_topology,
            commands::topology::apply_topology_diff,
            // ADR #46 §1/§8 — read-only deploy history. Both gated on
            // `audit:view` (who changed this, when, and why — the audit
            // screen's own question), and both read the GLOBAL database,
            // where topology_revisions lives beside the graph it describes.
            commands::topology::list_topology_revisions,
            commands::topology::load_topology_revision,
            // ADR #46 §4: the pin that makes a revision a protected deploy.
            // Gated on topology:write, unlike the two readers above.
            commands::topology::pin_topology_revision,
            // ADR #45 §4.2 — diagram templates, persisted per branch in the
            // same settings namespace as the graph they seed.
            commands::topology::save_topology_template,
            commands::topology::load_topology_template,
            commands::topology::list_topology_templates,
            commands::topology::delete_topology_template,
            // ── Newly registered scoped variants (H-1/H-2 remediation) ──
            commands::branding::set_brand_primary_colour_scoped,
            commands::branding::set_brand_store_name_scoped,
            commands::bundles::list_bundles_scoped,
            commands::bundles::get_bundle_scoped,
            commands::bundles::update_bundle_scoped,
            commands::bundles::delete_bundle_scoped,
            commands::bundles::lookup_bundle_by_sku_scoped,
            commands::customers::get_customer_scoped,
            commands::gift_cards::issue_gift_card_scoped,
            commands::gift_cards::get_gift_card_scoped,
            commands::gift_cards::list_gift_cards_scoped,
            commands::gift_cards::get_gift_card_balance_scoped,
            commands::gift_cards::redeem_gift_card_scoped,
            commands::gift_cards::top_up_gift_card_scoped,
            commands::gift_cards::freeze_gift_card_scoped,
            commands::gift_cards::unfreeze_gift_card_scoped,
            commands::offline::enqueue_offline_scoped,
            commands::offline::list_pending_offline_scoped,
            commands::offline::list_all_offline_scoped,
            commands::offline::offline_queue_status_summary_scoped,
            commands::offline::pending_offline_count_scoped,
            commands::offline::retry_offline_sync_scoped,
            commands::offline::delete_offline_item_scoped,
            commands::offline::requeue_remote_failure_scoped,
            commands::offline::list_remote_failures_scoped,
            commands::pos::get_cart_deduction_location_scoped,
            commands::product_variants::list_product_variants_scoped,
            commands::product_variants::get_product_variant_scoped,
            commands::product_variants::delete_product_variant_scoped,
            commands::settings::get_credit_settings_scoped,
            commands::settings::get_setting_scoped,
            commands::settings::get_setting,
            commands::settings::gateway_status,
            commands::shifts::get_shift_scoped,
            commands::shifts::create_cash_payout_scoped,
            commands::shifts::get_shift_report_scoped,
            commands::legal_entities::list_legal_entities_scoped,
            commands::legal_entities::get_legal_entity_scoped,
            commands::legal_entities::create_legal_entity_scoped,
            commands::legal_entities::update_legal_entity_scoped,
            commands::memo::create_memo_scoped,
            commands::memo::publish_memo_scoped,
            commands::memo::stop_memo_scoped,
            commands::memo::revise_memo_scoped,
            commands::memo::list_active_memos_scoped,
            commands::memo::acknowledge_memo_scoped,
            commands::memo::list_authored_memos_scoped,
            commands::payables::list_payables_scoped,
            commands::payables::create_payable_scoped,
            commands::payables::record_payable_payment_scoped,
            commands::payables::write_off_payable_scoped,
            commands::payables::get_ap_aging_report_scoped,
            commands::receivables::list_receivables_scoped,
            commands::receivables::list_customer_receivables_scoped,
            commands::receivables::get_receivable_scoped,
            commands::receivables::get_customer_receivables_summary_scoped,
            commands::receivables::create_receivable_scoped,
            commands::receivables::record_receivable_payment_scoped,
            commands::receivables::write_off_receivable_scoped,
            commands::receivables::get_ar_aging_report_scoped,
            commands::locations::list_locations_scoped,
            commands::locations::get_location_profile_scoped,
            commands::locations::get_primary_location_scoped,
            commands::locations::create_location_profile_scoped,
            commands::locations::update_location_profile_scoped,
            commands::locations::set_primary_location_scoped,
            commands::locations::delete_location_profile_scoped,
            commands::locations::get_location_ticket_prefix_scoped,
            commands::locations::set_location_ticket_prefix_scoped,
            // Regional configuration read model (slice 2, saas-2 design).
            commands::regional::get_regional_config_scoped,
            // Regional configuration write path (slice 3, saas-2 design).
            commands::regional::set_regional_config_scoped,
            // Active market profile (slice 7, cold-boot locked profile).
            commands::regional::get_active_market_profile_scoped,
            // Local payment methods (slice 6, saas-2 design).
            commands::local_payment::get_local_payment_methods_scoped,
            commands::local_payment::set_local_payment_methods_scoped,
            // Payment gateway configuration CRUD.
            commands::local_payment::get_payment_gateway_config_scoped,
            commands::local_payment::list_payment_gateways_scoped,
            commands::local_payment::set_payment_gateway_config_scoped,
            commands::local_payment::delete_payment_gateway_scoped,
            // Receipt format (receipt-format axis, saas-2 design).
            commands::receipt_format::get_receipt_format_scoped,
            commands::receipt_format::set_receipt_layout_scoped,
            commands::receipt_format::set_receipt_content_scoped,
            // ── Hardware, scale, branding, product variants, bundles (H-1) ──
            commands::hardware::open_cash_drawer_scoped,
            commands::hardware::print_receipt_scoped,
            commands::hardware::list_scanners_scoped,
            commands::hardware::start_scanner_scoped,
            commands::hardware::stop_scanner_scoped,
            commands::hardware::list_displays_scoped,
            commands::hardware::display_show_scoped,
            commands::hardware::discover_hardware_scoped,
            commands::hardware::display_clear_scoped,
            commands::scale::read_scale_weight_scoped,
            commands::scale::list_scale_devices_scoped,
            commands::branding::set_brand_logo_path_scoped,
            commands::product_variants::create_product_variant_scoped,
            commands::product_variants::update_product_variant_scoped,
            commands::bundles::create_bundle_scoped,
            // ── Sync scoped variants (H-1 full coverage) ──
            commands::sync::update_sync_settings_scoped,
            commands::sync::get_pg_sync_settings_scoped,
            commands::sync::update_pg_sync_settings_scoped,
            commands::sync::pg_sync_status_scoped,
            commands::sync::list_sync_conflicts_scoped,
            commands::sync::resolve_sync_conflict_scoped,
            commands::sync::pg_sync_start_scoped,
            commands::sync::pg_sync_stop_scoped,
            commands::sync::request_sync_token_scoped,
            commands::sync::get_sync_plan_scoped,
            commands::sync::test_sync_connection,
            commands::sync::test_sync_connection_scoped,
            commands::sync::sync_run_scoped,
            commands::sync::sync_pull_scoped,
            commands::sync::settings_changed_sink_scoped,
            commands::qris_auto::qris_auto_charge_scoped,
            commands::qris_auto::qris_auto_status_scoped,
            commands::qris_listener::get_qris_listener_status_scoped,
            commands::qris_listener::open_qris_listener_settings_scoped,
            commands::qris_listener::simulate_qris_notification_scoped,
            commands::settings::get_hardware_settings_scoped,
            commands::purchasing::list_suppliers_scoped,
            commands::purchasing::get_supplier_scoped,
            commands::purchasing::create_supplier_scoped,
            commands::purchasing::update_supplier_scoped,
            commands::purchasing::list_purchase_orders_scoped,
            commands::purchasing::get_purchase_order_scoped,
            commands::purchasing::create_purchase_order_scoped,
            commands::purchasing::update_po_status_scoped,
            commands::purchasing::receive_purchase_order_scoped,
            commands::purchasing::receive_purchase_order_with_lines_scoped,
        ])
        .run(tauri::generate_context!())
        .map_err(AppError::from);

    tracing::info!("application shutting down");
    // Kernel shutdown happens in AppState::drop() — see state.rs.

    if let Err(e) = result {
        tracing::error!(error = %e, "kasir.mu exited with error");
        std::process::exit(1);
    }
}

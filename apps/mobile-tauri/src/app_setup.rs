//! Tablet setup phases — logging, panic hook, pending restore, the per-install
//! at-rest key, module-system lifecycle, state management, the hardware
//! registry and the server-origin attestation cascade (ADR #55).
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Key invariant:
//! the at-rest key is installed BEFORE `state::AppState::new` opens the
//! database, and a pending restore is consumed before any connection is
//! cloned into the detached daemons. `app_handle` is defined here (in the
//! manage-state phase) and re-derived by each `setup_*` module this one calls.

use crate::recovery;
use crate::state::AppState;
use crate::{setup_daemons, setup_lan};
use tauri::Manager;

/// Mobile setup orchestrator: each phase lives in its own
/// helper below (logging, restore, at-rest key, state build, daemon
/// spawns); this fn only fixes their order. Extracted 2026-12-26 when
/// the monolith measured cyclomatic complexity 66/64.
pub(crate) fn configure(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    init_logging_and_panic_hook(app);
    handle_pending_restore(app);
    install_at_rest_key_logged();
    let app_handle = build_and_manage_state(app)?;
    spawn_server_origin_attestation(app_handle.clone());
    spawn_hardware_bootstrap(app);

    setup_daemons::configure(app)?;
    setup_lan::configure(app)?;

    Ok(())
}

fn init_logging_and_panic_hook(app: &tauri::App) {
    // ── Structured logging: file sink first, stdout fallback ──────
    // Wiring landed 2026-09-29. On Android the resolved directory is
    // the platform config dir + `/logs`, i.e. app-private storage —
    // which is what finally makes a tablet field issue diagnosable:
    // before this, the tablet was unobservable by construction (no
    // stdout capture, no logcat persistence, no log pull). LOG-2's
    // pre-flight decides, and stdout is the fallback rather than
    // silence.
    let log_dir = match app.path().app_log_dir() {
        Ok(dir) => Some(dir),
        Err(error) => {
            eprintln!("[kasirmu] app log dir unavailable ({error}); logging to stdout only");
            None
        }
    };
    // An Err here means the global subscriber was already taken (e.g.
    // tokio-console via platform_startup in a console-feature build):
    // file logging then never installs, so say so on stderr instead
    // of discarding it -- silence would look like an empty log dir.
    if let Err(error) =
        kasirmu_logging::try_init_with_file_or_stdout(log_dir.as_deref(), "kasirmu", 30)
    {
        eprintln!(
            "[kasirmu] file logging not installed ({error}); earlier subscriber keeps the output"
        );
    }

    // ── Crash telemetry panic hook (Phase 2.2) ────────────────────
    kasirmu_bridge::diagnostics::install_panic_hook(log_dir.clone());
}

fn handle_pending_restore(app: &tauri::App) {
    // ── Pending restore request (C8, slice S4b) ───────────────────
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
    match crate::state::resolve_db_path(app.handle()) {
        Ok(db_path) => match recovery::consume_pending_restore(&db_path) {
            recovery::Outcome::NothingPending => {}
            recovery::Outcome::AlreadyClaimed => {
                tracing::warn!(
                    db = %db_path.display(),
                    "a restore request is pending but another boot holds the lock; leaving it alone"
                );
            }
            recovery::Outcome::Restored {
                candidate,
                snapshot,
            } => {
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
}

fn install_at_rest_key_logged() {
    // ── Per-install at-rest key (C1, slice S2b-2b) ────────────
    // Installed BEFORE `AppState::new` below, which opens the
    // database and is followed by the daemons that decrypt portable
    // credentials (sync API key, terminal secret, PG password, rate
    // key, LAN PSK, SMTP password, and the two PII columns).
    //
    // ORDER IS LOAD-BEARING. `portable_key` selects the derivation
    // at call time, so a read that happens before this line uses the
    // legacy derivation; on an install that already has rows written
    // under the per-install key, that read FAILS for data which is
    // perfectly intact. Installing late is worse than not installing
    // at all.
    //
    // On Android the resolved keyring is the Keystore-backed
    // backend (kasirmu-security android module), so a key is
    // generated once and read back thereafter. Every outcome is logged rather than
    // propagated: a machine with no usable keychain must still
    // start, because with no key installed the at-rest families
    // derive exactly as they did before this seam existed.
    match kasirmu_bridge::security::install_at_rest_key() {
        kasirmu_bridge::security::InstallKeyOutcome::Ready {
            installed_now,
            source,
        } => {
            tracing::info!(
                installed_now,
                source = ?source,
                "per-install at-rest key installed"
            );
        }
        kasirmu_bridge::security::InstallKeyOutcome::RefusedNonDurableKeyring => {
            // Hazard H3: generating here would orphan every row
            // written under a key that does not survive a restart.
            tracing::error!(
                "the OS keychain is not durable on this device, so no \
                             per-install at-rest key was created; at-rest values keep \
                             using the previous derivation for READS; new credential writes are REFUSED"
            );
        }
        kasirmu_bridge::security::InstallKeyOutcome::Unavailable(reason) => {
            tracing::error!(
                reason = %reason,
                "could not reach the OS keychain for the per-install at-rest \
                 key; at-rest values keep using the previous derivation for READS; new credential writes are REFUSED until the keychain works"
            );
        }
        // `InstallKeyOutcome` is `#[non_exhaustive]`, so a future
        // variant must not break this build. Nothing here is fatal
        // by design, so an unknown arm degrades to the same safe
        // statement rather than aborting a boot it cannot classify.
        other => {
            tracing::warn!(
                outcome = ?other,
                "unrecognised per-install at-rest key outcome; at-rest values \
                 keep using the previous derivation"
            );
        }
    }
}

fn build_and_manage_state(
    app: &mut tauri::App,
) -> Result<tauri::AppHandle, Box<dyn std::error::Error>> {
    let state =
        AppState::new(app.handle()).map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;

    // ── Module system lifecycle (shared startup) ──────────────
    platform_startup::init_module_system(&state.kernel, &state.db_path)?;

    // ── Exchange-rate auto-sync daemon (started for the first time) ─
    // Landed 2026-09-29 — see the same block in the desktop shell
    // (`apps/desktop-tauri/src/lib.rs`) for why it is inert until
    // `rate_sync.enabled` is on, and `init_rate_sync_at` for why it
    // opens its own WAL connection.
    platform_startup::init_rate_sync_at(&state.db_path);

    // ── Manage state BEFORE spawning background daemons ───────
    // Daemons access AppState via try_state(), which only works
    // after the state is managed. Managing first avoids the
    // daemon's first tick silently skipping because the state
    // isn't available yet.
    let app_handle = app.handle().clone();
    app.manage(state);
    Ok(app_handle)
}

fn spawn_server_origin_attestation(derive_app_handle: tauri::AppHandle) {
    // ── Attest the server origin (ADR #55) ──────────────────────
    // The cascade is what makes `main -> fallback` real: it asks each
    // compiled origin to prove it holds the license keypair and caches the
    // winner for the process, which `license_server_url()` then prefers.
    // Fire-and-forget on purpose: boot is never blocked on a probe, and an
    // unreachable MAIN degrades to the canonical default exactly as it does
    // today until the cascade resolves to the fallback.
    platform_startup::spawn_once("server origin attestation", async move {
        let nonce = kasirmu_core::attestation::generate_nonce();
        let attested = kasirmu_core::attestation::resolve_attested_origin(&nonce).await;
        match &attested {
            Some(resolved) => tracing::info!(
                origin = %resolved.url,
                source = resolved.source.as_str(),
                "server origin attested"
            ),
            None => tracing::warn!(
                "no server origin could be attested; staying on the compiled default"
            ),
        }
        // ── Point sync at the origin we just resolved ─────────────
        // Auth and sync are one host (ADR #55), so the sync URL is a fact
        // this device already holds — asking an operator to retype it is
        // asking for a value we resolved ourselves.
        //
        // Runs AFTER the cascade so it stores the attested winner rather
        // than the compiled default, and writes only when nothing is
        // configured: an explicit operator URL always wins. Only an
        // origin that actually attested may be persisted — when the
        // cascade resolves nothing (offline first boot), deriving from
        // `resolved_origin()` would freeze the env override or the
        // compiled MAIN default and block a later attested FALLBACK
        // (see `sync_origin`). It does NOT
        // enable sync and does NOT mint a credential, so sync still will
        // not start — the pill keeps saying "Not configured" until a
        // credential arrives. Enabling it here would draw a green dot over
        // 401s, because the status probe asks a public endpoint.
        {
            let state = derive_app_handle.state::<AppState>();
            let conn = state.db.lock().await;
            let attested_url = attested.as_ref().map(|resolved| resolved.url.as_str());
            if let Err(e) =
                crate::sync_origin::derive_sync_url_from_attested_origin(&conn, attested_url)
            {
                tracing::warn!(
                    error = %e,
                    "could not derive the sync server URL from the attested origin;                          sync settings left untouched"
                );
            }
        }
    });
}

fn spawn_hardware_bootstrap(app: &tauri::App) {
    // ── Hardware registry bootstrap ───────────────────────────
    // Same gap the desktop client had: AppState builds an empty
    // DriverRegistry and nothing registered into it, so every
    // printer, drawer and display command resolved None at
    // runtime. Config-driven only — DriverRegistry::discover()
    // is not called, because it binds whatever is attached under
    // hardware-derived ids and opens ports nobody named.
    let hardware_app_handle = app.handle().clone();
    platform_startup::spawn_once("hardware bootstrap", async move {
        let state = hardware_app_handle.state::<AppState>();
        let registry = state.registry.clone();
        let base_dir = crate::state::hardware_profile_base_dir(&state.db_path);
        let terminal_id =
            crate::state::hardware_profile_terminal_id(state.terminal_id.lock().await.clone());
        let (profile, terminals) = {
            let conn = state.db.lock().await;
            let store = kasirmu_core::db::Store::new(&conn);
            (
                // The load/refuse decision lives in
                // `hardware_profile_load`, where it is testable;
                // this phase only logs the refusal.
                match crate::hardware_profile_load::decide_hardware_profile_load(
                    base_dir.as_deref(),
                    terminal_id.as_deref(),
                ) {
                    crate::hardware_profile_load::HardwareProfileLoad::Load {
                        base_dir,
                        terminal_id,
                    } => platform_startup::hardware::load_profile(&conn, terminal_id, base_dir),
                    crate::hardware_profile_load::HardwareProfileLoad::RefuseNoAbsoluteBaseDir => {
                        tracing::warn!(
                            db_path = %state.db_path.display(),
                            "database path has no absolute directory; registering no \
                             hardware profile rather than reading one relative to \
                             the launch directory"
                        );
                        None
                    }
                    crate::hardware_profile_load::HardwareProfileLoad::RefuseTerminalId => {
                        // The refused id itself is not logged: it is
                        // blank, control-carrying, or path-shaped by
                        // construction, so it has no safe spelling.
                        tracing::warn!(
                            "bound terminal id is blank, garbled, or path-shaped; \
                             registering no hardware profile rather than keying \
                             by an identity that names no terminal"
                        );
                        None
                    }
                },
                store.list_active_edc_terminals().unwrap_or_else(|e| {
                    tracing::warn!(
                        error = %e,
                        "could not read configured card terminals; \
                         the card tender will fail closed"
                    );
                    Vec::new()
                }),
            )
        }; // Connection is !Send; guard dropped before any await.

        let mut report = match profile {
            Some(profile) => {
                platform_startup::hardware::register_hardware(&registry, &profile).await
            }
            None => {
                tracing::info!(
                    terminal_id = terminal_id.as_deref().unwrap_or("<refused>"),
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
}

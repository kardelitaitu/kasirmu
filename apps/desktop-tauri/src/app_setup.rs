//! Desktop setup phases 1–8 — the ordered warm-up that runs before the
//! slower background daemons.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). Key invariant:
//! the at-rest key is installed BEFORE `state::AppState::new` opens the
//! database (ADR #50/`storage-key-policy.md`), and a pending restore is
//! consumed before any connection is cloned into the daemons. Phases 9+
//! (cloud, daemons, LAN, local API) live in the `setup_*` modules this one
//! calls in order.

use crate::commands;
use crate::recovery;
use crate::state::{self, AppState};
use crate::{setup_cloud, setup_daemons, setup_lan, setup_local_api};
use std::path::Path;
use tauri::{Emitter, Manager};

/// Desktop setup orchestrator: each phase lives in its own
/// helper below (logging, restore, at-rest key, state build, daemon
/// spawns); this fn only fixes their order. Extracted 2026-12-26 when
/// the monolith measured cyclomatic complexity 66/64.
pub(crate) fn configure(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    init_logging_and_panic_hook(app);
    handle_pending_restore(app);
    install_at_rest_key_logged();
    build_and_manage_state(app)?;
    spawn_topology_recovery(app);
    spawn_hardware_bootstrap(app);

    // ── Show the main window after state restore ────────────
    // The window starts with visible:false to prevent initial
    // position flash while window-state restores its position/size.
    // After setup completes we explicitly show it. If the window
    // is not found (e.g. headless/CI), this is a no-op.
    bring_main_window_to_front(app.handle());

    setup_cloud::configure(app)?;
    setup_daemons::configure(app)?;
    setup_lan::configure(app)?;
    setup_local_api::configure(app)?;

    Ok(())
}

fn init_logging_and_panic_hook(app: &tauri::App) {
    // ── Structured logging: file sink first, stdout fallback ──────
    // Wiring landed 2026-09-29. `try_init_with_file_or_stdout` runs
    // the LOG-2 directory pre-flight and keeps the first working sink:
    // the platform-resolved log dir (rolling hourly files, 30-day
    // retention) when it is writable, stdout when it is not. This is
    // the first statement so every later log line in `setup` — recovery,
    // at-rest key, migrations — reaches the file.
    let log_dir = match state::resolve_log_dir(app.path().app_log_dir()) {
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
        Ok(db_path) => consume_pending_restore_logged(&db_path),
        Err(error) => {
            tracing::error!(
                error = %error,
                "cannot resolve the database path to check for a pending restore request; booting normally"
            );
        }
    }
}

/// Consume a pending restore request for an already-resolved database
/// path, logging every outcome and never failing the boot.
///
/// Split out of the boot helper, which needed a live tauri App just to
/// resolve the path: this half is a pure function of the path, so the
/// boot-time restore decision can be driven by a test.
pub(crate) fn consume_pending_restore_logged(db_path: &Path) {
    match recovery::consume_pending_restore(db_path) {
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
    }
}

fn install_at_rest_key_logged() {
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
    log_at_rest_key_notice(classify_at_rest_key_outcome(
        kasirmu_bridge::security::install_at_rest_key(),
    ));
}

/// The boot-log verdict for one at-rest key install outcome.
///
/// Split from the logging so every outcome can be exercised without a
/// keychain: on a machine that boots with the at-rest derivation off, the
/// boot log is the only diagnosis support has, so what it says about each
/// outcome is worth pinning. `Installed` keeps the two facts a reader needs
/// (did this boot install it, was it generated or loaded) because "already
/// installed" and "installed now" are different support answers, as are a
/// loaded key and a freshly minted one — only the latter can orphan rows
/// written under an earlier key.
#[derive(Debug, PartialEq, Eq)]
enum AtRestKeyNotice {
    /// A key is installed. `installed_now` is false when a previous boot
    /// installed it (not an error); `generated` distinguishes a freshly
    /// minted key from one loaded out of the keychain.
    Installed {
        installed_now: bool,
        generated: bool,
    },
    /// No key was generated because the keyring cannot hold one across a
    /// restart (hazard H3). Not an error: generating one would orphan every
    /// row written under it.
    KeyringNotDurable,
    /// The keychain could not be read or written. Carries the reason for the
    /// log, never key material.
    KeychainUnavailable(String),
    /// A variant this build does not know, because `InstallKeyOutcome` is
    /// `#[non_exhaustive]`. Degrades to the same safe statement as the two
    /// refusals rather than aborting a boot it cannot classify.
    Unrecognised,
}

fn classify_at_rest_key_outcome(
    outcome: kasirmu_bridge::security::InstallKeyOutcome,
) -> AtRestKeyNotice {
    use kasirmu_bridge::security::{InstallKeyOutcome, InstallKeySource};
    match outcome {
        InstallKeyOutcome::Ready {
            installed_now,
            source,
        } => AtRestKeyNotice::Installed {
            installed_now,
            generated: matches!(source, InstallKeySource::Generated),
        },
        InstallKeyOutcome::RefusedNonDurableKeyring => AtRestKeyNotice::KeyringNotDurable,
        InstallKeyOutcome::Unavailable(reason) => AtRestKeyNotice::KeychainUnavailable(reason),
        _ => AtRestKeyNotice::Unrecognised,
    }
}

fn log_at_rest_key_notice(notice: AtRestKeyNotice) {
    match notice {
        AtRestKeyNotice::Installed {
            installed_now,
            generated,
        } => {
            tracing::info!(
                installed_now,
                generated,
                "per-install at-rest key installed"
            );
        }
        AtRestKeyNotice::KeyringNotDurable => {
            tracing::error!(
                "the OS keychain is not durable on this machine, so no \
                         per-install at-rest key was created; at-rest values keep \
                         using the previous derivation"
            );
        }
        AtRestKeyNotice::KeychainUnavailable(reason) => {
            tracing::error!(
                reason = %reason,
                "could not reach the OS keychain for the per-install at-rest \
                 key; at-rest values keep using the previous derivation for READS; new credential writes are REFUSED until the keychain works"
            );
        }
        AtRestKeyNotice::Unrecognised => {
            tracing::warn!(
                "unrecognised per-install at-rest key outcome; at-rest values \
                 keep using the previous derivation"
            );
        }
    }
}

fn build_and_manage_state(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let state =
        AppState::new(app.handle()).map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;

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
    platform_startup::event_handlers::set_settings_emit_fn(Box::new(move |event_name, payload| {
        let _ = app_handle.emit(event_name, payload);
    }));

    app.manage(state);
    Ok(())
}

fn spawn_topology_recovery(app: &tauri::App) {
    // Recover a journaled cross-database topology Apply at startup,
    // before the user can issue another mutation. The Apply mutex
    // also serializes this recovery with any early UI request.
    let recovery_app_handle = app.handle().clone();
    platform_startup::spawn_once("topology recovery", async move {
        let state = recovery_app_handle.state::<AppState>();
        if let Err(error) =
            commands::topology::recover_pending_topology_apply_at_startup(&state).await
        {
            tracing::error!(error = %error, "topology recovery failed; Apply remains blocked until recovery succeeds");
        }
    });
}

/// Decide the base directory the hardware-profile file fallback may
/// read from: the database's own directory, and only when that is
/// absolute. `None` means register no profile.
///
/// `load_profile` falls back to
/// `<base_dir>/terminal_profiles/<terminal_id>.json` when the database
/// has no row, and a profile names the printer receipts are sent to.
/// A relative base — a bare `kasir.db` whose parent is `""`, a
/// `./kasir.db`, or the old `"."` fallback for a parentless path —
/// would read that file relative to whatever directory the process
/// was launched from, so a planted profile there could redirect
/// receipts. The database path is built from the app data dir, so a
/// non-absolute parent means resolution already went wrong; failing
/// closed (no profile, card terminals still register from the
/// database) beats guessing a directory.
fn hardware_profile_base_dir(db_path: &std::path::Path) -> Option<std::path::PathBuf> {
    match db_path.parent() {
        Some(parent) if parent.is_absolute() => Some(parent.to_path_buf()),
        _ => None,
    }
}

/// Decide which terminal identity the hardware-profile lookup keys by.
/// `None` from this fn means register no profile at all.
///
/// No bound terminal (`None` in) is the normal single-terminal
/// install, and it keys by the literal `"unknown"`: that is the
/// identity the bridge hardware doors save and read under for an
/// unregistered terminal, so the profile the operator configured is
/// the one bootstrap registers. Inventing a unique id here, or
/// refusing, would orphan that profile and leave the printer
/// unregistered; the `"unknown"` row/file lives in this install's own
/// database and app-data directory, so it is not shared with other
/// terminals.
///
/// A present id is used verbatim — padding included, matching the
/// spelling the settings doors keyed by — unless it names nothing or
/// is garbled (blank or control-carrying, per the foundation identity
/// seam's whitespace-allowing classifier) or is path-shaped:
/// `load_profile` interpolates the id into
/// `terminal_profiles/<id>.json` unsanitised, so a separator would
/// escape the profile directory. Those refuse rather than fall back
/// to `"unknown"`, which would register the unregistered profile's
/// printer on a terminal claiming an identity of its own. Minted
/// terminal ids are UUIDs, so a refused shape means a corrupt or
/// replicated row, never a legitimate registration.
fn hardware_profile_terminal_id(terminal_id: Option<String>) -> Option<String> {
    let Some(terminal_id) = terminal_id else {
        return Some("unknown".to_string());
    };
    if foundation::identity::classify_identity_allowing_whitespace(&terminal_id).is_err()
        || terminal_id.contains(['/', '\\'])
    {
        return None;
    }
    Some(terminal_id)
}

fn spawn_hardware_bootstrap(app: &tauri::App) {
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
        let base_dir = hardware_profile_base_dir(&state.db_path);
        // Same resolution the settings screen uses, so the profile
        // this reads is the one the operator edits.
        let terminal_id = hardware_profile_terminal_id(state.terminal_id.lock().await.clone());
        let (profile, terminals) = {
            let conn = state.db.lock().await;
            let store = kasirmu_core::db::Store::new(&conn);
            (
                match (&base_dir, &terminal_id) {
                    (Some(base_dir), Some(terminal_id)) => {
                        platform_startup::hardware::load_profile(&conn, terminal_id, base_dir)
                    }
                    (None, _) => {
                        tracing::warn!(
                            db_path = %state.db_path.display(),
                            "database path has no absolute directory; registering no \
                             hardware profile rather than reading one relative to \
                             the launch directory"
                        );
                        None
                    }
                    (Some(_), None) => {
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
        }; // Connection is !Send; the guard is dropped before any await.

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

/// Shows the main window and brings it to the front.
///
/// Used at startup, and after the device-link flow: the Google consent screen runs in the
/// system browser, so when it finishes the app is behind a browser window. Without this the
/// merchant is left in a tab that (correctly) no longer navigates anywhere, wondering whether
/// the sign-in landed.
///
/// Every step is best-effort and ignored: a shell without a window (headless, CI, the tablet)
/// has nothing to raise, and a window manager that refuses the request must not fail setup.
pub(crate) fn bring_main_window_to_front(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.show();
    // A minimised window stays minimised on macOS even after show()/set_focus().
    let _ = window.unminimize();
    let _ = window.set_focus();
}

#[cfg(test)]
#[path = "app_setup_tests.rs"]
mod app_setup_tests;

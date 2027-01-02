/*
last audited 25-07-26 by RSA-Agent (desktop-tauri slice C: lib verified)
crate: desktop-tauri | status: SAFE | lint: CLEAN
findings: clean — Tauri builder with plugin registrations, documented invoke_handler ordering convention, test-only Windows manifest link_section with full documentation; no unsafe in production paths
next: none | perf: N/A
*/
//! Tauri v2 application entry point.
//!
//! Wires the [`state::AppState`] (DB connection, driver registry, config) into the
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
//! `python scripts/verify/verify-ipc-parity.py` instead of trusting the number here.

/// Tauri builder chain — plugin list, command registry, boot mapping.
mod app_builder;
/// Setup phases 1–8: ordered warm-up that precedes the daemons.
mod app_setup;
/// The browser-opener URL gate (https-only), kept out of
/// `commands::browser` so it is testable without Tauri.
mod browser_url;
/// All `#[tauri::command]` handlers, organised by domain.
pub mod commands;
/// Background email report scheduler.
pub mod email_scheduler;
/// Single error type for every Tauri command.
pub mod error;
/// Image push scheduler daemon (spec 0046b §3.6) — drains the local
/// `image_push_queue` to the cloud batch endpoint on a jittered cadence.
mod image_push;
pub mod ipc_specta;
/// Shared KDS queue snapshot cache classification for the scoped refresh.
mod kds_cache;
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
/// Runs from `app_setup::configure` (the setup closure), BEFORE [`state::AppState::new`] opens the
/// database — the only moment a restore swap is safe, because nothing has yet
/// cloned the connection into the detached daemons that cannot be forced closed.
mod recovery;
/// Cloud connectivity phases (auto-provision, attest, sync daemon).
mod setup_cloud;
/// Background daemons (prune, image, email, session, KDS, audit, PG).
mod setup_daemons;
/// LAN phases (event forwarding, kds-sync queue provider).
mod setup_lan;
/// Loopback local REST API phase.
mod setup_local_api;
// The young-instance guard lives in platform-instance-guard now: the tablet shell calls
// the same implementation from its own entry point.
/// Global application state (DB, kernel, sync daemon, registry).
pub mod state;

/// Debug-only bootstrap that connects the desktop client to the local
/// dev sync server (`scripts/dev/start-local-sync.bat` → `:3099`) without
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
        platform_instance_guard::Acquisition::Failed(error) => {
            // The tracing subscriber is initialized below, so this early boot failure
            // must go directly to stderr or the diagnostic is lost before exit.
            eprintln!("failed to acquire single-instance guard: {error:?}");
            std::process::exit(1);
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
    let result: Result<(), AppError> = app_builder::build_app();

    tracing::info!("application shutting down");
    // Kernel shutdown happens in AppState::drop() — see state.rs.

    if let Err(e) = result {
        tracing::error!(error = %e, "kasir.mu exited with error");
        // Flush buffered file-log lines before exit(1) skips destructors.
        kasirmu_logging::shutdown_file_logging();
        std::process::exit(1);
    }
    // Orderly exit: drain the lossy file writer so the shutdown lines
    // above reach disk; dropped-line total reports itself on stderr.
    kasirmu_logging::shutdown_file_logging();
}

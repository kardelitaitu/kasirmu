/*
last audited 25-07-26 by RSA-Agent (mobile-tauri slice A: verified)
crate: kasirmu-mobile | status: SAFE | lint: CLEAN
findings: clean — matches desktop-tauri guarded patterns. Coverage note: verified under the risk-ranked sampling protocol (global sweep clean), not line-by-line deep read
next: none | perf: N/A
*/
//! kasir.mu tablet shell (Tauri v2 mobile).
//!
//! Registers the same business modules as the desktop client but
//! with a mobile-optimised Tauri configuration (no window, touch
//! gestures, mobile plugins).
//!
//! The heavy lifting (DB, commands, event handlers) is delegated to
//! the shared crates (`kasirmu-core`, `platform-kernel`, `modules-*`).
//! This file wires them into a Tauri v2 mobile app.

/// Tauri builder chain — plugin list, command registry, boot mapping.
#[cfg(not(test))]
mod app_builder;
/// Setup phases: logging through hardware/attestation, then the daemons.
#[cfg(not(test))]
mod app_setup;
pub mod ipc_specta;
/// Long-lived background daemons (session, memo, audit, sync).
/// Compiled in test builds too (like the desktop shell) so the
/// schedule/prune logic pinned in `setup_daemons_tests` runs;
/// nothing calls `configure` under test.
#[cfg_attr(test, allow(dead_code))]
mod setup_daemons;
/// LAN phases (image download cache, LAN peer client).
/// Compiled in test builds too (like `setup_daemons`) so the LAN
/// receive loop's lag handling pinned in `setup_lan_tests` runs;
/// nothing calls `configure` under test.
#[cfg_attr(test, allow(dead_code))]
mod setup_lan;

/// The audit retention sweep's tier gate, kept out of
/// `setup_daemons` so the gate is testable in isolation (the
/// desktop twin lives inside its `setup_daemons`).
#[cfg_attr(test, allow(dead_code))]
mod audit_retention;
/// The browser-opener URL gate (https-only), kept out of
/// `commands::browser` so it is testable without Tauri.
mod browser_url;
/// All `#[tauri::command]` handlers.
pub mod commands;
/// Single error type for every Tauri command.
pub mod error;
/// The hardware-profile load gate, kept out of `app_setup` so it is
/// testable (same reason as `sync_origin`: `app_setup` is
/// `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod hardware_profile_load;
/// LAN KDS ticket construction, kept out of `setup_lan` so it is testable
/// (same reason as `sync_origin`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod kds_ticket;
/// The LAN client's reconnect ladder, kept out of `setup_lan` so it is testable.
mod lan_backoff;
/// CRDT delta announcement decisions (announce only batches this store
/// accepted), kept out of `setup_lan` so they are testable (same reason
/// as `lan_table_lease`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_crdt;
/// The LAN client's dial decision (unreadable-key refusal), kept out of
/// `setup_lan` so it is testable (same reason as `lan_backoff`).
#[cfg_attr(test, allow(dead_code))]
mod lan_dial;
/// Discovery-snapshot announcement decisions (announce only snapshots
/// this store applied or attempted to ingest), kept out of `setup_lan` so
/// they are testable (same reason as `lan_table_status`:
/// `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_discovery;
/// The tablet LAN identity loader, kept out of `setup_lan` so it is testable
/// (same reason as `lan_backoff`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_identity;
/// KDS event announcement decisions (announce only events this store
/// attempted/applied), kept out of `setup_lan` so they are testable
/// (same reason as `lan_discovery`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_kds;
/// Raw LAN event classification (tag/shape, never substring), kept out of
/// `setup_lan` so it is testable (same reason as `lan_dial`:
/// `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_raw_event;
/// Table-lease announcement decisions (announce only tracker-accepted
/// transitions), kept out of `setup_lan` so they are testable (same reason
/// as `lan_raw_event`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_table_lease;
/// Table-status announcement decisions (announce only transitions this
/// store applied), kept out of `setup_lan` so they are testable (same
/// reason as `lan_crdt`: `setup_lan` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod lan_table_status;
/// LAN uplink event construction for tablet-originated KDS transitions,
/// kept out of commands::kds so the wire frame is testable (the send
/// itself rides the global handle below, which has no test seam).
#[cfg_attr(test, allow(dead_code))]
mod lan_uplink;
/// Sync-URL derivation from the attested origin, kept out of
/// `app_setup` so it is testable (same reason as `lan_identity`:
/// `app_setup` is `cfg(not(test))`).
#[cfg_attr(test, allow(dead_code))]
mod sync_origin;

/// Tablet image download manager daemon (spec 0046b §3.7) — keeps the
/// local image cache (`$APPCACHE/images/`) in sync with the catalog.
mod image_download;
/// Boot-time consumer of a pending restore request (C8, slice S4b).
///
/// Runs from `app_setup::configure` (the setup closure), BEFORE [`state::AppState::new`] opens the
/// database — the only moment a restore swap is safe, because nothing has yet
/// cloned the connection into the detached daemons that cannot be forced closed.
/// The tablet twin of `apps/desktop-tauri/src/recovery.rs` (slice S4a).
///
/// `mod app_setup` is compiled out under `#[cfg(not(test))]` above, so in a test
/// build nothing calls `consume_pending_restore` and the module is test-only
/// reachable — hence the `allow(dead_code)` below. The desktop shell compiles
/// `app_setup` in test builds and needs no attribute.
#[cfg_attr(test, allow(dead_code))]
mod recovery;
/// Global application state (DB, kernel, sync daemon).
pub mod state;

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

#[cfg(not(test))]
use crate::error::AppError;

/// WorkManager wakeup hook for the tablet sync daemon (read only by
/// the Android JNI entry points below). Replaceable, not `OnceLock`:
/// a second `configure` installs a new daemon and the hook must
/// follow it, not silently nudge the replaced daemon forever.
static SYNC_WAKEUP_HOOK: std::sync::RwLock<Option<std::sync::Arc<tokio::sync::Notify>>> =
    std::sync::RwLock::new(None);

/// Install `notify` as the wakeup target, replacing any previous
/// daemon. Poison is recovered: the stored `Arc` cannot be torn.
pub(crate) fn install_sync_wakeup_hook(notify: std::sync::Arc<tokio::sync::Notify>) {
    let mut hook = SYNC_WAKEUP_HOOK
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *hook = Some(notify);
}

/// Nudge the installed daemon; absence (WorkManager fired before
/// setup) is a no-op.
#[cfg_attr(not(all(not(test), target_os = "android")), allow(dead_code))]
pub(crate) fn nudge_sync_daemon() {
    let notify = SYNC_WAKEUP_HOOK
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some(notify) = notify {
        notify.notify_one();
    }
}

/// Global handle for the LAN client connection to send uplink messages to the server.
pub static LAN_CLIENT_HANDLE: std::sync::RwLock<Option<kasirmu_lan::LanClientHandle>> =
    std::sync::RwLock::new(None);

/// Install `handle` as the uplink target, replacing any previous
/// session's. Poison is recovered, like the sync wakeup hook
/// above: an `Option<handle>` cannot be torn, and swallowing a
/// poisoned lock would leave uplinks aimed at a stopped session
/// (or nowhere) for the life of the process.
pub(crate) fn install_lan_client_handle(handle: kasirmu_lan::LanClientHandle) {
    *LAN_CLIENT_HANDLE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
}

/// Drop the uplink target when a session ends (pairing cleared or
/// configuration changed). Poison is recovered for the same
/// reason as install: a swallowed clear would keep sending
/// uplinks into the stopped client after unpairing.
pub(crate) fn clear_lan_client_handle() {
    *LAN_CLIENT_HANDLE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// Send a raw JSON uplink event (e.g. KdsSyncEvent or TableSyncEvent) to the LAN server.
pub fn send_lan_uplink(msg: String) {
    let guard = LAN_CLIENT_HANDLE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(handle) = guard.as_ref() {
        let _ = handle.send(msg);
    }
}

/// JNI bridge called by `mu.kasir.mobile.SyncWorker` to trigger an immediate
/// background sync drain when Android WorkManager fires.
// Edition 2024 makes `unsafe_attr_outside_unsafe` a hard error, so the
// attribute has to be `#[unsafe(no_mangle)]`. A host build never reaches this
// line — the `target_os = "android"` cfg above excludes it — which is why
// `cargo check -p kasirmu-mobile` stays green while the Android cross-build
// fails on it. Both JNI entry points below need the same form.
// SAFETY: the two `*mut c_void` JNI parameters are never dereferenced — the body only
// reads a `tokio::sync::Notify` out of the static hook — so the pointers' provenance is
// irrelevant to soundness. `#[unsafe(no_mangle)]` itself is required, not optional:
// edition 2024 makes `unsafe_attr_outside_unsafe` a hard error, so the attribute must be
// wrapped (see the comment above). The symbol name is the JNI convention the Android
// `SyncWorker` class looks up, and changing it would fail that lookup at runtime.
#[cfg(all(not(test), target_os = "android"))]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_mu_kasir_mobile_SyncWorker_00024Companion_nativeNudgeSync(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) {
    nudge_sync_daemon();
}

/// Fallback JNI symbol for direct static invocation.
// SAFETY: same shape as the companion entry point above — no pointer is dereferenced,
// the body only notifies the static wake-up hook. Kept as a second exported symbol
// because the Android side may invoke either the Companion or the static form; both are
// `no_mangle` and both are cfg-gated to Android.
#[cfg(all(not(test), target_os = "android"))]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_mu_kasir_mobile_SyncWorker_nativeNudgeSync(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) {
    nudge_sync_daemon();
}

/// Application entry point, called by `main.rs`.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[allow(deprecated)]
pub fn run() {
    // Claim the process-level instance guard before the runtime, the WebView or the store
    // open. On Android the OS already enforces one instance, so this returns Acquired
    // without doing anything; on a dev machine running the tablet shell twice it is the same
    // race the desktop shell guards against (see platform_instance_guard).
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

    // Structured logging is initialised in the `setup` closure below (see the
    // note there): the file sink needs the platform-resolved log directory, so
    // it cannot run here. Test builds compile that closure out under
    // #[cfg(not(test))], so the stdout initialiser is kept for this path only —
    // and it is `try_`, not `init`, so a test harness that already set a
    // subscriber cannot make run() panic.
    #[cfg(test)]
    let _ = kasirmu_logging::try_init();
    #[cfg(not(test))]
    {
        let result: Result<(), AppError> = app_builder::build_app();
        tracing::info!("tablet: shutting down");
        // Kernel shutdown happens in AppState::drop() — see state.rs.

        if let Err(e) = result {
            tracing::error!(error = %e, "kasir.mu tablet exited with error");
            // Flush buffered file-log lines before exit(1) skips destructors.
            kasirmu_logging::shutdown_file_logging();
            std::process::exit(1);
        }
        // Orderly exit: drain the lossy file writer so the shutdown
        // lines above reach disk; dropped total reports on stderr.
        kasirmu_logging::shutdown_file_logging();
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

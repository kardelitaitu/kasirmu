//! Command-level tests for the local API surface. The heavy lifting
//! (bind/serve/mint) is covered in `local_api_tests.rs`; these cover the
//! status projection and setting persistence the IPC layer adds.

use super::*;
use crate::state::AppState;
// The production module dropped its `tauri::Manager` import when the seam
// removed the AppHandle parameters; the trait is needed HERE for `app.state()`.
use tauri::Manager as _;

/// One-shot start-failure injection for the bind-race rollback tests:
/// armed with the running server's port, consumed by the next
/// `start_and_store` on that port (the `cfg(test)` hook there).
/// A port SET, not a single slot: two rollback tests arm in parallel
/// and must neither overwrite nor consume each other's injection.
static FAIL_NEXT_START_PORTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<u16>>,
> = std::sync::LazyLock::new(std::sync::Mutex::default);

fn arm_fail_next_start(port: u16) {
    FAIL_NEXT_START_PORTS.lock().unwrap().insert(port);
}

pub(super) fn take_fail_next_start(port: u16) -> bool {
    FAIL_NEXT_START_PORTS.lock().unwrap().remove(&port)
}

#[tokio::test]
async fn build_status_reflects_settings_and_slot() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());

    // Fresh install: off, not running, default port, no URL.
    let s = build_status(&state).await.unwrap();
    assert!(!s.enabled);
    assert!(!s.running);
    assert_eq!(s.port, local_api::DEFAULT_PORT);
    assert!(s.base_url.is_none());

    // Enabled intent + custom port surface without a running server.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "1").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4010").unwrap();
    }
    let s = build_status(&state).await.unwrap();
    assert!(s.enabled);
    assert!(!s.running);
    assert_eq!(s.port, 4010);
    assert!(s.base_url.is_none());
}

#[tokio::test]
async fn build_status_reports_running_handle() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    // Bound HERE, not returned from a helper: the guard deletes the directory
    // on drop, so it must outlive every use of the directory below.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-cmd");
    let dir = scratch.path().to_path_buf();
    let handle = local_api::start(
        state.db.clone(),
        state.db_path.clone(),
        dir.clone(),
        "f".repeat(32),
        0,
    )
    .await
    .unwrap();
    let base_url = handle.base_url.clone();
    *state.local_api.lock().await = Some(handle);

    let s = build_status(&state).await.unwrap();
    assert!(s.running);
    assert_eq!(s.base_url.as_deref(), Some(base_url.as_str()));

    // Stop path mirrors the command's disable branch.
    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop();
    }
    let s = build_status(&state).await.unwrap();
    assert!(!s.running);
    assert!(s.base_url.is_none());
}

#[tokio::test]
async fn mint_uses_persisted_secret_stably() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    let first = local_api::mint_token(&secret, "script-a", Some(1)).unwrap();
    let second_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    assert_eq!(
        secret, second_secret,
        "secret must not rotate between mints"
    );
    let second = local_api::mint_token(&second_secret, "script-b", Some(1)).unwrap();
    assert_ne!(first.token_id, second.token_id);
    // Both validate under the same per-install secret.
    for t in [&first.token, &second.token] {
        assert!(
            kasirmu_api::auth::validate_token_with_secret(t, Some(&secret))
                .await
                .is_ok()
        );
    }
}

// ── Lifecycle helpers (run_* bodies, review LOW-7) ─────────────────

/// A free loopback port a test can persist BEFORE the server binds it.
///
/// The port cannot be reserved: the persisted setting must name it
/// before `run_set_enabled` binds, so any probe listener is dropped
/// first and the number sits unclaimed through the caller's setup.
/// Probing with `:0` picks from the OS ephemeral range, which is
/// exactly the pool parallel nextest processes draw from for their
/// own `:0` servers and outbound client sockets — one of them can
/// claim the dropped number before this test binds it, and the
/// enable then fails `Address already in use` (CI shard 1,
/// 2026-12-31: `set_store_to_unopenable_store_keeps_running_server`
/// binding 127.0.0.1:43043, rescued by retry). Allocating below
/// every platform's ephemeral floor (Linux 32768, macOS/Windows
/// 49152) removes that squatter class entirely — including for the
/// stop/start rebinds of restart and rollback, which no enable-time
/// retry could cover. The start offset spreads by PID (concurrent
/// nextest processes have distinct, near-sequential PIDs) and by a
/// per-process counter stride, so neighbours and successive
/// allocations in one process do not pick the same candidate; the
/// probe bind still verifies the candidate is free right now. The
/// only remaining squatter is a process explicitly binding that
/// exact below-ephemeral number inside the window.
fn probe_free_port() -> u16 {
    probe_free_port_on(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
        .expect("a free below-ephemeral loopback port")
}

fn probe_free_port_on(addr: std::net::IpAddr) -> Option<u16> {
    const BASE: u32 = 20_000;
    const SPAN: u32 = 32_768 - BASE;
    static ALLOCATIONS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nth = ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let start = (std::process::id() % SPAN + nth % SPAN * 4_099) % SPAN;
    (0..SPAN).find_map(|step| {
        let candidate = (BASE + (start + step * 101) % SPAN) as u16;
        std::net::TcpListener::bind((addr, candidate))
            .ok()
            .map(|_| candidate)
    })
}

#[test]
fn probe_free_port_stays_below_the_ephemeral_range() {
    let first = probe_free_port();
    let second = probe_free_port();
    for port in [first, second] {
        assert!((20_000..32_768).contains(&port), "{port}");
        // Free right now: the probe verified it and nothing in this
        // process has claimed it since.
        std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    }
    assert_ne!(first, second);
}

/// State wired for real start/stop cycles: fresh global DB (port
/// pre-persisted on the raw connection before wrapping — no lock needed,
/// `blocking_lock` would panic inside the test runtime), isolated store
/// dir, and a below-ephemeral free port (`probe_free_port`).
///
/// The scratch dir is returned WITH its `ScratchDir` guard, never as a bare
/// path: the guard deletes the directory on drop, so building it here and
/// returning only `tmp.join("images")` would delete the tree before the
/// caller's server ever wrote to it. Every caller binds the guard for as long
/// as it uses the state.
fn lifecycle_state() -> (
    AppState,
    std::path::PathBuf,
    u16,
    kasirmu_test_support::ScratchDir,
) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-life");
    let tmp = scratch.path().to_path_buf();
    let conn = kasirmu_core::migrations::fresh_db();
    // Probe AFTER fresh_db: migrations are the longest setup step, and
    // every moment between probe and bind is squatter window.
    let port = probe_free_port();
    kasirmu_core::Settings::set(&conn, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    (state, tmp.join("images"), port, scratch)
}

#[tokio::test]
async fn enable_disable_cycle_binds_serves_and_persists() {
    let (state, image_dir, port, _scratch) = lifecycle_state();
    let s = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert!(s.enabled && s.running);
    assert_eq!(
        s.base_url.as_deref(),
        Some(format!("http://127.0.0.1:{port}/api/v1").as_str())
    );

    // The server answers on the configured port.
    let health = reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health")).await;
    assert!(health.is_ok(), "loopback server must accept connections");

    let s = run_set_enabled(&state, image_dir.clone(), false)
        .await
        .unwrap();
    assert!(!s.running);
    assert!(!s.enabled);
    {
        let db = state.db.lock().await;
        assert_eq!(
            kasirmu_core::Settings::get(&db, local_api::SETTINGS_ENABLED).unwrap(),
            Some("0".into())
        );
    }
    // `_scratch` drops here and removes the whole tree; the server is already stopped.
}

#[tokio::test]
async fn enable_is_idempotent_while_running() {
    let (state, image_dir, port, _scratch) = lifecycle_state();
    let first = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let second = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(first.base_url, second.base_url);
    assert_eq!(
        second.base_url,
        Some(format!("http://127.0.0.1:{port}/api/v1"))
    );
    // `_scratch` drops here and removes the whole tree; nothing deletes it under the running server first.
}

#[tokio::test]
async fn enable_while_running_persists_enabled_intent() {
    // A server started without the persisted intent (boot auto-start
    // race, or a start_and_store caller) must still record the
    // operator's enable, or the next boot silently leaves it off
    // while this session reported success.
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    start_and_store(&state, image_dir.clone(), 0).await.unwrap();
    assert!(!build_status(&state).await.unwrap().enabled);

    let s = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert!(s.running);
    assert!(s.enabled, "enable must persist even when already running");
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_ENABLED).unwrap(),
        Some("1".into())
    );
}

#[tokio::test]
async fn enable_with_taken_port_errors_and_stays_off() {
    let (state, image_dir, port, _scratch) = lifecycle_state();
    // Occupy the configured port before the enable attempt.
    let squatter = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let err = run_set_enabled(&state, image_dir.clone(), true).await;
    assert!(err.is_err(), "bind conflict must surface as Err");
    let s = build_status(&state).await.unwrap();
    assert!(
        !s.running && !s.enabled,
        "failed enable must not persist on"
    );
    drop(squatter); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    // `_scratch` drops here and removes the whole tree; the failed enable left no server running.
}

#[tokio::test]
async fn set_port_restarts_running_server_on_new_port() {
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let new_port = probe_free_port();

    let s = run_set_port(&state, image_dir.clone(), new_port)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.port, new_port);
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{new_port}/api/v1"))
    );
    // Old port is gone, new port answers.
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_err()
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{new_port}/api/v1/health"))
            .await
            .is_ok()
    );

    // Out-of-range rejected without touching the running server.
    let err = run_set_port(&state, image_dir.clone(), 80)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)));
    assert!(build_status(&state).await.unwrap().running);
    // `_scratch` drops here and removes the whole tree; the server on `new_port` is still using it.
}

#[tokio::test]
async fn set_port_to_serving_port_aligns_persisted_without_restart() {
    // Re-saving the port the server already serves must not stop and
    // restart a working API: that drops in-flight clients and turns a
    // no-change save into a bind race that can leave the API dead.
    // It still persists, so a diverged persisted value (rollback
    // restore failure) is aligned back to the serving port for boot.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let diverged = probe_free_port();
    assert_ne!(diverged, port);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_PORT, &diverged.to_string()).unwrap();
    }
    // Any restart attempt on the serving port would consume this and
    // fail; a same-port save must never attempt one.
    arm_fail_next_start(port);

    let s = run_set_port(&state, image_dir.clone(), port).await.unwrap();
    assert!(s.running);
    assert_eq!(s.port, port);
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        take_fail_next_start(port),
        "same-port save must not attempt a restart"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must keep answering"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(port.to_string()),
        "persisted port must align to the serving port"
    );
}

#[tokio::test]
async fn set_port_to_persisted_but_not_serving_port_restarts_onto_it() {
    // The no-op is keyed on the SERVING port, not the persisted one:
    // when persisted and serving have diverged, setting the persisted
    // value is the recovery path that moves the server onto it.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let new_port = probe_free_port();
    assert_ne!(new_port, old_port);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_PORT, &new_port.to_string()).unwrap();
    }

    let s = run_set_port(&state, image_dir.clone(), new_port)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.port, new_port);
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{new_port}/api/v1"))
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{new_port}/api/v1/health"))
            .await
            .is_ok(),
        "server must move onto the persisted port"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn set_port_while_stopped_still_persists_same_resolved_port() {
    // Stopped, there is no serving port to no-op against: an explicit
    // set of the already-resolved value must still persist it, here
    // repairing a garbage stored value that merely resolves to it.
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_PORT, "garbage").unwrap();
    }

    let s = run_set_port(&state, image_dir.clone(), local_api::DEFAULT_PORT)
        .await
        .unwrap();
    assert!(!s.running);
    assert_eq!(s.port, local_api::DEFAULT_PORT);
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(local_api::DEFAULT_PORT.to_string())
    );
}

#[tokio::test]
async fn set_port_to_taken_port_rolls_back_to_running_server() {
    // A failed restart must not kill a working server: the merchant
    // scripts keep hitting the old port, and the persisted setting
    // must keep describing the server that is actually up.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    // Squat on the target port so the restart bind fails.
    let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken_port = squatter.local_addr().unwrap().port();
    assert_ne!(taken_port, old_port);

    let err = run_set_port(&state, image_dir.clone(), taken_port).await;
    assert!(err.is_err(), "bind conflict must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "old server must be restored after failed restart"
    );
    assert_eq!(s.port, old_port, "persisted port must roll back");
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{old_port}/api/v1"))
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_ok(),
        "rolled-back server must answer on the old port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(old_port.to_string())
    );
    drop(squatter); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

#[tokio::test]
async fn set_port_refuses_terminal_channel_port_without_touching_running_server() {
    // 9180 is the terminal channel's port: the LAN event forwarder
    // binds it unconditionally (127.0.0.1 by default), so the
    // loopback API must never be moved onto it -- the LAN surface
    // already refuses it outright, and a persisted 9180 would fail
    // every boot bind (or steal the channel's socket by binding
    // first). The refusal must leave the running server and the
    // persisted port exactly as they were.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    assert_ne!(old_port, crate::setup_local_api::TERMINAL_CHANNEL_PORT);
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();

    let err = run_set_port(
        &state,
        image_dir.clone(),
        crate::setup_local_api::TERMINAL_CHANNEL_PORT,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    assert!(
        err.to_string().contains("9180"),
        "error must name the refused port: {err}"
    );
    assert!(
        err.to_string().contains("terminal"),
        "error must name the terminal channel: {err}"
    );

    let s = build_status(&state).await.unwrap();
    assert!(s.running, "refusal must not stop the running server");
    assert_eq!(s.port, old_port);
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must keep answering"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(old_port.to_string()),
        "refusal must not persist the colliding port"
    );
}

#[tokio::test]
async fn set_port_refuses_configured_lan_port_even_while_lan_disabled() {
    // Mirror of the LAN save rule: shape is validated even while a
    // surface is off, because a colliding pair persisted now is
    // inherited the moment LAN is switched on (its save then
    // refuses the LAN port for colliding with loopback). The
    // refusal follows the CONFIGURED LAN port, not a hard-coded
    // number: moving the LAN port away frees the number again.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    assert_ne!(old_port, local_api::DEFAULT_LAN_PORT);

    // Nothing configured: the default LAN port is already reserved.
    let err = run_set_port(&state, image_dir.clone(), local_api::DEFAULT_LAN_PORT)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    assert!(
        err.to_string().contains("LAN"),
        "error must name the LAN surface: {err}"
    );

    // A custom configured LAN port, LAN still disabled, is refused.
    let lan_port = loop {
        let candidate = probe_free_port();
        if candidate != old_port
            && candidate != local_api::DEFAULT_LAN_PORT
            && candidate != crate::setup_local_api::TERMINAL_CHANNEL_PORT
        {
            break candidate;
        }
    };
    {
        let db = state.db.lock().await;
        persist_setting(
            &db,
            local_api::lan::SETTINGS_LAN_PORT,
            &lan_port.to_string(),
        )
        .unwrap();
    }
    let err = run_set_port(&state, image_dir.clone(), lan_port)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    let s = build_status(&state).await.unwrap();
    assert!(!s.running);
    assert_eq!(s.port, old_port, "refusal must not persist the LAN port");

    // The remedy the error names: move the LAN port elsewhere and
    // the same number becomes a legitimate loopback port.
    {
        let db = state.db.lock().await;
        persist_setting(
            &db,
            local_api::lan::SETTINGS_LAN_PORT,
            &local_api::DEFAULT_LAN_PORT.to_string(),
        )
        .unwrap();
    }
    let s = run_set_port(&state, image_dir.clone(), lan_port)
        .await
        .unwrap();
    assert!(!s.running);
    assert_eq!(s.port, lan_port);
}

#[tokio::test]
async fn enable_refuses_persisted_terminal_channel_port() {
    // A port persisted before the set-port collision refusal (or
    // restored from an older backup) must not bind at enable time:
    // 9180 is the terminal channel's port, bound unconditionally,
    // so binding it either fails with a bare address-in-use or
    // steals the channel's socket. The refusal names the remedy
    // and leaves the enabled intent off, so boot does not retry
    // the collision every launch.
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        persist_setting(
            &db,
            local_api::SETTINGS_PORT,
            &crate::setup_local_api::TERMINAL_CHANNEL_PORT.to_string(),
        )
        .unwrap();
    }
    let err = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    assert!(
        err.to_string().contains("9180") && err.to_string().contains("terminal"),
        "error must name the terminal channel collision: {err}"
    );
    let s = build_status(&state).await.unwrap();
    assert!(!s.running, "refusal must not bind the terminal port");
    assert!(!s.enabled, "refusal must not persist the enabled intent");
    assert_eq!(s.port, crate::setup_local_api::TERMINAL_CHANNEL_PORT);
}

#[tokio::test]
async fn enable_refuses_persisted_port_colliding_with_configured_lan_port() {
    // Same inherited-collision shape on the LAN pair: the persisted
    // loopback port equals the configured LAN port (LAN itself off).
    // Enabling must refuse naming the LAN surface instead of
    // binding a pair the LAN save would then refuse; moving the
    // LAN port away (the named remedy) frees the number again.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    assert_ne!(port, local_api::DEFAULT_LAN_PORT);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::lan::SETTINGS_LAN_PORT, &port.to_string()).unwrap();
    }
    let err = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    assert!(
        err.to_string().contains("LAN"),
        "error must name the LAN surface: {err}"
    );
    let s = build_status(&state).await.unwrap();
    assert!(!s.running && !s.enabled, "refusal changes nothing: {s:?}");

    {
        let db = state.db.lock().await;
        persist_setting(
            &db,
            local_api::lan::SETTINGS_LAN_PORT,
            &local_api::DEFAULT_LAN_PORT.to_string(),
        )
        .unwrap();
    }
    let s = run_set_enabled(&state, image_dir, true).await.unwrap();
    assert!(s.enabled && s.running);
    assert_eq!(s.port, port);
}

#[tokio::test]
async fn enable_while_running_refuses_diverged_persisted_terminal_port() {
    // Already running on a good port, but the persisted port has
    // diverged onto 9180 (inherited value, restored backup): an
    // idempotent enable must not report success while persisting
    // enabled=1 over a value the next boot will refuse -- that
    // strands the API off at boot after a success here. Refuse
    // like the stopped enable, leaving the running server and
    // the enabled intent untouched; setting the port back to the
    // serving port is the remedy, after which enable succeeds.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    assert_ne!(port, crate::setup_local_api::TERMINAL_CHANNEL_PORT);
    start_and_store(&state, image_dir.clone(), 0).await.unwrap();
    {
        let db = state.db.lock().await;
        persist_setting(
            &db,
            local_api::SETTINGS_PORT,
            &crate::setup_local_api::TERMINAL_CHANNEL_PORT.to_string(),
        )
        .unwrap();
    }
    let err = run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    assert!(
        err.to_string().contains("9180") && err.to_string().contains("terminal"),
        "error must name the terminal channel collision: {err}"
    );
    let s = build_status(&state).await.unwrap();
    assert!(s.running, "refusal must not stop the running server");
    assert!(!s.enabled, "refusal must not persist the enabled intent");
    assert_eq!(s.port, crate::setup_local_api::TERMINAL_CHANNEL_PORT);
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{port}/api/v1")),
        "server keeps serving the good port"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must keep answering"
    );

    // The remedy: align the persisted port to the serving port,
    // then the idempotent enable succeeds and persists intent.
    let s = run_set_port(&state, image_dir.clone(), port).await.unwrap();
    assert_eq!(s.port, port);
    let s = run_set_enabled(&state, image_dir, true).await.unwrap();
    assert!(s.enabled && s.running);
}

#[tokio::test]
async fn rotate_secret_swaps_key_and_keeps_server_up() {
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };

    let s = run_rotate_secret(&state, image_dir.clone())
        .await
        .unwrap()
        .status;
    assert!(
        s.running,
        "rotation must keep the server up on the same port"
    );
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));

    let new_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    assert_ne!(old_secret, new_secret);
    // A token minted with the old key no longer validates against the
    // rotated persisted secret (the running server now uses the new one).
    let stale = local_api::mint_token(&old_secret, "stale", Some(1)).unwrap();
    assert!(
        kasirmu_api::auth::validate_token_with_secret(&stale.token, Some(&new_secret))
            .await
            .is_err()
    );
    // `_scratch` drops here and removes the whole tree; the rotated server is still using it.
}

#[tokio::test]
async fn set_store_restarts_server_against_new_target() {
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    // Register a second store profile on the global DB.
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");

    let s = run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap();
    assert!(s.running, "store switch keeps the server up");
    assert_eq!(s.store_id, "store-b");
    // store-b's file exists and is the served DB.
    assert!(
        image_dir
            .parent()
            .unwrap()
            .join("store-store-b.sqlite")
            .exists()
    );

    // Unknown store rejected without touching the running server.
    let err = run_set_store(&state, image_dir.clone(), "ghost")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)));
    assert_eq!(build_status(&state).await.unwrap().store_id, "store-b");

    // Empty resets to primary.
    let s = run_set_store(&state, image_dir.clone(), "").await.unwrap();
    assert_eq!(s.store_id, "default");
    // `_scratch` drops here and removes the whole tree after the store switch completed.
}

#[tokio::test]
async fn set_store_to_serving_store_aligns_persisted_without_restart() {
    // Re-saving the store the server already serves must not stop and
    // restart a working API (drops in-flight clients, turns a
    // no-change save into a bind race), nor error via the target
    // preflight while the running server is fine. It still persists,
    // so a diverged persisted value is aligned back to the serving
    // store for the next boot. Keyed on the SERVING store, not the
    // persisted one (see the persisted-but-not-serving twin below).
    let (state, image_dir, port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");
    // Diverge the persisted selection from the serving store.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    // Make the serving store unopenable for a fresh connection: the
    // running server keeps its already-open handle, so a same-store
    // save must not need to reopen it.
    let store_file = image_dir.parent().unwrap().join("store-default.sqlite");
    std::fs::rename(&store_file, store_file.with_extension("sqlite.bak")).unwrap();
    std::fs::create_dir(&store_file).unwrap();
    // Any restart attempt on the serving port would consume this and
    // fail; a same-store save must never attempt one.
    arm_fail_next_start(port);

    // Empty = primary store, which is the serving store here.
    let s = run_set_store(&state, image_dir.clone(), "").await.unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "default");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        take_fail_next_start(port),
        "same-store save must not attempt a restart"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must keep answering"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some(String::default()),
        "persisted store must align to the serving store"
    );
}

#[tokio::test]
async fn set_store_to_persisted_but_not_serving_store_restarts_onto_it() {
    // The no-op is keyed on the SERVING store, not the persisted one:
    // when persisted and serving have diverged, setting the persisted
    // value is the recovery path that moves the server onto it.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }

    let s = run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-b");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        image_dir
            .parent()
            .unwrap()
            .join("store-store-b.sqlite")
            .exists(),
        "server must move onto the persisted store"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn build_status_reports_serving_store_while_persisted_diverges() {
    // Status store_id is documented as the store currently served, and
    // the UI binds it as the store selector value. Reporting the
    // persisted selection while the server still serves another store
    // both misreports what API clients hit and hides the recovery
    // path: the selector already shows the persisted store, so
    // re-selecting it (the restart-onto-it door) never fires.
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");
    // Diverge the persisted selection from the serving store (e.g. a
    // primary reassignment or an out-of-band settings write).
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }

    let s = build_status(&state).await.unwrap();
    assert!(s.running);
    assert_eq!(
        s.store_id, "default",
        "running status must report the serving store, not the persisted selection"
    );

    // Stopped, there is no serving store: status reports the persisted
    // selection the next enable/boot will serve.
    let s = run_set_enabled(&state, image_dir.clone(), false)
        .await
        .unwrap();
    assert!(!s.running);
    assert_eq!(s.store_id, "store-b");
}

#[tokio::test]
async fn set_store_while_stopped_still_persists_explicit_store() {
    // Stopped, there is no serving store to no-op against: an explicit
    // set must still persist for the next enable/boot.
    let (state, image_dir, _port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }

    let s = run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap();
    assert!(!s.running);
    assert_eq!(s.store_id, "store-b");
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some("store-b".to_string())
    );
}

/// Argument-trust residual: the served store is caller-supplied, so a
/// branch-scoped `settings:edit` holder must not point the local API at
/// a store outside their assignment branches — including via the empty
/// reset, whose target is the primary store. The session-store gate in
/// the command wrapper cannot answer for another store.
#[tokio::test]
async fn set_store_target_gate_refuses_store_outside_assignment_branches() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-branch-edit', 'BranchEdit', 'Branch settings editor', '[\"settings:edit\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-branch-edit', 'branch-edit', 'hash', 'Branch Edit', 'role-branch-edit', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        kasirmu_core::db::Store::new(&db)
            .set_assignment(
                "user-branch-edit",
                "role-branch-edit",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-pin".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    let session = kasirmu_core::session::SessionContext::new(
        "user-branch-edit".into(),
        "role-branch-edit".into(),
        "terminal-1".into(),
        "store-pin".into(),
        "instance-1".into(),
        "pos".into(),
        None,
        0,
    );

    // Control: the caller's own branch is a legitimate target.
    authorize_store_target(
        &state,
        &session,
        "store-pin",
        kasirmu_core::permissions::SETTINGS_EDIT,
        true,
    )
    .await
    .unwrap();
    // Another store is outside the assignment branches.
    assert!(matches!(
        authorize_store_target(
            &state,
            &session,
            "store-b",
            kasirmu_core::permissions::SETTINGS_EDIT,
            true
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    // Empty resets to the primary store ("default" here), which is also
    // outside this caller's branches — the reset is not a bypass.
    assert!(matches!(
        authorize_store_target(
            &state,
            &session,
            "",
            kasirmu_core::permissions::SETTINGS_EDIT,
            true
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn set_store_to_unopenable_store_keeps_running_server() {
    // A registered store whose database file cannot be opened (corrupt
    // file, wrong permissions, a directory in its place) must not kill
    // a working server: merchant scripts keep hitting the old store,
    // and the persisted setting must keep describing the server that
    // is actually up — otherwise boot auto-start retries the dead
    // store forever while the API stays down.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");

    // Make store-b's database unopenable before the switch.
    std::fs::create_dir(image_dir.parent().unwrap().join("store-store-b.sqlite")).unwrap();

    let err = run_set_store(&state, image_dir.clone(), "store-b").await;
    assert!(err.is_err(), "unopenable store must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "old server must stay up after failed store switch"
    );
    assert_eq!(s.store_id, "default", "persisted store must not move");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must answer on the old port"
    );
    let db = state.db.lock().await;
    assert_ne!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some("store-b".to_string()),
        "persisted setting must not point at the dead store"
    );
}

#[tokio::test]
async fn rotate_secret_with_unopenable_served_store_keeps_server_and_old_secret() {
    // Rotation persists the new secret BEFORE restarting today: if the
    // restart then fails (served store became unopenable since boot),
    // the working server is killed AND the credential silently changed
    // even though the command reported Err — old tokens/admin key dead,
    // API down. A failed rotation must leave both untouched.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };

    // Make the served store ("default") unopenable for a fresh
    // connection: move its file aside and put a directory in its place.
    // The running server keeps its already-open handle.
    let store_file = image_dir.parent().unwrap().join("store-default.sqlite");
    std::fs::rename(&store_file, store_file.with_extension("sqlite.bak")).unwrap();
    std::fs::create_dir(&store_file).unwrap();

    let err = run_rotate_secret(&state, image_dir.clone()).await;
    assert!(err.is_err(), "unopenable served store must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(s.running, "old server must stay up after failed rotation");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must answer on the old port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        local_api::load_or_create_secret(&db).unwrap(),
        old_secret,
        "failed rotation must not change the persisted secret"
    );
}

#[tokio::test]
async fn set_port_with_unopenable_served_store_keeps_server_and_old_port() {
    // Port change is the one running-server setter without a restart
    // preflight (rotate/store both validate before mutating): it
    // persists the new port, stops the working server, and only then
    // discovers the restart inputs no longer resolve — the rollback
    // restart hits the same failure, so a reported Err leaves the API
    // dead. A failed port change must leave server and setting
    // untouched, exactly as a failed rotation does.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let new_port = probe_free_port();
    assert_ne!(new_port, old_port);

    // Make the served store ("default") unopenable for a fresh
    // connection: move its file aside and put a directory in its place.
    // The running server keeps its already-open handle.
    let store_file = image_dir.parent().unwrap().join("store-default.sqlite");
    std::fs::rename(&store_file, store_file.with_extension("sqlite.bak")).unwrap();
    std::fs::create_dir(&store_file).unwrap();

    let err = run_set_port(&state, image_dir.clone(), new_port).await;
    assert!(err.is_err(), "unopenable served store must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "old server must stay up after failed port change"
    );
    assert_eq!(s.port, old_port, "persisted port must not move");
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{old_port}/api/v1"))
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must answer on the old port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(old_port.to_string())
    );
}

#[tokio::test]
async fn rotate_secret_restart_failure_restores_old_secret_and_server() {
    // Bind-race residue: preflight passes and the new secret persists,
    // then the restart bind fails (another process grabbed the port in
    // the stop-to-start window). Reporting Err while the credential
    // silently changed and the API is dead is the bug: a failed
    // rotation must restore the old secret AND restart the old server
    // on the same port.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };

    arm_fail_next_start(port);
    let err = run_rotate_secret(&state, image_dir.clone()).await;
    assert!(err.is_err(), "restart failure must surface as Err");

    {
        let db = state.db.lock().await;
        assert_eq!(
            local_api::load_or_create_secret(&db).unwrap(),
            old_secret,
            "failed rotation must restore the old secret"
        );
    }
    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "old server must be restarted after failed rotation"
    );
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "rolled-back server must answer on the old port"
    );
}

#[tokio::test]
async fn set_store_restart_failure_restores_previous_store_and_server() {
    // Bind-race residue: preflight proves the target store opens and
    // the new selection persists, then the restart bind fails (another
    // process grabbed the port in the stop-to-start window). Reporting
    // Err while the persisted setting points at the new store and the
    // API is dead is the bug: boot auto-start would retry the new
    // store while merchant scripts hit a dead port. A failed switch
    // must restore the previous persisted selection AND restart the
    // old server on the same port — in both directions (the rollback
    // target is the previous selection, not always the primary).
    let (state, image_dir, port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");

    arm_fail_next_start(port);
    let err = run_set_store(&state, image_dir.clone(), "store-b").await;
    assert!(err.is_err(), "restart failure must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "old server must be restarted after failed store switch"
    );
    assert_eq!(s.store_id, "default", "persisted store must roll back");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "rolled-back server must answer on the old port"
    );
    {
        let db = state.db.lock().await;
        assert_ne!(
            kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
            Some("store-b".to_string()),
            "persisted setting must not point at the unswitched store"
        );
    }

    // Reverse direction: from store-b, a failed reset to primary must
    // restore store-b, not the empty/primary selection.
    run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "store-b");
    arm_fail_next_start(port);
    let err = run_set_store(&state, image_dir.clone(), "").await;
    assert!(err.is_err(), "restart failure must surface as Err");
    let s = build_status(&state).await.unwrap();
    assert!(s.running, "store-b server must be restarted");
    assert_eq!(s.store_id, "store-b", "previous selection must restore");
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some("store-b".to_string())
    );
}

/// Fault injection: refuse every write of the enabled setting, so the
/// persist step of a toggle fails deterministically (disk-full shape)
/// without touching the running server or other settings.
async fn refuse_enabled_persist(state: &AppState) {
    let db = state.db.lock().await;
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse_enabled_insert BEFORE INSERT ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END; \
         CREATE TRIGGER refuse_enabled_update BEFORE UPDATE ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        key = local_api::SETTINGS_ENABLED
    ))
    .unwrap();
}

#[tokio::test]
async fn disable_persist_failure_keeps_server_running_and_enabled() {
    // Disabling stops the server BEFORE persisting enabled=0 today: if
    // the persist then fails, the command reports Err while the API is
    // dead and the setting still says enabled — boot auto-start
    // resurrects a server the operator just tried to turn off, and
    // status lies until then. A failed disable must leave the working
    // server and the persisted intent describing each other.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    refuse_enabled_persist(&state).await;

    let err = run_set_enabled(&state, image_dir.clone(), false).await;
    assert!(err.is_err(), "persist failure must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(s.running, "failed disable must not stop the server");
    assert!(s.enabled, "persisted intent must stay enabled");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must answer on its port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_ENABLED).unwrap(),
        Some("1".into())
    );
}

#[tokio::test]
async fn enable_persist_failure_stops_just_started_server() {
    // Twin direction: enabling binds first (so a port conflict never
    // persists on), then persists enabled=1. If that persist fails,
    // reporting Err while the just-started server keeps serving —
    // with the setting still off, so the next boot silently drops an
    // API that is up right now — is the same half-apply. A failed
    // enable must stop what it started.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    refuse_enabled_persist(&state).await;

    let err = run_set_enabled(&state, image_dir.clone(), true).await;
    assert!(err.is_err(), "persist failure must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(!s.running, "failed enable must stop the started server");
    assert!(!s.enabled, "persisted intent must stay disabled");
    assert!(s.base_url.is_none());
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_err(),
        "rolled-back server must not answer on its port"
    );
    let db = state.db.lock().await;
    assert_ne!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_ENABLED).unwrap(),
        Some("1".into()),
        "persisted setting must not claim enabled"
    );
}

/// Fault injection: refuse every write of the secret setting, so the
/// persist step of a rotation fails deterministically (disk-full
/// shape) without touching the running server or other settings.
async fn refuse_secret_persist(state: &AppState) {
    let db = state.db.lock().await;
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse_secret_insert BEFORE INSERT ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END; \
         CREATE TRIGGER refuse_secret_update BEFORE UPDATE ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        key = local_api::SETTINGS_SECRET
    ))
    .unwrap();
}

#[tokio::test]
async fn rotate_secret_persist_failure_keeps_server_and_old_secret() {
    // Persisting the new secret is the rotation's first mutation: if
    // that write fails, the command must report Err with BOTH the
    // persisted secret and the running server still on the old key.
    // Anything else silently changes the credential (old tokens/admin
    // key dead) or leaves minting and validation disagreeing about
    // which secret is current, while the operator believes the
    // rotation simply did not happen.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    refuse_secret_persist(&state).await;

    let err = run_rotate_secret(&state, image_dir.clone()).await;
    assert!(err.is_err(), "persist failure must surface as Err");

    let s = build_status(&state).await.unwrap();
    assert!(s.running, "failed rotation must not stop the server");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "untouched server must answer on its port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        local_api::load_or_create_secret(&db).unwrap(),
        old_secret,
        "failed rotation must not change the persisted secret"
    );
}

/// Fault injection: allow the first write of `key` (the mutation
/// itself) and refuse every later one (the rollback restore), so a
/// restart failure can be paired with a restore failure
/// deterministically. The settings row must already exist (callers
/// seed it where needed), so each upsert fires the UPDATE trigger
/// exactly once.
async fn refuse_second_setting_persist(state: &AppState, key: &str) {
    let db = state.db.lock().await;
    db.execute_batch(&format!(
        "CREATE TABLE setting_write_count (n INTEGER NOT NULL); \
         INSERT INTO setting_write_count VALUES (0); \
         CREATE TRIGGER refuse_second_setting_update BEFORE UPDATE ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN \
           UPDATE setting_write_count SET n = n + 1; \
           SELECT RAISE(ABORT, 'refused') \
             WHERE (SELECT n FROM setting_write_count) >= 2; \
         END;"
    ))
    .unwrap();
}

#[tokio::test]
async fn rotate_secret_rollback_restore_failure_restarts_with_persisted_secret() {
    // Double fault: the new secret persists, the restart bind fails,
    // and restoring the old secret fails too. The persisted credential
    // has already moved, so leaving the server down preserves nothing
    // — boot auto-start would serve the new secret anyway — it only
    // kills a working API. The rollback must still restart the server
    // (serving the persisted secret, so persisted and running state
    // describe each other) while reporting the failure.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    refuse_second_setting_persist(&state, local_api::SETTINGS_SECRET).await;
    arm_fail_next_start(port);

    let err = run_rotate_secret(&state, image_dir.clone())
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback"),
        "restore failure must be reported, got: {err}"
    );

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "server must restart with the persisted secret after a failed restore"
    );
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "restarted server must answer on its port"
    );
    let db = state.db.lock().await;
    assert_ne!(
        local_api::load_or_create_secret(&db).unwrap(),
        old_secret,
        "the refused restore leaves the rotated secret persisted"
    );
}

#[tokio::test]
async fn set_port_rollback_restore_failure_restarts_on_old_port() {
    // Double fault, port direction: the new port persists, the restart
    // bind on it fails, and restoring the previous port fails too. The
    // persisted port has already moved, so leaving the server down
    // preserves nothing — boot auto-start would bind the new port
    // anyway — it only kills a working API. The rollback must still
    // restart the server on the old (known-bindable) port while
    // reporting the failure, exactly as the secret rotation does.
    let (state, image_dir, old_port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let new_port = probe_free_port();
    assert_ne!(new_port, old_port);
    refuse_second_setting_persist(&state, local_api::SETTINGS_PORT).await;
    arm_fail_next_start(new_port);

    let err = run_set_port(&state, image_dir.clone(), new_port)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback"),
        "restore failure must be reported, got: {err}"
    );

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "server must restart on the old port after a failed restore"
    );
    assert_eq!(
        s.base_url,
        Some(format!("http://127.0.0.1:{old_port}/api/v1"))
    );
    assert_eq!(
        s.port, new_port,
        "the refused restore leaves the new port persisted"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{old_port}/api/v1/health"))
            .await
            .is_ok(),
        "restarted server must answer on the old port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_PORT).unwrap(),
        Some(new_port.to_string())
    );
}

#[tokio::test]
async fn set_store_rollback_restore_failure_restarts_with_persisted_store() {
    // Double fault, store direction: the new selection persists, the
    // restart bind fails, and restoring the previous selection fails
    // too. The persisted selection has already moved, so leaving the
    // server down preserves nothing — boot auto-start would serve the
    // new store anyway — it only kills a working API. The rollback
    // must still restart the server (serving the persisted store, so
    // persisted and running state describe each other) while
    // reporting the failure, exactly as the secret rotation does.
    let (state, image_dir, port, _scratch) = lifecycle_state();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
        // Seed the selection row (empty = primary) so the mutation and
        // the restore are both UPDATEs the fault injection can count.
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    assert_eq!(build_status(&state).await.unwrap().store_id, "default");
    refuse_second_setting_persist(&state, local_api::SETTINGS_STORE).await;
    arm_fail_next_start(port);

    let err = run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback"),
        "restore failure must be reported, got: {err}"
    );

    let s = build_status(&state).await.unwrap();
    assert!(
        s.running,
        "server must restart with the persisted store after a failed restore"
    );
    assert_eq!(s.store_id, "store-b");
    assert_eq!(s.base_url, Some(format!("http://127.0.0.1:{port}/api/v1")));
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "restarted server must answer on its port"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some("store-b".to_string()),
        "the refused restore leaves the new selection persisted"
    );
}

// ── Command doors reachable without an AppHandle ───────────────────
//
// status and mint_token take only the state, so they are driven here
// through a real mock app. The four mutating wrappers take a concrete
// tauri::AppHandle for image_dir_for, so AppHandle<MockRuntime> cannot
// call them; their session/permission gates live in the *_door helpers
// (image dir resolved lazily after auth) and are driven directly below.

async fn local_api_app() -> tauri::App<tauri::test::MockRuntime> {
    let state = crate::state::AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-local-api', 'Local API', 'Settings grant', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('role-reader', 'Reader', 'Read only', '[\"settings:read\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
             INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-local-api', 'localapi', 'hash', 'Local API', 'role-local-api', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-reader', 'reader', 'hash', 'Reader', 'role-reader', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut guard = state.session_store.write().unwrap();
    for (token, user, role) in [
        ("local-api-token", "user-local-api", "role-local-api"),
        ("reader-token", "user-reader", "role-reader"),
    ] {
        guard.insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "term-1".into(),
                "store-1".into(),
                "inst-1".into(),
                "admin".into(),
                None,
                0,
            ),
        );
    }
    drop(guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[tokio::test]
async fn status_wrapper_projects_the_persisted_intent() {
    let app = local_api_app().await;

    let s = local_api_status_scoped("local-api-token".into(), app.state())
        .await
        .unwrap();
    assert!(!s.enabled);
    assert!(!s.running);
    assert_eq!(s.port, local_api::DEFAULT_PORT);

    {
        let state = app.state::<crate::state::AppState>();
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "1").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4020").unwrap();
    }
    let s = local_api_status_scoped("local-api-token".into(), app.state())
        .await
        .unwrap();
    assert!(s.enabled);
    assert_eq!(s.port, 4020);
}

#[tokio::test]
async fn status_and_mint_wrappers_enforce_their_own_permission() {
    let app = local_api_app().await;
    // status is a READ door (settings:read), so the reader is allowed it -
    // only minting demands settings:edit.
    let allowed = local_api_status_scoped("reader-token".into(), app.state())
        .await
        .unwrap();
    assert!(!allowed.running);

    let ghost = local_api_status_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

#[tokio::test]
async fn mint_wrapper_issues_a_token_bound_to_the_persisted_secret() {
    let app = local_api_app().await;
    let minted = local_api_mint_token_scoped(
        "local-api-token".into(),
        "kds-tablet".into(),
        Some(2),
        None,
        None,
        app.state(),
    )
    .await
    .unwrap();
    assert!(!minted.token.is_empty());
    assert!(!minted.expires_at.is_empty());
    assert!(!minted.token_id.is_empty());

    // A second mint reuses the SAME persisted secret: different jti, same key.
    let again = local_api_mint_token_scoped(
        "local-api-token".into(),
        "kds-tablet".into(),
        None,
        None,
        None,
        app.state(),
    )
    .await
    .unwrap();
    assert_ne!(again.token_id, minted.token_id);

    // A blank label is legal (defaults to "local-script"); a reader is not.
    let _ = local_api_mint_token_scoped(
        "local-api-token".into(),
        "  ".into(),
        None,
        None,
        None,
        app.state(),
    )
    .await
    .unwrap();
    let refused = local_api_mint_token_scoped(
        "reader-token".into(),
        "x".into(),
        None,
        None,
        None,
        app.state(),
    )
    .await;
    assert!(refused.is_err(), "settings:read is not enough to mint");
}

/// ADR-87 D9 Stage A at the IPC door: no scope choice defaults to
/// the dashboard preset, a named preset carries its list, legacy
/// needs the explicit full-access opt-in, and conflict/unknown
/// choices are `Invalid` — never a silently widened token.
#[tokio::test]
async fn mint_wrapper_scope_choices_follow_stage_a() {
    let app = local_api_app().await;
    let secret = {
        let state = app.state::<crate::state::AppState>();
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    let permissions_of = |token: String| {
        let secret = secret.clone();
        async move {
            kasirmu_api::auth::validate_token_with_secret(&token, Some(&secret))
                .await
                .unwrap()
                .permissions
        }
    };

    let default = local_api_mint_token_scoped(
        "local-api-token".into(),
        "default".into(),
        None,
        None,
        None,
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        permissions_of(default.token).await,
        Some(
            kasirmu_api::read_tiers::DASHBOARD_PRESET
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>()
        ),
        "scopeless IPC mint defaults to dashboard, not legacy"
    );

    let accounting = local_api_mint_token_scoped(
        "local-api-token".into(),
        "books".into(),
        None,
        Some("accounting".into()),
        None,
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        permissions_of(accounting.token).await,
        Some(vec![
            "sales:view".to_string(),
            "inventory:view".to_string(),
            "reports:view".to_string(),
        ])
    );

    let legacy = local_api_mint_token_scoped(
        "local-api-token".into(),
        "legacy".into(),
        None,
        None,
        Some(true),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(permissions_of(legacy.token).await, None);

    for (preset, full_access) in [
        (Some("dashboard".to_string()), Some(true)),
        (Some("superuser".to_string()), None),
    ] {
        let refused = local_api_mint_token_scoped(
            "local-api-token".into(),
            "x".into(),
            None,
            preset,
            full_access,
            app.state(),
        )
        .await;
        assert!(
            matches!(refused, Err(AppError::Invalid(_))),
            "conflict/unknown scope must be Invalid: {refused:?}"
        );
    }
}

/// The mint door issues a credential for whichever store the API
/// serves, so the session-store gate cannot answer for it: a
/// branch-scoped `settings:edit` holder assigned to store-1 must not
/// mint a token (full-access included) while the API serves store-b,
/// exactly as the set-store and named-key doors refuse that target.
/// Their own branch, and an unrestricted editor, still mint.
#[tokio::test]
async fn mint_wrapper_refuses_served_store_outside_assignment_branches() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    let refused = local_api_mint_token_scoped(
        "branch-token".into(),
        "foreign".into(),
        None,
        None,
        Some(true),
        app.state(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "branch editor must not mint for a served store outside their branches: {refused:?}"
    );
    // An unrestricted editor mints for the same served store.
    local_api_mint_token_scoped(
        "local-api-token".into(),
        "owner".into(),
        None,
        None,
        Some(true),
        app.state(),
    )
    .await
    .unwrap();
    // The branch editor mints once the API serves their own branch.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    local_api_mint_token_scoped(
        "branch-token".into(),
        "own".into(),
        None,
        None,
        Some(true),
        app.state(),
    )
    .await
    .unwrap();
}

/// The lifecycle doors act on whichever store the API serves (or will
/// serve on enable/boot): enabling exposes it, disabling/port-change
/// restart it, and rotation revokes its tokens and named keys. A
/// branch-scoped `settings:edit` holder assigned to store-1 must not
/// drive any of them while the API serves store-b — the mint door's
/// served-store rule. Their own branch, and an unrestricted editor,
/// still can; a refusal mutates nothing and never resolves the
/// image dir.
#[tokio::test]
async fn lifecycle_doors_refuse_served_store_outside_assignment_branches() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4010").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    let before = door_snapshot(&state).await;
    let no_dir =
        || -> Result<PathBuf, AppError> { panic!("image dir resolved before auth succeeded") };
    for result in [
        set_enabled_door(&state, "branch-token", true, no_dir).await,
        set_enabled_door(&state, "branch-token", false, no_dir).await,
        set_port_door(&state, "branch-token", 4021, no_dir).await,
        rotate_secret_door(&state, "branch-token", no_dir)
            .await
            .map(|r| r.status),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "branch editor must not drive lifecycle for a foreign served store: {result:?}"
        );
    }
    assert_eq!(
        door_snapshot(&state).await,
        before,
        "a refused lifecycle door must not mutate settings or the secret"
    );

    // An unrestricted editor drives the same served store.
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    set_port_door(&state, "local-api-token", 4021, dir)
        .await
        .unwrap();

    // The branch editor drives lifecycle once the API serves their
    // own branch: port persist, disable persist, secret rotation.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let secret_before = door_snapshot(&state).await.3;
    set_port_door(&state, "branch-token", 4022, dir)
        .await
        .unwrap();
    set_enabled_door(&state, "branch-token", false, dir)
        .await
        .unwrap();
    rotate_secret_door(&state, "branch-token", dir)
        .await
        .unwrap();
    assert_ne!(
        door_snapshot(&state).await.3,
        secret_before,
        "own-branch rotation must actually rotate"
    );
}

/// A loopback lifecycle door that waits on the op lock must be
/// branch-gated against the store served when it ACTS, not the
/// store served when it was called (the LAN twin fixed for
/// `update_config_door`): a store switch landing while the door
/// waits must not let a branch-scoped editor change the port,
/// toggle, or rotate the secret of the API now serving a branch
/// outside their assignment. Status and mint take the same lock:
/// status names the served store and mint credentials it, so a
/// switch landing between gate and act must not leak or credential
/// the foreign branch either.
#[tokio::test]
async fn loopback_doors_regate_against_served_store_after_op_lock_wait() {
    use std::task::{Context, Poll};

    fn assert_pending<F: std::future::Future>(door: &mut std::pin::Pin<Box<F>>) {
        let waker = std::task::Waker::noop();
        assert!(
            matches!(
                door.as_mut().poll(&mut Context::from_waker(waker)),
                Poll::Pending
            ),
            "door did not wait on the op lock"
        );
    }

    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4010").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let before = door_snapshot(&state).await;
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };

    // Port change gated on store-1, switched to store-b mid-wait.
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(set_port_door(&state, "branch-token", 4021, dir));
    assert_pending(&mut door);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    drop(op); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "port change gated against the pre-switch store landed on store-b: {result:?}"
    );

    // Toggle, same shape.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(set_enabled_door(&state, "branch-token", false, dir));
    assert_pending(&mut door);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    drop(op); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "toggle gated against the pre-switch store landed on store-b: {result:?}"
    );

    // Secret rotation, same shape: the secret must not rotate.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(rotate_secret_door(&state, "branch-token", dir));
    assert_pending(&mut door);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    drop(op); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "rotation gated against the pre-switch store landed on store-b: {result:?}"
    );

    // Status read, same shape.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(local_api_status_scoped("branch-token".into(), app.state()));
    assert_pending(&mut door);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    drop(op); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "status gated against the pre-switch store read store-b: {result:?}"
    );

    // Token mint, same shape.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(local_api_mint_token_scoped(
        "branch-token".into(),
        "foreign".into(),
        None,
        None,
        Some(true),
        app.state(),
    ));
    assert_pending(&mut door);
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    drop(op); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "mint gated against the pre-switch store credentialed store-b: {result:?}"
    );

    // Nothing mutated across the refused doors (store selection is
    // the switch itself, excluded from the comparison).
    let after = door_snapshot(&state).await;
    assert_eq!(
        (after.0, after.1, after.3),
        (before.0, before.1, before.3),
        "a refused door mutated enabled/port/secret"
    );
}

/// The empty reset is gated on the primary it resolves to at gate
/// time, but the switch re-resolves the primary when it acts: a
/// primary reassignment landing between the two (the locations
/// door takes no lifecycle op lock) must not let a branch-scoped
/// editor point the API at the foreign branch that became primary
/// after their gate judged their own. The image-dir closure runs
/// in exactly that gate-to-act gap, so it flips the primary there.
#[tokio::test]
async fn set_store_empty_reset_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    // Control: primary is store-1, the branch editor's own branch,
    // so the empty reset is legitimate and persists the reset.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let s = set_store_door(&state, "branch-token", "", dir)
        .await
        .unwrap();
    assert_eq!(s.store_id, "store-1");
    assert_eq!(door_snapshot(&state).await.2.as_deref(), Some(""));

    // Same reset, but the primary moves to store-b after the gate
    // judged store-1: the switch must refuse whole, leaving the
    // persisted selection naming the editor's own branch.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(PathBuf::new())
    };
    let result = set_store_door(&state, "branch-token", "", flip_primary).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "empty reset gated on store-1 switched the API to the new primary store-b: {result:?}"
    );
    assert_eq!(
        door_snapshot(&state).await.2.as_deref(),
        Some("store-1"),
        "a refused reset must not persist the primary-following selection"
    );
}

/// A stopped enable is gated on the store it will serve (the
/// primary, when no selection is persisted), but the start
/// re-resolves that store when it acts: a primary reassignment
/// landing between gate and start (the locations door takes no
/// lifecycle op lock) must not let a branch-scoped editor expose
/// the foreign branch that became primary after their gate judged
/// their own — the set_store empty-reset twin. The image-dir
/// closure runs in exactly that gate-to-act gap, so it flips the
/// primary there.
#[tokio::test]
async fn stopped_enable_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe); // skipcq: RS-E1021 -- no Drop impl, but dropping closes the probe socket and frees the port
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    // Control: primary is store-1, the branch editor's own branch,
    // so enabling the stopped API is legitimate and serves store-1.
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let s = set_enabled_door(&state, "branch-token", true, dir)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-1");
    set_enabled_door(&state, "branch-token", false, dir)
        .await
        .unwrap();

    // Same enable, but the primary moves to store-b after the gate
    // judged store-1: the start must refuse whole, leaving the API
    // stopped and the enabled intent off.
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(PathBuf::new())
    };
    let result = set_enabled_door(&state, "branch-token", true, flip_primary).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "stopped enable gated on store-1 exposed the new primary store-b: {result:?}"
    );
    assert!(
        state.local_api.lock().await.is_none(),
        "a refused enable must not leave a server running"
    );
    assert_eq!(
        door_snapshot(&state).await.0.as_deref(),
        Some("0"),
        "a refused enable must not persist the enabled intent"
    );
}

/// Secret rotation is gated on the served store, but the act
/// re-resolves that store when it restarts the listeners: a primary
/// reassignment landing between gate and act (the locations door
/// takes no lifecycle op lock) must not let a branch-scoped editor
/// rotate the credential of — and restart the API onto — the
/// foreign branch that became primary after their gate judged
/// their own, revoking its named keys along the way. The image-dir
/// closure runs in exactly that gate-to-act gap, so it flips the
/// primary there (the stopped-enable / LAN-rotation twin).
#[tokio::test]
async fn rotate_secret_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    // Control: primary is store-1, the branch editor's own branch,
    // so rotating the stopped API's secret is legitimate.
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let secret_before = door_snapshot(&state).await.3;
    rotate_secret_door(&state, "branch-token", dir)
        .await
        .unwrap();
    let secret_after_control = door_snapshot(&state).await.3;
    assert_ne!(
        secret_after_control, secret_before,
        "own-branch rotation must actually rotate"
    );

    // Same rotation, but the primary moves to store-b after the
    // gate judged store-1: the rotation must refuse whole, leaving
    // the secret (and every named key it protects) untouched.
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(PathBuf::new())
    };
    let result = rotate_secret_door(&state, "branch-token", flip_primary).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "rotation gated on store-1 rotated the new primary store-b credential: {result:?}"
    );
    assert_eq!(
        door_snapshot(&state).await.3,
        secret_after_control,
        "a refused rotation must not change the secret"
    );
}

/// Minting is gated on the served store, but the token carries no
/// store binding: it credentials whichever store the API serves
/// when presented, including after a restart onto a reassigned
/// primary. A primary reassignment landing between gate and mint
/// (the locations door takes no lifecycle op lock, so the op lock
/// the mint door holds cannot stop it) must not let a
/// branch-scoped editor walk away with a full-access token gated
/// on their own branch that now credentials the foreign branch —
/// the rotate-secret twin. The mint door has no image-dir closure
/// to flip the primary in the gate-to-act gap, so the flip lands
/// before the act helper runs, carrying the gate's store-1 verdict
/// exactly as the door would pass it.
#[tokio::test]
async fn mint_token_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    // Control: primary is store-1, the branch editor's own branch,
    // so a mint gated on store-1 is legitimate.
    let minted = run_mint_token_locked(&state, "own", Some(1), None, Some("store-1"))
        .await
        .unwrap();
    assert!(!minted.token.is_empty());
    let secret_after_control = door_snapshot(&state).await.3;

    // Same mint, but the primary moved to store-b after the gate
    // judged store-1: issuance must refuse whole.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let result = run_mint_token_locked(&state, "foreign", Some(1), None, Some("store-1")).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "mint gated on store-1 issued a token credentialing the new primary store-b: {result:?}"
    );
    assert_eq!(
        door_snapshot(&state).await.3,
        secret_after_control,
        "a refused mint must not touch the secret"
    );
    // A mint whose gate judged the store now served still issues:
    // the refusal is the moved primary, not a broken mint.
    run_mint_token_locked(&state, "current", Some(1), None, Some("store-b"))
        .await
        .unwrap();
}

/// Status is gated on the served store, but the snapshot
/// re-resolves that store when it reads: while stopped with no
/// persisted selection, `build_status` falls back to the primary,
/// so a primary reassignment landing between gate and read (the
/// locations door takes no lifecycle op lock, so the op lock the
/// status door holds cannot stop it) must not let a branch-scoped
/// reader gated on their own branch learn the foreign branch now
/// served, its port, or its base URL — the mint twin. The status
/// door has no image-dir closure to flip the primary in the
/// gate-to-read gap, so the flip lands before the read helper
/// runs, carrying the gate's store-1 verdict exactly as the door
/// would pass it. A running server still reports the store it
/// actually serves even after the primary moves: that store is
/// the one the gate judged, so the read stays legitimate.
#[tokio::test]
async fn status_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe); // skipcq: RS-E1021 -- no Drop impl, but dropping closes the probe socket and frees the port
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    // Control: primary is store-1, the branch reader's own branch,
    // so a status read gated on store-1 is legitimate.
    let s = run_status_locked(&state, Some("store-1")).await.unwrap();
    assert!(!s.running);
    assert_eq!(s.store_id, "store-1");
    assert_eq!(s.port, port);

    // Same read, but the primary moved to store-b after the gate
    // judged store-1: the snapshot must refuse whole rather than
    // naming the foreign branch.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let result = run_status_locked(&state, Some("store-1")).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "status gated on store-1 read the new primary store-b: {result:?}"
    );
    // A read whose gate judged the store now served still reads:
    // the refusal is the moved primary, not a broken status.
    let s = run_status_locked(&state, Some("store-b")).await.unwrap();
    assert_eq!(s.store_id, "store-b");

    // Running diverged: restore store-1 as primary, start serving
    // it, then move the primary again. The handle still serves
    // store-1 — the store the gate judges — so its status (with
    // base URL) stays readable by the store-1 branch reader.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-1';",
        )
        .unwrap();
    }
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let s = set_enabled_door(&state, "branch-token", true, dir)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-1");
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let s = run_status_locked(&state, Some("store-1")).await.unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-1");
    assert!(s.base_url.is_some());
    stop_running(&state).await;
}

/// A running port change restarts the server, and the restart
/// re-resolves the served store: a primary reassignment landing
/// between gate and act (the locations door takes no lifecycle op
/// lock) must not let a branch-scoped editor restart the API onto
/// the foreign branch that became primary after their gate judged
/// their own — the rotate-secret twin. The image-dir closure runs
/// in exactly that gate-to-act gap, so it flips the primary there.
#[tokio::test]
async fn set_port_refuses_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let free_port = || {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    let (port, control_port, moved_port) = (free_port(), free_port(), free_port());
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let s = set_enabled_door(&state, "branch-token", true, dir)
        .await
        .unwrap();
    assert_eq!(s.store_id, "store-1");

    // Control: primary is store-1, the branch editor's own branch,
    // so moving the running server's port is legitimate.
    let s = set_port_door(&state, "branch-token", control_port, dir)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-1");
    assert_eq!(s.port, control_port);

    // Same port change, but the primary moves to store-b after the
    // gate judged store-1: the restart must refuse whole, leaving
    // the old server serving store-1 on the control port and the
    // persisted port untouched.
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(PathBuf::new())
    };
    let result = set_port_door(&state, "branch-token", moved_port, flip_primary).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "port change gated on store-1 restarted the API onto the new primary store-b: {result:?}"
    );
    let s = build_status(&state).await.unwrap();
    assert!(s.running, "a refused port change must keep the server up");
    assert_eq!(s.store_id, "store-1");
    assert_eq!(
        s.port, control_port,
        "a refused port change must not persist the new port"
    );
    set_enabled_door(&state, "branch-token", false, dir)
        .await
        .unwrap();
}

/// The stopped lifecycle doors act on the store the API will serve
/// on enable/boot (the primary, when no selection is persisted),
/// but only the exposing transitions re-judged it: a stopped port
/// change and a disable persisted device intent and returned a
/// status naming whichever branch was primary when they finished.
/// A primary reassignment landing between gate and act (the
/// locations door takes no lifecycle op lock) must refuse whole,
/// before the intent persists — the rotate-secret twin. The
/// image-dir closure runs in exactly that gate-to-act gap, so it
/// flips the primary there.
#[tokio::test]
async fn stopped_port_and_disable_refuse_when_primary_moves_after_gate() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4010").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let flip_primary = |state: &AppState| {
        let db = state.db.clone();
        move || -> Result<PathBuf, AppError> {
            std::thread::spawn(move || {
                let conn = db.blocking_lock();
                conn.execute_batch(
                    "UPDATE locations SET is_primary = 0;
                     UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
                )
                .unwrap();
            })
            .join()
            .unwrap();
            Ok(PathBuf::new())
        }
    };

    // Control: primary is store-1, the branch editor's own branch,
    // so a stopped port change is legitimate.
    let s = set_port_door(&state, "branch-token", 4021, dir)
        .await
        .unwrap();
    assert_eq!(s.store_id, "store-1");
    assert_eq!(s.port, 4021);

    // Same port change, but the primary moves to store-b after the
    // gate judged store-1: refuse whole, persisted port untouched.
    let result = set_port_door(&state, "branch-token", 4022, flip_primary(&state)).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "stopped port change gated on store-1 persisted for the new primary store-b: {result:?}"
    );
    assert_eq!(
        door_snapshot(&state).await.1.as_deref(),
        Some("4021"),
        "a refused port change must not persist the new port"
    );

    // Restore store-1 as primary with the enabled intent on (server
    // stopped): disabling is legitimate on the editor's own branch.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-1';",
        )
        .unwrap();
        persist_setting(&db, local_api::SETTINGS_ENABLED, "1").unwrap();
    }
    let s = set_enabled_door(&state, "branch-token", false, dir)
        .await
        .unwrap();
    assert!(!s.enabled);
    assert_eq!(s.store_id, "store-1");

    // Same disable, but the primary moves after the gate: refuse
    // whole, leaving the enabled intent describing the new primary
    // exactly as its own branch left it.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "1").unwrap();
    }
    let result = set_enabled_door(&state, "branch-token", false, flip_primary(&state)).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "disable gated on store-1 turned off the new primary store-b: {result:?}"
    );
    assert_eq!(
        door_snapshot(&state).await.0.as_deref(),
        Some("1"),
        "a refused disable must not persist the enabled intent"
    );
}

/// Disabling a running server whose primary moved after it started
/// is legitimate — the gate judges the store actually served — but
/// the returned snapshot re-resolves the served store after the
/// stop, when the stopped fallback names the moved primary. The
/// mutation stands, so the door must neither refuse after the fact
/// (that would lie about the state it just created) nor name the
/// foreign branch: the returned status is bound to the store the
/// door acted on.
#[tokio::test]
async fn disable_running_server_returns_status_bound_to_served_store() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe); // skipcq: RS-E1021 -- no Drop impl, but dropping closes the probe socket and frees the port
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    let dir = || -> Result<PathBuf, AppError> { Ok(PathBuf::new()) };
    let s = set_enabled_door(&state, "branch-token", true, dir)
        .await
        .unwrap();
    assert!(s.running);
    assert_eq!(s.store_id, "store-1");

    // The primary moves while store-1 is served; the branch editor
    // may still stop their own branch's server.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let s = set_enabled_door(&state, "branch-token", false, dir)
        .await
        .unwrap();
    assert!(!s.enabled);
    assert!(!s.running);
    assert!(s.base_url.is_none());
    assert_eq!(
        s.store_id, "store-1",
        "the returned status must stay bound to the served store the gate judged"
    );
    // The flip really landed: an unbound snapshot now names the new
    // primary as the next-serve store, which is exactly what the
    // bound return must not leak to the store-1 branch editor.
    assert_eq!(build_status(&state).await.unwrap().store_id, "store-b");
}

/// Status names the served store and its loopback port/base URL, so
/// it is a read of THAT store, not just the session store: a
/// branch-scoped `settings:read` holder assigned to store-1 must not
/// learn which foreign branch the API serves (or where) while it
/// serves store-b — the list-keys door's served-store rule. Their
/// own branch, and an unrestricted reader, still read status.
#[tokio::test]
async fn status_wrapper_refuses_served_store_outside_assignment_branches() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "1").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4020").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "store-b").unwrap();
    }
    let refused = local_api_status_scoped("branch-token".into(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "branch reader must not read status for a foreign served store: {refused:?}"
    );
    // An unrestricted reader still reads the same served store.
    let s = local_api_status_scoped("reader-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(s.store_id, "store-b");
    assert_eq!(s.port, 4020);
    // The branch reader reads status once the API serves their branch.
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let s = local_api_status_scoped("branch-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(s.store_id, "store-1");
}

/// A padded primary id is a stored (resolved) served store, not a
/// caller-supplied target: downstream serves/opens it verbatim
/// (`resolve_store_id` returns the primary row as-is, unlike a
/// configured selection it trims), so authorizing its trimmed form
/// would let a store-1 branch holder mint/read status for a
/// different store database than their branch — the LAN gate
/// already authorizes the served store verbatim. A padded served
/// store names no branch; an unrestricted reader still reads it.
#[tokio::test]
async fn served_padded_primary_names_no_branch() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES (' store-1 ', 'Padded', '', '', 'USD', 'UTC', 1, 'x', 'x');",
        )
        .unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "").unwrap();
    }
    let refused = local_api_status_scoped("branch-token".into(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "branch reader must not read status for a padded served store: {refused:?}"
    );
    let refused = local_api_mint_token_scoped(
        "branch-token".into(),
        "padded".into(),
        None,
        None,
        Some(true),
        app.state(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "branch editor must not mint for a padded served store: {refused:?}"
    );
    let s = local_api_status_scoped("reader-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(s.store_id, " store-1 ");
}

// ── Mutating doors: session/permission gates ───────────────────────

/// Persisted local-API intent + secret, for no-mutation assertions.
async fn door_snapshot(
    state: &AppState,
) -> (Option<String>, Option<String>, Option<String>, String) {
    let db = state.db.lock().await;
    let get = |key: &str| kasirmu_core::Settings::get(&db, key).unwrap();
    (
        get(local_api::SETTINGS_ENABLED),
        get(local_api::SETTINGS_PORT),
        get(local_api::SETTINGS_STORE),
        local_api::load_or_create_secret(&db).unwrap(),
    )
}

#[tokio::test]
async fn mutating_doors_refuse_reader_and_ghost_without_mutating() {
    let app = local_api_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        persist_setting(&db, local_api::SETTINGS_ENABLED, "0").unwrap();
        persist_setting(&db, local_api::SETTINGS_PORT, "4010").unwrap();
        persist_setting(&db, local_api::SETTINGS_STORE, "store-1").unwrap();
    }
    let before = door_snapshot(&state).await;
    // A refused caller must never reach image-dir resolution.
    let no_dir =
        || -> Result<PathBuf, AppError> { panic!("image dir resolved before auth succeeded") };

    // settings:read is not settings:edit, on every mutating door. The
    // unknown store / invalid port probes also pin no-oracle ordering:
    // permission refusal precedes argument validation, so a reader
    // cannot probe store existence or port rules through these doors.
    for result in [
        set_enabled_door(&state, "reader-token", true, no_dir).await,
        set_port_door(&state, "reader-token", 80, no_dir).await,
        set_store_door(&state, "reader-token", "ghost-store", no_dir).await,
        rotate_secret_door(&state, "reader-token", no_dir)
            .await
            .map(|r| r.status),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
    for result in [
        set_enabled_door(&state, "ghost", true, no_dir).await,
        set_port_door(&state, "ghost", 4021, no_dir).await,
        set_store_door(&state, "ghost", "", no_dir).await,
        rotate_secret_door(&state, "ghost", no_dir)
            .await
            .map(|r| r.status),
    ] {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{result:?}"
        );
    }

    assert_eq!(
        door_snapshot(&state).await,
        before,
        "refusals must not mutate"
    );
    assert!(state.local_api.lock().await.is_none(), "no server started");
}

#[tokio::test]
async fn mutating_doors_drive_stopped_mutations_for_editor() {
    let app = local_api_app().await;
    let state = app.state::<crate::state::AppState>();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-door");
    let dir = scratch.path().join("images");
    let secret_before = door_snapshot(&state).await.3;

    let s = set_port_door(&state, "local-api-token", 4021, || Ok(dir.clone()))
        .await
        .unwrap();
    assert_eq!(s.port, 4021);
    assert!(!s.running);

    // Unknown store is an argument refusal for an authorised caller,
    // and the persisted selection is left alone.
    let err = set_store_door(&state, "local-api-token", "ghost-store", || Ok(dir.clone()))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "{err:?}");
    assert_eq!(door_snapshot(&state).await.2, None);

    // Stopped rotation swaps the secret (leaked-secret recovery path).
    rotate_secret_door(&state, "local-api-token", || Ok(dir.clone()))
        .await
        .unwrap();
    assert_ne!(door_snapshot(&state).await.3, secret_before);

    let s = set_enabled_door(&state, "local-api-token", false, || Ok(dir.clone()))
        .await
        .unwrap();
    assert!(!s.enabled);
    assert!(!s.running);
}

#[tokio::test]
async fn mutating_doors_refuse_deactivated_holder() {
    let app = local_api_app().await;
    let state = app.state::<crate::state::AppState>();
    let before = door_snapshot(&state).await;
    {
        let db = state.db.lock().await;
        db.execute(
            "UPDATE users SET is_active = 0 WHERE id = 'user-local-api'",
            [],
        )
        .unwrap();
    }
    // The session token still resolves; holder liveness must refuse.
    let no_dir =
        || -> Result<PathBuf, AppError> { panic!("image dir resolved before auth succeeded") };
    for result in [
        set_port_door(&state, "local-api-token", 4021, no_dir).await,
        rotate_secret_door(&state, "local-api-token", no_dir)
            .await
            .map(|r| r.status),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
    assert_eq!(
        door_snapshot(&state).await,
        before,
        "refusals must not mutate"
    );
}

/// ADR-87 D5 at the IPC layer: rotation revokes live named API keys
/// in the global DB, and a restart failure that rolls the secret
/// back does NOT resurrect them.
#[tokio::test]
async fn rotate_secret_revokes_api_keys_and_rollback_keeps_them_revoked() {
    let (state, image_dir, port, _scratch) = lifecycle_state();
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let insert_key = |id: &str| {
        let id = id.to_string();
        let state = &state;
        async move {
            let db = state.db.lock().await;
            db.execute(
                "INSERT INTO api_keys (id, name, store_id, key_hash, key_prefix, \
                 permissions, created_at, created_by) \
                 VALUES (?1, ?1, 'default', ?2, 'kasir_abcdef', '[\"sales:view\"]', \
                 '2026-12-29T00:00:00.000Z', 'user-owner')",
                rusqlite::params![id, format!("{id:0<64}")],
            )
            .unwrap();
        }
    };
    let revoked_at = |id: &str| {
        let id = id.to_string();
        let state = &state;
        async move {
            let db = state.db.lock().await;
            db.query_row(
                "SELECT revoked_at FROM api_keys WHERE id = ?1",
                [&id],
                |r| r.get::<_, Option<String>>(0),
            )
            .unwrap()
        }
    };

    // Restart failure: secret rolls back, the key stays revoked.
    insert_key("key-rollback").await;
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    arm_fail_next_start(port);
    assert!(run_rotate_secret(&state, image_dir.clone()).await.is_err());
    {
        let db = state.db.lock().await;
        assert_eq!(local_api::load_or_create_secret(&db).unwrap(), old_secret);
    }
    assert!(
        revoked_at("key-rollback").await.is_some(),
        "a rolled-back rotation must not resurrect revoked API keys"
    );

    // Successful rotation revokes the next live key too.
    insert_key("key-live").await;
    run_rotate_secret(&state, image_dir.clone()).await.unwrap();
    assert!(
        revoked_at("key-live").await.is_some(),
        "rotation revokes live named API keys"
    );
}

// ── Named API key doors (ADR-87 D4/D5, 4C) ─────────────────────────

/// `local_api_app` plus registered stores, a no-permission user,
/// and a branch-scoped editor assigned to store-1 only.
async fn key_app() -> tauri::App<tauri::test::MockRuntime> {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    let app = local_api_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "INSERT OR REPLACE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
                ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x');
             INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-noperm', 'None', 'No grants', '[]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('role-branch', 'Branch', 'Branch settings', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
             INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-noperm', 'noperm', 'hash', 'No Perm', 'role-noperm', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-branch', 'branch', 'hash', 'Branch', 'role-branch', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
        )
        .unwrap();
        kasirmu_core::db::Store::new(&db)
            .set_assignment(
                "user-branch",
                "role-branch",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-1".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    let mut guard = state.session_store.write().unwrap();
    for (token, user, role) in [
        ("noperm-token", "user-noperm", "role-noperm"),
        ("branch-token", "user-branch", "role-branch"),
    ] {
        guard.insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "term-1".into(),
                "store-1".into(),
                "inst-1".into(),
                "admin".into(),
                None,
                0,
            ),
        );
    }
    drop(guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    app
}

async fn audit_actions(state: &AppState, store_id: &str) -> Vec<(String, String, String)> {
    let (conn, _path) = local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
    let conn = conn.lock().await;
    let mut stmt = conn
        .prepare("SELECT user_id, action, details FROM audit_log ORDER BY rowid")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[tokio::test]
async fn key_doors_permission_matrix() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();

    // Reader (settings:read) may list, never mutate.
    assert!(
        list_keys_door(&state, "reader-token", "store-1")
            .await
            .unwrap()
            .is_empty()
    );
    for result in [
        create_key_door(
            &state,
            "reader-token",
            "k",
            "store-1",
            Some("audit".into()),
            None,
            false,
            None,
        )
        .await
        .map(|_| ()),
        revoke_key_door(&state, "reader-token", "any")
            .await
            .map(|_| ()),
        revoke_all_keys_door(&state, "reader-token", "store-1")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
    // No settings:read cannot even list.
    assert!(matches!(
        list_keys_door(&state, "noperm-token", "store-1").await,
        Err(AppError::PermissionDenied(_))
    ));
    // Ghost session refuses everywhere.
    assert!(matches!(
        list_keys_door(&state, "ghost", "store-1").await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        create_key_door(
            &state,
            "ghost",
            "k",
            "store-1",
            Some("audit".into()),
            None,
            false,
            None
        )
        .await,
        Err(AppError::InvalidSession)
    ));
}

#[tokio::test]
async fn key_create_list_revoke_roundtrip_with_audit() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();

    let created = create_key_door(
        &state,
        "local-api-token",
        "accounting",
        "store-1",
        Some("dashboard".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert!(created.plaintext.starts_with("kasir_"));
    assert_eq!(created.key.created_by, "user-local-api");
    assert!(created.key.expires_at.is_some(), "365-day default");

    let listed = list_keys_door(&state, "reader-token", "store-1")
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.key.id);
    let json = serde_json::to_string(&listed).unwrap();
    assert!(!json.contains(&created.plaintext), "list leaked plaintext");

    assert!(
        revoke_key_door(&state, "local-api-token", &created.key.id)
            .await
            .unwrap()
    );
    assert!(
        !revoke_key_door(&state, "local-api-token", &created.key.id)
            .await
            .unwrap()
    );
    let listed = list_keys_door(&state, "local-api-token", "store-1")
        .await
        .unwrap();
    assert!(listed[0].revoked_at.is_some());

    let rows = audit_actions(&state, "store-1").await;
    let actions: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(actions, ["local_api.key.create", "local_api.key.revoke"]);
    assert!(rows.iter().all(|r| r.0 == "user-local-api"));
    assert!(rows.iter().all(|r| !r.2.contains(&created.plaintext)));
    assert!(rows[0].2.contains(&created.key.id));
}

#[tokio::test]
async fn key_create_refusals_create_nothing() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    // `accounting` was the unknown-preset case until slice 5 made it
    // a real preset; `superuser` keeps the refusal intent. A scopeless
    // create refuses at the KEY door by design (ADR-87 D9 Stage A requires
    // an explicit scope for keys; the dashboard default is the TOKEN-mint
    // door's rule, not this one).
    for (store, preset, perms) in [
        ("store-1", None, Some(vec!["sales:void".to_string()])),
        ("ghost-store", Some("audit".to_string()), None),
        ("store-1", Some("superuser".to_string()), None),
        ("store-1", None, None),
    ] {
        let result = create_key_door(
            &state,
            "local-api-token",
            "k",
            store,
            preset,
            perms,
            false,
            None,
        )
        .await;
        assert!(matches!(result, Err(AppError::Invalid(_))), "{result:?}");
    }
    assert!(
        list_keys_door(&state, "local-api-token", "store-1")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn key_doors_refuse_store_outside_assignment_branches() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    // Editor mints a store-b key; the branch editor must not touch it.
    let foreign = create_key_door(
        &state,
        "local-api-token",
        "foreign",
        "store-b",
        Some("audit".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap();

    assert!(matches!(
        create_key_door(
            &state,
            "branch-token",
            "k",
            "store-b",
            Some("audit".into()),
            None,
            false,
            None
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_keys_door(&state, "branch-token", "store-b").await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        revoke_key_door(&state, "branch-token", &foreign.key.id).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        revoke_all_keys_door(&state, "branch-token", "store-b").await,
        Err(AppError::PermissionDenied(_))
    ));
    // Own branch works.
    create_key_door(
        &state,
        "branch-token",
        "own",
        "store-1",
        Some("audit".into()),
        None,
        true,
        None,
    )
    .await
    .unwrap();
    // Foreign key survived the refused revoke.
    let listed = list_keys_door(&state, "local-api-token", "store-b")
        .await
        .unwrap();
    assert!(listed[0].revoked_at.is_none());
}

#[tokio::test]
async fn revoke_all_keys_door_counts_and_audits() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    for name in ["a", "b"] {
        create_key_door(
            &state,
            "local-api-token",
            name,
            "store-1",
            Some("audit".into()),
            None,
            false,
            None,
        )
        .await
        .unwrap();
    }
    assert_eq!(
        revoke_all_keys_door(&state, "local-api-token", "store-1")
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        revoke_all_keys_door(&state, "local-api-token", "store-1")
            .await
            .unwrap(),
        0
    );
    let rows = audit_actions(&state, "store-1").await;
    assert_eq!(rows.last().unwrap().1, "local_api.key.revoke_all");
}

#[tokio::test]
async fn rotate_secret_door_returns_revoked_key_count() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-rotate-count");
    let dir = scratch.path().join("images");
    for name in ["a", "b"] {
        create_key_door(
            &state,
            "local-api-token",
            name,
            "store-1",
            Some("audit".into()),
            None,
            false,
            None,
        )
        .await
        .unwrap();
    }
    let result = rotate_secret_door(&state, "local-api-token", || Ok(dir.clone()))
        .await
        .unwrap();
    assert_eq!(result.revoked_api_keys, 2);
    assert!(!result.status.running);
    let listed = list_keys_door(&state, "local-api-token", "store-1")
        .await
        .unwrap();
    assert!(listed.iter().all(|k| k.revoked_at.is_some()));
}

/// ADR-87 slice 6: `expires_in_days` threads through the desktop
/// door — a 90-day choice lands ~90 days out, and the
/// never-expire + days conflict refuses as `Invalid` creating
/// nothing (the bounds themselves are pinned at the service
/// layer in `api_key_doors_tests.rs`).
#[tokio::test]
async fn key_create_expiry_choice_threaded_through_door() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();

    let before = chrono::Utc::now();
    let created = create_key_door(
        &state,
        "local-api-token",
        "ninety",
        "store-1",
        Some("dashboard".into()),
        None,
        false,
        Some(90),
    )
    .await
    .unwrap();
    let expires_at = chrono::DateTime::parse_from_rfc3339(
        created.key.expires_at.as_deref().expect("90-day expiry"),
    )
    .unwrap()
    .with_timezone(&chrono::Utc);
    let lifetime = expires_at - before;
    assert!(
        lifetime >= chrono::Duration::days(90)
            && lifetime < chrono::Duration::days(90) + chrono::Duration::minutes(5),
        "lifetime {lifetime}"
    );

    let conflict = create_key_door(
        &state,
        "local-api-token",
        "conflict",
        "store-1",
        Some("dashboard".into()),
        None,
        true,
        Some(90),
    )
    .await;
    assert!(
        matches!(conflict, Err(AppError::Invalid(_))),
        "{conflict:?}"
    );
    assert_eq!(
        list_keys_door(&state, "local-api-token", "store-1")
            .await
            .unwrap()
            .len(),
        1,
        "the refused conflict created nothing"
    );
}

// ── the registered IPC wrappers themselves ───────────────────────
//
// The door bodies are driven above, but the wrappers are what the
// registration list actually exposes: they carry the visible permission
// gate the registration sweep reads. Calling them here pins that gate
// (and the door's own second check) without needing an AppHandle — none
// of the four key wrappers takes one.

#[tokio::test]
async fn key_wrappers_refuse_a_caller_without_the_grants() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();

    assert!(matches!(
        local_api_create_key_scoped(
            "noperm-token".into(),
            "k".into(),
            "store-1".into(),
            Some("audit".into()),
            None,
            false,
            None,
            state.clone(),
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        local_api_list_keys_scoped("noperm-token".into(), "store-1".into(), state.clone()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        local_api_revoke_key_scoped("noperm-token".into(), "key-x".into(), state.clone()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        local_api_revoke_all_keys_scoped("noperm-token".into(), "store-1".into(), state.clone())
            .await,
        Err(AppError::PermissionDenied(_))
    ));

    // An unknown session is InvalidSession, not a refusal the UI would show
    // as "ask your manager": the wrapper resolves before it gates.
    assert!(matches!(
        local_api_create_key_scoped(
            "ghost-token".into(),
            "k".into(),
            "store-1".into(),
            Some("audit".into()),
            None,
            false,
            None,
            state.clone(),
        )
        .await,
        Err(AppError::InvalidSession)
    ));
}

#[tokio::test]
async fn key_wrappers_create_list_revoke_and_revoke_all() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();

    let first = local_api_create_key_scoped(
        "local-api-token".into(),
        "accounting".into(),
        "store-1".into(),
        Some("audit".into()),
        None,
        false,
        None,
        state.clone(),
    )
    .await
    .expect("the owner wrapper must mint");
    assert!(first.plaintext.starts_with("kasir_"));
    let second = local_api_create_key_scoped(
        "local-api-token".into(),
        "reporting".into(),
        "store-1".into(),
        Some("dashboard".into()),
        None,
        false,
        None,
        state.clone(),
    )
    .await
    .expect("a second key mints independently");
    assert_ne!(first.key.id, second.key.id);

    let listed =
        local_api_list_keys_scoped("local-api-token".into(), "store-1".into(), state.clone())
            .await
            .unwrap();
    assert_eq!(listed.len(), 2, "both keys are visible: {listed:?}");
    assert!(
        listed.iter().all(|k| k.revoked_at.is_none()),
        "listing must not revoke anything"
    );

    assert!(
        local_api_revoke_key_scoped(
            "local-api-token".into(),
            first.key.id.clone(),
            state.clone()
        )
        .await
        .unwrap(),
        "the first revoke transitions a live key"
    );
    assert!(
        !local_api_revoke_key_scoped(
            "local-api-token".into(),
            first.key.id.clone(),
            state.clone()
        )
        .await
        .unwrap(),
        "a second revoke of the same key reports no transition"
    );
    assert_eq!(
        local_api_revoke_all_keys_scoped("local-api-token".into(), "store-1".into(), state.clone())
            .await
            .unwrap(),
        1,
        "revoke-all counts only keys that were still live"
    );
    let after =
        local_api_list_keys_scoped("local-api-token".into(), "store-1".into(), state.clone())
            .await
            .unwrap();
    assert!(
        after.iter().all(|k| k.revoked_at.is_some()),
        "revoke-all must leave no live key: {after:?}"
    );
}

// ── the Settings toggle wrappers, now that they carry no AppHandle ──

/// A state wired the way startup wires it: a private store root, a real image
/// dir resolved into the field, a free loopback port and two sessions (owner
/// with settings:read+edit, lite with none).
async fn toggle_app() -> (
    tauri::App<tauri::test::MockRuntime>,
    u16,
    kasirmu_test_support::ScratchDir,
) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-toggle");
    let tmp = scratch.path().to_path_buf();
    let conn = kasirmu_core::migrations::fresh_db();
    // Probe after fresh_db, as in `lifecycle_state`.
    let port = probe_free_port();
    kasirmu_core::Settings::set(&conn, local_api::SETTINGS_PORT, &port.to_string()).unwrap();
    conn.execute_batch(
        "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-owner', 'Owner', 'All grants', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('role-lite', 'Lite', 'No grants', '[]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
         INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    state.local_api_image_dir = Ok(tmp.join("images"));
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("lite-token", "user-lite", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "term-1".into(),
                "store-1".into(),
                "inst-1".into(),
                "admin".into(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, port, scratch)
}

#[tokio::test]
async fn set_enabled_wrapper_binds_stops_and_gates() {
    let (app, port, _scratch) = toggle_app().await;
    let state = app.state::<crate::state::AppState>();

    let started = local_api_set_enabled_scoped("owner-token".into(), true, state.clone())
        .await
        .expect("the owner may start the loopback API");
    assert!(started.enabled && started.running);
    assert_eq!(
        started.base_url.as_deref(),
        Some(format!("http://127.0.0.1:{port}/api/v1").as_str()),
        "the wrapper must serve the configured port"
    );
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok(),
        "the wrapper's server must actually answer"
    );

    // A caller without SETTINGS_EDIT is refused before anything binds, and an
    // unknown session is its own refusal (sign in again, not ask a manager).
    let lite = local_api_set_enabled_scoped("lite-token".into(), true, state.clone()).await;
    assert!(
        matches!(lite, Err(AppError::PermissionDenied(_))),
        "settings:edit gates the toggle: {lite:?}"
    );
    let ghost = local_api_set_enabled_scoped("ghost-token".into(), true, state.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)));

    let stopped = local_api_set_enabled_scoped("owner-token".into(), false, state.clone())
        .await
        .unwrap();
    assert!(!stopped.enabled && !stopped.running);
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_err(),
        "a disabled server must stop answering"
    );
}

#[tokio::test]
async fn set_enabled_wrapper_surfaces_the_unresolved_image_dir() {
    // local_api_app relies on the for_test default field: Err("no app cache dir
    // in this test runtime"). The owner passes the gate and must then get that
    // cause verbatim — not a silent start with no image root.
    let app = local_api_app().await;
    let state = app.state::<crate::state::AppState>();
    let refused = local_api_set_enabled_scoped("local-api-token".into(), true, state.clone()).await;
    match refused {
        Err(AppError::Internal(message)) => assert!(
            message.contains("no app cache dir"),
            "the refusal must name the missing cache dir: {message}"
        ),
        other => panic!("an unresolved image dir is an internal refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn set_port_and_set_store_wrappers_validate_without_an_app_handle() {
    let (app, port, _scratch) = toggle_app().await;
    let state = app.state::<crate::state::AppState>();

    for bad in [80u16, 1023, 0] {
        let refused = local_api_set_port_scoped("owner-token".into(), bad, state.clone()).await;
        match refused {
            Err(AppError::Invalid(message)) => assert!(
                message.contains("port must be between 1024 and 65535"),
                "a privileged/zero port names the range: {message}"
            ),
            other => panic!("port {bad} must be refused, got {other:?}"),
        }
    }
    // While stopped, a valid port is persisted for the next enable/boot.
    let moved = local_api_set_port_scoped("owner-token".into(), port, state.clone())
        .await
        .expect("a valid port must persist");
    assert!(!moved.running);
    assert_eq!(moved.port, port);

    // Store selection: an unknown store is refused; the empty reset targets the
    // primary location (fresh_db seeds none, so it is reported as unknown too).
    let unknown =
        local_api_set_store_scoped("owner-token".into(), "ghost-store".into(), state.clone()).await;
    assert!(
        matches!(unknown, Err(AppError::Invalid(_))),
        "an unregistered store must refuse: {unknown:?}"
    );

    let lite =
        local_api_set_store_scoped("lite-token".into(), "store-1".into(), state.clone()).await;
    assert!(matches!(lite, Err(AppError::PermissionDenied(_))));
}

#[tokio::test]
async fn rotate_secret_wrapper_rotates_and_gates() {
    let (app, _port, _scratch) = toggle_app().await;
    let state = app.state::<crate::state::AppState>();

    let before = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    let rotated = local_api_rotate_secret_scoped("owner-token".into(), state.clone())
        .await
        .expect("the owner may rotate the API secret");
    assert!(!rotated.status.running);
    let after = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    assert_ne!(
        before, after,
        "rotation must replace the stored secret, not re-serve it"
    );
    assert_eq!(
        rotated.revoked_api_keys, 0,
        "no named keys exist yet, so none transition"
    );

    let lite = local_api_rotate_secret_scoped("lite-token".into(), state.clone()).await;
    assert!(
        matches!(lite, Err(AppError::PermissionDenied(_))),
        "rotation needs settings:edit: {lite:?}"
    );
}

// ── ADR-88 Slice 6 residual: LAN restart hook ─────────────────────
//
// LAN is independent of the loopback toggle (ADR-88 D2), so a store
// switch or secret rotation must restart a running LAN listener onto
// the new served state even when loopback is stopped. A restart
// failure must surface (the mutation stands, LAN stops with
// `last_error` set) rather than report success while LAN silently
// serves the old store/secret.

/// State with a running LAN listener serving `store-1` and loopback
/// stopped, or `None` when this machine has no assigned private
/// interface to bind (CI sandboxes; the LAN door tests skip the
/// same way). File-backed global DB: the identity, tier provider,
/// and API-key mount all open it by path.
async fn lan_running_state() -> Option<(
    AppState,
    std::path::PathBuf,
    kasirmu_test_support::ScratchDir,
    String,
    u16,
)> {
    let bind = local_api::lan::suggested_bind()?;
    // Below-ephemeral ports (`probe_free_port`), re-probed until the
    // LAN and loopback numbers differ: the loopback/LAN collision
    // refusal keys on the numbers, not the bind addresses.
    let lan_port = probe_free_port_on(bind)?;
    let mut loopback_port = probe_free_port();
    while loopback_port == lan_port {
        loopback_port = probe_free_port();
    }

    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-lan-hook");
    let global_path = scratch.path().join("global.db");
    let mut conn = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute_batch(
        "INSERT OR REPLACE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
            ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
            ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x');",
    )
    .unwrap();
    kasirmu_core::Settings::set(&conn, local_api::SETTINGS_STORE, "store-1").unwrap();
    kasirmu_core::Settings::set(&conn, local_api::SETTINGS_PORT, &loopback_port.to_string())
        .unwrap();
    local_api::lan_doors::persist_lan_settings(
        &conn,
        true,
        Some(&bind.to_string()),
        lan_port,
        false,
    )
    .unwrap();

    let image_dir = scratch.path().join("images");
    let mut state = AppState::for_test();
    state.db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));
    state.db_path = global_path;
    state.db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.local_api_image_dir = Ok(image_dir.clone());
    {
        let _op = state.local_api_op.lock().await;
        crate::commands::local_api_lan::boot_start_lan(&state, image_dir.clone()).await;
    }
    assert_eq!(
        lan_serving(&state).await.map(|(store, _, _)| store),
        Some("store-1".to_string()),
        "fixture LAN must start serving store-1; last_error={:?}",
        state.local_api_lan_last_error.lock().await
    );
    Some((state, image_dir, scratch, bind.to_string(), lan_port))
}

/// `(store_id, bind, port)` of the running LAN handle, if any.
async fn lan_serving(state: &AppState) -> Option<(String, String, u16)> {
    state
        .local_api_lan
        .lock()
        .await
        .as_ref()
        .map(|h| (h.store_id.clone(), h.bind.to_string(), h.port))
}

async fn stop_lan_for_test(state: &AppState) {
    let handle = state.local_api_lan.lock().await.take();
    if let Some(handle) = handle {
        handle.stop_async().await;
    }
}

#[tokio::test]
async fn lan_hook_set_store_restarts_running_lan_onto_new_store() {
    let Some((state, image_dir, _scratch, bind, lan_port)) = lan_running_state().await else {
        eprintln!("no assigned private interface; skipping LAN hook arm");
        return;
    };
    // Loopback is stopped: LAN independence (D2) means the switch
    // must still move the LAN listener, not just persist for boot.
    *state.local_api_lan_last_error.lock().await = Some("stale".into());
    let s = run_set_store(&state, image_dir.clone(), "store-b")
        .await
        .unwrap();
    assert!(!s.running && s.store_id == "store-b");
    assert_eq!(
        lan_serving(&state).await,
        Some(("store-b".to_string(), bind.clone(), lan_port)),
        "LAN must restart onto the switched store on its own bind/port"
    );
    assert!(
        state.local_api_lan_last_error.lock().await.is_none(),
        "successful LAN restart clears last_error"
    );

    // With loopback running, switching back restarts both listeners.
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    let s = run_set_store(&state, image_dir.clone(), "").await.unwrap();
    assert!(s.running && s.store_id == "store-1");
    assert_eq!(
        lan_serving(&state).await,
        Some(("store-1".to_string(), bind, lan_port))
    );
    // No-change save (both listeners already serve store-1) must
    // restart neither: the stale last_error witness survives only
    // if the LAN restart was skipped.
    *state.local_api_lan_last_error.lock().await = Some("stale".into());
    let s = run_set_store(&state, image_dir.clone(), "").await.unwrap();
    assert!(s.running && s.store_id == "store-1");
    assert_eq!(
        state.local_api_lan_last_error.lock().await.as_deref(),
        Some("stale"),
        "no-change store save must not restart LAN"
    );
    run_set_enabled(&state, image_dir, false).await.unwrap();
    stop_lan_for_test(&state).await;
}

#[test]
fn lan_hook_restart_failure_message_names_standing_mutation() {
    // Deterministic seam for the surfacing contract, independent of
    // whether this machine has a LAN interface for the full tests.
    let err = lan_restart_failure("store switch", AppError::Internal("bind raced".into()));
    assert!(matches!(err, AppError::Internal(_)));
    let message = err.to_string();
    assert!(
        message.contains("store switch succeeded and stands"),
        "{message}"
    );
    assert!(
        message.contains("LAN") && message.contains("stopped"),
        "{message}"
    );
    assert!(message.contains("re-enable LAN"), "{message}");
    assert!(message.contains("bind raced"), "{message}");
}

#[tokio::test]
async fn lan_hook_rotate_secret_restarts_running_lan() {
    let Some((state, image_dir, _scratch, bind, lan_port)) = lan_running_state().await else {
        eprintln!("no assigned private interface; skipping LAN hook arm");
        return;
    };
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    // A stale last_error only clears when the restart success path
    // runs, so it witnesses the restart the handle shape cannot
    // (same store/bind/port before and after a rotation).
    *state.local_api_lan_last_error.lock().await = Some("stale".into());
    let result = run_rotate_secret(&state, image_dir.clone()).await.unwrap();
    assert!(!result.status.running, "loopback stays stopped");
    let new_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    assert_ne!(old_secret, new_secret);
    assert_eq!(
        lan_serving(&state).await,
        Some(("store-1".to_string(), bind.clone(), lan_port)),
        "LAN must still be running after the rotation restart"
    );
    assert!(
        state.local_api_lan_last_error.lock().await.is_none(),
        "rotation must restart LAN (clearing last_error), not leave it on the old secret"
    );

    // With loopback running, rotation restarts both listeners.
    run_set_enabled(&state, image_dir.clone(), true)
        .await
        .unwrap();
    *state.local_api_lan_last_error.lock().await = Some("stale".into());
    let result = run_rotate_secret(&state, image_dir.clone()).await.unwrap();
    assert!(result.status.running);
    assert_eq!(
        lan_serving(&state).await,
        Some(("store-1".to_string(), bind, lan_port))
    );
    assert!(state.local_api_lan_last_error.lock().await.is_none());
    run_set_enabled(&state, image_dir, false).await.unwrap();
    stop_lan_for_test(&state).await;
}

#[tokio::test]
async fn lan_hook_rotate_failure_surfaces_and_stops_lan() {
    let Some((state, image_dir, _scratch, _bind, _lan_port)) = lan_running_state().await else {
        eprintln!("no assigned private interface; skipping LAN hook arm");
        return;
    };
    let old_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    // Served store unopenable for a fresh connection: the LAN
    // restart cannot start. Loopback is stopped, so rotation is
    // the leaked-secret recovery path and must still rotate; the
    // LAN failure then surfaces instead of silently succeeding
    // with LAN serving the old secret.
    let store_file = image_dir.parent().unwrap().join("store-store-1.sqlite");
    std::fs::rename(&store_file, store_file.with_extension("sqlite.bak")).unwrap();
    std::fs::create_dir(&store_file).unwrap();

    let err = run_rotate_secret(&state, image_dir).await.unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    let message = err.to_string();
    assert!(
        message.contains("secret rotation succeeded and stands"),
        "{message}"
    );
    assert!(
        message.contains("LAN") && message.contains("stopped"),
        "{message}"
    );
    let new_secret = {
        let db = state.db.lock().await;
        local_api::load_or_create_secret(&db).unwrap()
    };
    assert_ne!(old_secret, new_secret, "the rotation stands");
    assert_eq!(lan_serving(&state).await, None, "LAN is stopped, not stale");
    assert!(
        state.local_api_lan_last_error.lock().await.is_some(),
        "LAN status must carry the restart failure"
    );
}

#[tokio::test]
async fn lan_hook_set_store_failure_surfaces_and_stops_lan() {
    let Some((state, image_dir, _scratch, _bind, _lan_port)) = lan_running_state().await else {
        eprintln!("no assigned private interface; skipping LAN hook arm");
        return;
    };
    // Corrupt the stored TLS identity after LAN started: the switch
    // itself is valid (target opens, loopback stopped), but the LAN
    // restart refuses the corrupt identity. The switch stands, LAN
    // stops with last_error, and the caller hears about it.
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(
            &db,
            local_api::tls_identity::SETTINGS_LAN_TLS_CERT,
            "garbage",
        )
        .unwrap();
    }
    let err = run_set_store(&state, image_dir, "store-b")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
    let message = err.to_string();
    assert!(
        message.contains("store switch succeeded and stands"),
        "{message}"
    );
    assert!(
        message.contains("LAN") && message.contains("stopped"),
        "{message}"
    );
    assert_eq!(lan_serving(&state).await, None, "LAN is stopped, not stale");
    assert!(
        state.local_api_lan_last_error.lock().await.is_some(),
        "LAN status must carry the restart failure"
    );
    let db = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, local_api::SETTINGS_STORE).unwrap(),
        Some("store-b".to_string()),
        "the persisted switch stands"
    );
}

#[tokio::test]
async fn key_create_revokes_the_minted_key_when_its_store_audit_fails() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    // The audit row lands in the BOUND store, so blocking inserts there leaves
    // the mint in the global db to succeed first — and then stranded.
    {
        let (conn, _path) =
            local_api::open_api_store_connection(&state.db_manager, "store-1").unwrap();
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER block_key_audit BEFORE INSERT ON audit_log
             BEGIN SELECT RAISE(ABORT, 'audit blocked'); END;",
        )
        .unwrap();
    }
    let err = create_key_door(
        &state,
        "local-api-token",
        "unaudited",
        "store-1",
        Some("dashboard".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref m) if m.contains("key revoked")),
        "{err:?}"
    );
    // Fail closed: an audit that cannot be written must not leave a live credential.
    let live: i64 = {
        let db = state.db.lock().await;
        db.query_row(
            "SELECT COUNT(*) FROM api_keys WHERE revoked_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(live, 0, "the unauditable key must be revoked");
}

/// If the compensating revoke ALSO fails, the door must not claim
/// the key was revoked: a live unaudited credential remains, and
/// the operator needs its id to kill it by hand.
#[tokio::test]
async fn key_create_audit_failure_reports_a_failed_compensating_revoke() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let (conn, _path) =
            local_api::open_api_store_connection(&state.db_manager, "store-1").unwrap();
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER block_key_audit BEFORE INSERT ON audit_log
             BEGIN SELECT RAISE(ABORT, 'audit blocked'); END;",
        )
        .unwrap();
    }
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER block_key_revoke BEFORE UPDATE ON api_keys
             BEGIN SELECT RAISE(ABORT, 'revoke blocked'); END;",
        )
        .unwrap();
    }
    let err = create_key_door(
        &state,
        "local-api-token",
        "stranded",
        "store-1",
        Some("dashboard".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap_err();
    let live_id: String = {
        let db = state.db.lock().await;
        db.query_row(
            "SELECT id FROM api_keys WHERE revoked_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(
        matches!(err, AppError::Internal(ref m)
            if m.contains("revoke failed") && m.contains(&live_id)
                && !m.contains("key revoked:")),
        "{err:?} must name the still-live key {live_id}"
    );
}

/// Revocation is the deliberate asymmetry: a key that must die cannot be
/// kept alive by a broken audit trail. The failure is logged, the key stays
/// revoked, and the door still answers success.
#[tokio::test]
async fn a_revoke_survives_an_audit_write_that_cannot_land() {
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let created = local_api_create_key_scoped(
        "local-api-token".into(),
        "survivor".into(),
        "store-1".into(),
        Some("audit".into()),
        None,
        false,
        None,
        state.clone(),
    )
    .await
    .expect("the owner wrapper must mint");

    {
        let (conn, _path) =
            kasirmu_local_api::open_api_store_connection(&state.db_manager, "store-1")
                .expect("the bound api store opens");
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER block_key_audit BEFORE INSERT ON audit_log
             BEGIN SELECT RAISE(ABORT, 'audit blocked for test'); END;",
        )
        .unwrap();
    }

    assert!(
        local_api_revoke_key_scoped(
            "local-api-token".into(),
            created.key.id.clone(),
            state.clone()
        )
        .await
        .expect("a broken audit trail must not block revocation"),
        "the revoke still transitions the key"
    );

    let listed =
        local_api_list_keys_scoped("local-api-token".into(), "store-1".into(), state.clone())
            .await
            .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        listed[0].revoked_at.is_some(),
        "the key must be dead even though its audit row is missing"
    );
}

#[tokio::test]
async fn revoke_key_blank_bound_store_is_not_the_primary_store() {
    // Twin of the webhook bound-store rule: empty means primary
    // only for a caller-supplied target. A key whose bound store
    // is blank names no branch, so a branch editor assigned to
    // the primary store (store-1 in key_app) must not revoke it
    // by that mapping; an unrestricted editor still can, so a
    // corrupt row stays cleanable.
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let foreign = create_key_door(
        &state,
        "local-api-token",
        "foreign",
        "store-b",
        Some("audit".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    {
        let db = state.db.lock().await;
        db.execute(
            "UPDATE api_keys SET store_id = '  ' WHERE id = ?1",
            rusqlite::params![foreign.key.id],
        )
        .unwrap();
    }
    assert!(matches!(
        revoke_key_door(&state, "branch-token", &foreign.key.id).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        revoke_key_door(&state, "local-api-token", &foreign.key.id)
            .await
            .unwrap(),
        "unrestricted editor must still revoke a blank-bound key"
    );
}

#[tokio::test]
async fn revoke_key_padded_bound_store_names_no_branch() {
    // Twin of the webhook padded-bound rule: producers store a
    // key's bound store trimmed, so a padded value is corrupt.
    // Authorizing the trimmed form let the branch editor revoke
    // it while the best-effort audit opened the padded store id
    // verbatim, refused it, and silently lost the audit row.
    // A padded bound store names no branch; an unrestricted
    // editor still revokes it, so the key stays killable.
    let app = key_app().await;
    let state = app.state::<crate::state::AppState>();
    let foreign = create_key_door(
        &state,
        "local-api-token",
        "foreign",
        "store-b",
        Some("audit".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    {
        let db = state.db.lock().await;
        db.execute(
            "UPDATE api_keys SET store_id = ' store-1 ' WHERE id = ?1",
            rusqlite::params![foreign.key.id],
        )
        .unwrap();
    }
    assert!(matches!(
        revoke_key_door(&state, "branch-token", &foreign.key.id).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        revoke_key_door(&state, "local-api-token", &foreign.key.id)
            .await
            .unwrap(),
        "unrestricted editor must still revoke a padded-bound key"
    );
}

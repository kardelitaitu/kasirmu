//! Tests for the crate-root globals in `lib.rs`.
//!
//! The LAN uplink handle is a process-global `RwLock`. Its three
//! accesses (install on session start, clear on session end, read
//! on every uplink) used to swallow lock poison with `if let Ok`,
//! so one panic while holding the write guard silently disabled
//! the uplink for the life of the process: a fresh session's
//! handle was never stored, a cleared pairing's handle was never
//! dropped, and every KDS/table uplink vanished. The sync wakeup
//! hook in the same file already recovers poison; the handle now
//! does the same, because an `Option<handle>` cannot be torn.

use super::*;

fn poison_lan_client_handle() {
    let _ = std::panic::catch_unwind(|| {
        let _guard = LAN_CLIENT_HANDLE.write().unwrap();
        panic!("poison the LAN client handle");
    });
    assert!(
        LAN_CLIENT_HANDLE.read().is_err(),
        "precondition: handle lock is poisoned"
    );
}

fn stored_handle_present() -> bool {
    LAN_CLIENT_HANDLE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
}

/// After poison, install must store, the uplink read must reach
/// the stored handle, and clear must drop it. The client dials a
/// refused loopback port, so it never connects and never drains
/// its uplink queue: filling that queue through `send_lan_uplink`
/// is observable as the probe send failing full, which only
/// happens if the read actually reached the stored handle.
#[tokio::test]
async fn poisoned_lan_handle_still_installs_sends_and_clears() {
    poison_lan_client_handle();
    let (handle, _events) = kasirmu_lan::start_lan_client(kasirmu_lan::LanClientConfig {
        server_addr: "127.0.0.1:1".to_string(),
        psk: None,
        noise_static_secret_hex: Some("ab".repeat(32)),
        device_id: Some("tablet-1".to_string()),
        station_ids: vec![],
        want_queue: true,
        want_tables: true,
    });

    install_lan_client_handle(handle.clone());
    assert!(
        stored_handle_present(),
        "install must not be skipped after poison"
    );

    for _ in 0..10_000 {
        send_lan_uplink("uplink".to_string());
    }
    assert!(
        handle.send("probe".to_string()).is_err(),
        "send_lan_uplink must reach the stored handle after poison"
    );

    clear_lan_client_handle();
    assert!(
        !stored_handle_present(),
        "clear must not be skipped after poison"
    );
    handle.stop();
}

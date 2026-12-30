//! Tests for the tablet LAN receive loop (`setup_lan.rs`).
//!
//! The loop reads a bounded broadcast channel: a burst that outruns
//! the tablet makes `recv` report `Lagged`, which is dropped events,
//! not a disconnect. Treating it as session end spawned a second
//! LAN client for the same terminal while the first kept
//! reconnecting unstopped.

use super::*;
use kasirmu_lan::LanEvent;
use tokio::sync::broadcast;

fn raw(payload: &str) -> LanEvent {
    LanEvent::RawJson(payload.to_string())
}

fn expect_raw(event: Option<LanEvent>, payload: &str) {
    match event {
        Some(LanEvent::RawJson(got)) => assert_eq!(got, payload),
        other => panic!("expected RawJson({payload:?}), got {other:?}"),
    }
}

/// A lagged receiver skips the dropped events and resumes at the
/// newest surviving ones; the session does not end.
#[tokio::test]
async fn a_lagged_receiver_resumes_at_the_surviving_events() {
    let (tx, mut rx) = broadcast::channel(2);
    for payload in ["0", "1", "2", "3"] {
        tx.send(raw(payload)).unwrap();
    }
    expect_raw(next_lan_event(&mut rx).await, "2");
    expect_raw(next_lan_event(&mut rx).await, "3");
}

/// Only a closed channel -- the client task actually ended -- ends
/// the session, after draining what was already queued.
#[tokio::test]
async fn a_closed_channel_ends_the_session_after_draining() {
    let (tx, mut rx) = broadcast::channel(2);
    tx.send(raw("last")).unwrap();
    drop(tx);
    expect_raw(next_lan_event(&mut rx).await, "last");
    assert!(next_lan_event(&mut rx).await.is_none());
}

fn lan_config() -> kasirmu_lan::LanClientConfig {
    kasirmu_lan::LanClientConfig {
        server_addr: "192.168.1.50:9180".to_string(),
        psk: Some("store-key".to_string()),
        noise_static_secret_hex: Some("ab".repeat(32)),
        device_id: Some("tablet-1".to_string()),
        station_ids: vec![],
        want_queue: true,
        want_tables: true,
    }
}

/// The client task reconnects internally forever and nothing on
/// mobile ever stops it, so a session that never re-reads its
/// configuration dials the address and key captured at boot for the
/// life of the process: moving the desktop, rotating the PSK, or
/// clearing the pairing all silently did nothing until a restart.
/// The receive loop re-reads on a cadence and ends the session when
/// the stored configuration no longer matches the dialled one.
#[test]
fn an_unchanged_lan_configuration_keeps_the_session() {
    let session = lan_config();
    assert!(!lan_config_changed(&session, Some(&lan_config())));
}

#[test]
fn a_moved_lan_server_ends_the_session() {
    let session = lan_config();
    let mut current = lan_config();
    current.server_addr = "192.168.1.60:9180".to_string();
    assert!(lan_config_changed(&session, Some(&current)));
}

#[test]
fn a_rotated_or_cleared_lan_key_ends_the_session() {
    let session = lan_config();
    let mut rotated = lan_config();
    rotated.psk = Some("new-store-key".to_string());
    assert!(lan_config_changed(&session, Some(&rotated)));
    let mut cleared = lan_config();
    cleared.psk = None;
    assert!(lan_config_changed(&session, Some(&cleared)));
}

#[test]
fn a_new_terminal_or_noise_identity_ends_the_session() {
    let session = lan_config();
    let mut reprovisioned = lan_config();
    reprovisioned.device_id = Some("tablet-2".to_string());
    assert!(lan_config_changed(&session, Some(&reprovisioned)));
    let mut resealed = lan_config();
    resealed.noise_static_secret_hex = Some("cd".repeat(32));
    assert!(lan_config_changed(&session, Some(&resealed)));
}

/// Clearing the pairing (or the key becoming unreadable, which the
/// dial decision also reads as no configuration) must disconnect
/// the tablet, not leave it receiving and applying LAN traffic.
#[test]
fn a_removed_lan_configuration_ends_the_session() {
    let session = lan_config();
    assert!(lan_config_changed(&session, None));
}

/// Both LAN daemons capture what they need (db, terminal id,
/// image cache dir) at configure time via `state()`, like the
/// sweep daemons in `setup_daemons`. If setup ordering ever
/// regresses so state is not yet managed, configure must fail
/// loudly at boot -- the old per-pass `try_state()` reads instead
/// skipped silently: the image daemon warned once per jittered
/// cycle, but `read_lan_config` returned `None` exactly like an
/// unconfigured pairing, so LAN sync was dead for the process
/// life with no log line, and every received event was dropped
/// unapplied and unannounced.
#[test]
#[should_panic]
fn configure_without_managed_state_fails_loudly_at_boot() {
    let mut app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    let _ = configure(&mut app);
}

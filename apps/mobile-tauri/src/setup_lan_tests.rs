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

#[tokio::test]
async fn a_configured_server_loads_the_static_identity_only_when_dialling() {
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db()));
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set(&conn, "lan_client.server_addr", "127.0.0.1:9180")
            .expect("store a dialable address");
    }
    let terminal_id = std::sync::Arc::new(tokio::sync::Mutex::new(Some(" tablet-1 ".into())));
    let (mut psk_logged, mut config_logged, mut malformed_logged, mut identity_logged) =
        (false, false, false, false);

    let config = read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    )
    .await
    .expect("dialable stored server yields a LAN config");

    assert_eq!(config.server_addr, "127.0.0.1:9180");
    assert_eq!(config.device_id.as_deref(), Some("tablet-1"));
    assert!(
        config.psk.is_none(),
        "unset PSK remains an unauthenticated LAN"
    );
    assert!(config.noise_static_secret_hex.is_some());
    assert!(!config_logged && !malformed_logged && !psk_logged && !identity_logged);
}

#[tokio::test]
async fn malformed_server_address_is_skipped_and_logged_once() {
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db()));
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set(&conn, "lan_client.server_addr", "not-a-host-port")
            .expect("store malformed address");
    }
    let terminal_id = std::sync::Arc::new(tokio::sync::Mutex::new(Some("tablet-1".to_string())));
    let (mut psk_logged, mut config_logged, mut malformed_logged, mut identity_logged) =
        (false, false, false, false);

    let first = read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    )
    .await;
    assert!(
        first.is_none(),
        "a malformed address must not produce a dial config"
    );
    assert!(
        malformed_logged,
        "the malformed address must be logged once"
    );

    let second = read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    )
    .await;
    assert!(second.is_none());
}

#[tokio::test]
async fn unreadable_lan_psk_refuses_dial_and_logs_once() {
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db()));
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set(&conn, "lan_client.server_addr", "127.0.0.1:9180")
            .expect("store a dialable address");
        let foreign_ciphertext = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        kasirmu_core::Settings::set(&conn, "lan_server.psk", &foreign_ciphertext)
            .expect("store an unreadable PSK");
    }
    let terminal_id = std::sync::Arc::new(tokio::sync::Mutex::new(Some("tablet-1".to_string())));
    let (mut psk_logged, mut config_logged, mut malformed_logged, mut identity_logged) =
        (false, false, false, false);
    let first = read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    )
    .await;
    assert!(
        first.is_none(),
        "an unreadable PSK must never downgrade to cleartext"
    );
    assert!(psk_logged, "the first unreadable PSK pass must log");
    let second = read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    )
    .await;
    assert!(second.is_none());
    assert!(psk_logged, "the unreadable streak remains recorded");
}

#[test]
fn configure_with_managed_state_starts_the_lan_daemons() {
    let state = AppState::for_test();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configured LAN daemons");
}

/// Both LAN background tasks are loops, not one-shots: the image
/// downloader cycles forever on its jittered cadence and the LAN
/// client reconnects forever, so each must register as a daemon --
/// a normal return is then reported as a death instead of passing
/// as a healthy completion, and neither may sit in the dead set
/// after configure. The setup_daemons roster test pins that
/// file's spawns the same way; these two were unpinned, so
/// flipping either to `spawn_once` (or dropping/renaming a spawn)
/// would have silenced its death. The registry is process-global;
/// nextest process isolation keeps this test the only `configure`
/// caller in its process.
#[test]
fn configure_registers_both_lan_loops_as_daemons() {
    let state = AppState::for_test();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configured LAN daemons");

    let registry = platform_startup::daemon_registry();
    let snapshot = registry.snapshot();
    for name in ["tablet image download", "tablet lan client"] {
        let entry = snapshot
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("{name} must be registered after configure"));
        // `DaemonKind` is not re-exported by platform-startup, so
        // the kind is judged by its Debug name: Daemon, never the
        // OneShot a `spawn_once` registration would record.
        assert_eq!(
            format!("{:?}", entry.kind),
            "Daemon",
            "{name} loops forever and must register as a daemon, not a one-shot"
        );
        assert_eq!(
            entry.state,
            platform_startup::DaemonState::Running,
            "{name} must be running after configure"
        );
        assert!(
            !registry.dead().iter().any(|dead| dead == name),
            "{name} must not sit in the dead set after configure"
        );
    }
}

#[test]
fn configure_with_a_migrated_state_starts_the_lan_daemons() {
    let conn = kasirmu_core::migrations::fresh_db();
    let state = AppState::for_test_with_conn(conn);
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configured LAN daemons");
    std::thread::sleep(std::time::Duration::from_millis(25));
}

/// Lock order: terminal id before db, never db held while waiting
/// for the terminal id. The bridge feature toggle
/// (`kasirmu_bridge::features::set_feature`, reachable from this
/// shell's `set_feature` command over the same two Arcs) holds the
/// terminal-id guard across its global-db acquisition, so a reader
/// that holds db while awaiting the terminal id inverts the order:
/// toggle waits for db, this read waits for the terminal id, and
/// the db lock -- every POS command behind it -- never clears.
/// This read runs on the 15 s in-session recheck and every
/// reconnect pass, so it is the most frequent inverter. Snapshot
/// the terminal id first (clone and release), then lock db.
#[tokio::test]
async fn reading_lan_config_never_holds_the_db_lock_while_waiting_for_terminal_id() {
    use std::future::Future;
    use std::task::Poll;

    let db = std::sync::Arc::new(tokio::sync::Mutex::new(
        rusqlite::Connection::open_in_memory().expect("in-memory db"),
    ));
    let terminal_id = std::sync::Arc::new(tokio::sync::Mutex::new(Some("tablet-1".to_string())));
    // Hold the terminal id, as the feature toggle does across its
    // db acquisition, then poll the read once: it must park on the
    // terminal id WITHOUT holding db.
    let terminal_guard = terminal_id.lock().await;
    let (mut psk_logged, mut config_logged, mut malformed_logged, mut identity_logged) =
        (false, false, false, false);
    let mut read = Box::pin(read_lan_config(
        &db,
        &terminal_id,
        &mut psk_logged,
        &mut config_logged,
        &mut malformed_logged,
        &mut identity_logged,
    ));
    struct NoopWaker;
    impl std::task::Wake for NoopWaker {
        fn wake(self: std::sync::Arc<Self>) {}
    }
    let waker = std::task::Waker::from(std::sync::Arc::new(NoopWaker));
    let mut cx = std::task::Context::from_waker(&waker);
    assert!(
        matches!(read.as_mut().poll(&mut cx), Poll::Pending),
        "the read must wait for the held terminal id"
    );
    assert!(
        db.try_lock().is_ok(),
        "db must stay free while the read waits for the terminal id:          holding it inverts the feature toggle's terminal-then-db          order and deadlocks both"
    );
    drop(terminal_guard);
    // No settings table in the in-memory db: the address read fails
    // and the pass sits out, exactly as an unreadable config does.
    assert!(read.await.is_none());
}

/// A replayed or empty CRDT batch inserts nothing and must not be
/// announced as received: `apply_crdt_delta_batch` counts rows
/// actually inserted (0 on a replay under INSERT OR IGNORE, 0 for
/// an empty batch), and the receive arm used to discard that count
/// (`.map(|_| ())`), so a peer re-sending a batch this store
/// already held -- the normal reconnect/retry shape -- announced
/// `sync:crdt-delta-received` again, and an empty batch announced a
/// replication that carried nothing. The desktop arm fixed the
/// same flaw with an AlreadyHeld outcome; mobile's outcome type
/// lives in `lan_crdt`, so the inserted count is judged here.
#[test]
fn a_replayed_or_empty_crdt_batch_is_not_announced_as_received() {
    let (outcome, announce) = run_crdt_delta_counting::<String>(true, || Ok(2));
    assert!(matches!(outcome, CrdtDeltaOutcome::Applied));
    assert!(announce, "a batch that inserted rows landed: announce");

    let (outcome, announce) = run_crdt_delta_counting::<String>(true, || Ok(0));
    assert!(matches!(outcome, CrdtDeltaOutcome::Applied));
    assert!(
        !announce,
        "a replay or empty batch inserted nothing: no announcement"
    );

    let (outcome, announce) = run_crdt_delta_counting::<String>(false, || {
        panic!("a foreign tenant's batch must never be applied")
    });
    assert!(matches!(outcome, CrdtDeltaOutcome::SkippedForeignTenant));
    assert!(!announce);

    let (outcome, announce) =
        run_crdt_delta_counting::<String>(true, || Err("write failed".to_string()));
    assert!(matches!(outcome, CrdtDeltaOutcome::ApplyFailed(_)));
    assert!(!announce);
}

/// The claim arm was the last mobile LAN arm judged nowhere: the
/// lease arms announce only tracker-accepted transitions and the
/// CRDT/status/KDS arms only what this store applied, but a
/// `ClaimRequested` frame was emitted to the UI unconditionally, so
/// a claim naming no table, no requester, or no believable request
/// time (garbled, pre-floor, or far-future -- the lease doors' bound)
/// still announced a handover nobody could act on. The desktop
/// uplink judges plausibility before announcing and re-broadcasting
/// (`table_claim_should_announce` there); the tablet mirrors that
/// verdict so an implausible claim announces nothing here either,
/// whatever server relayed it.
#[test]
fn an_implausible_table_claim_is_not_announced() {
    let claim = |table_id: &str, requester_terminal_id: &str, requested_at: &str| {
        kasirmu_lan::TableClaimRequested {
            table_id: table_id.to_string(),
            requester_terminal_id: requester_terminal_id.to_string(),
            requested_at: requested_at.to_string(),
        }
    };
    const NOW_MS: u64 = 1_800_000_000_000; // 2027-01-15T08:00:00Z
    for requested_at in ["2026-12-30T03:00:00.000Z", "2027-01-15T08:04:00.000Z"] {
        assert!(
            table_claim_should_announce(&claim("tbl-7", "term-b", requested_at), NOW_MS),
            "a producer-shaped claim inside the skew tolerance announces"
        );
    }
    for implausible in [
        claim("", "term-b", "2026-12-30T03:00:00.000Z"),
        claim("   ", "term-b", "2026-12-30T03:00:00.000Z"),
        claim(" tbl-7", "term-b", "2026-12-30T03:00:00.000Z"),
        claim("tbl-7", "", "2026-12-30T03:00:00.000Z"),
        claim("tbl-7", " term-b ", "2026-12-30T03:00:00.000Z"),
        claim("tbl-7", "term-b", "not-a-timestamp"),
        claim("tbl-7", "term-b", "2999-01-01T00:00:00.000Z"),
        claim("tbl-7", "term-b", "1999-12-31T23:59:59.000Z"),
    ] {
        assert!(
            !table_claim_should_announce(&implausible, NOW_MS),
            "an implausible claim must announce nothing: {implausible:?}"
        );
    }
}

/// The lease stamps must parse before the tracker sees the frame,
/// mirroring the desktop uplink gates: the tracker judges stamps
/// only for stale-replay ordering and fails open when one cannot
/// parse, so a garbled `acquired_at` installed a live lease (and
/// sat in the replica as the epoch both ordering guards fail open
/// against), a garbled renewal overwrote a parseable epoch, and a
/// garbled `released_at` cleared the holder's lease -- each
/// announced to the UI. No producer mints a non-RFC-3339 stamp, so
/// refusing whole loses no legitimate transition; the lease is
/// left to its TTL, the safe side.
#[test]
fn garbled_table_lease_stamps_are_refused_whole() {
    const NOW_MS: u64 = 1_800_000_000_000;
    let acquire = |acquired_at: &str| {
        kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
            table_id: "tbl-7".to_string(),
            terminal_id: "term-b".to_string(),
            terminal_label: None,
            held_cart_id: None,
            lease_ttl_ms: 300_000,
            acquired_at: acquired_at.to_string(),
        })
    };
    let release = |released_at: &str| {
        kasirmu_lan::TableSyncEvent::LockReleased(kasirmu_lan::TableLockReleased {
            table_id: "tbl-7".to_string(),
            terminal_id: "term-b".to_string(),
            released_at: released_at.to_string(),
        })
    };
    let mut tracker = kasirmu_lan::TableLeaseTracker::new();
    assert_eq!(
        apply_judged_table_lease_event(&mut tracker, &acquire("not-a-timestamp"), NOW_MS),
        None,
        "a garbled acquire announces nothing"
    );
    assert!(
        tracker.active_leases(NOW_MS).is_empty(),
        "a garbled acquire installs no lease"
    );
    assert!(matches!(
        apply_judged_table_lease_event(&mut tracker, &acquire("2026-12-30T03:00:00.000Z"), NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_judged_table_lease_event(&mut tracker, &acquire("garbled-renewal"), NOW_MS + 1_000),
        None,
        "a garbled renewal announces nothing"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 1_000)[0].acquired_at,
        "2026-12-30T03:00:00.000Z",
        "a garbled renewal leaves the parseable epoch intact"
    );
    assert_eq!(
        apply_judged_table_lease_event(&mut tracker, &release("not-a-timestamp"), NOW_MS + 2_000),
        None,
        "a garbled release announces nothing"
    );
    assert_eq!(
        tracker.active_leases(NOW_MS + 2_000).len(),
        1,
        "a garbled release leaves the live lease to its TTL"
    );
    assert!(matches!(
        apply_judged_table_lease_event(
            &mut tracker,
            &release("2026-12-30T03:01:00.000Z"),
            NOW_MS + 3_000
        ),
        Some(TableLeaseAnnouncement::Released(_))
    ));
    assert!(tracker.active_leases(NOW_MS + 3_000).is_empty());
}

/// Mobile twin of the desktop held-cart gate: `held_cart_id` is
/// matched verbatim downstream (UI conflict key, cart-keyed release
/// resolution in `lan_table_lease`), and both claim doors validate
/// tab_id as an identity, so no producer mints a blank, padded, or
/// control-bearing spelling. Yet the judged receive arm gated only
/// the stamp: a garbled cart id installed a lease blocking the
/// table in the replica while its warning sat under a key no tab
/// checks and a cart-keyed holder release could never match it,
/// lingering to TTL. Refuse whole; absent (legacy) and
/// producer-shaped cart ids still acquire, and a garbled renewal
/// leaves the live lease's real cart key untouched.
#[test]
fn garbled_held_cart_id_acquire_is_refused_whole() {
    const NOW_MS: u64 = 1_800_000_000_000;
    let acquire = |cart: Option<&str>, acquired_at: &str| {
        kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
            table_id: "tbl-7".to_string(),
            terminal_id: "term-b".to_string(),
            terminal_label: None,
            held_cart_id: cart.map(str::to_string),
            lease_ttl_ms: 300_000,
            acquired_at: acquired_at.to_string(),
        })
    };
    for cart in ["", "   ", " cart-9", "cart-9 ", "cart\u{7}9"] {
        let mut tracker = kasirmu_lan::TableLeaseTracker::new();
        assert_eq!(
            apply_judged_table_lease_event(
                &mut tracker,
                &acquire(Some(cart), "2026-12-30T03:00:00.000Z"),
                NOW_MS
            ),
            None,
            "garbled held_cart_id {cart:?} must announce nothing"
        );
        assert!(
            tracker.active_leases(NOW_MS).is_empty(),
            "garbled held_cart_id {cart:?} must install nothing"
        );
    }
    let mut tracker = kasirmu_lan::TableLeaseTracker::new();
    assert!(matches!(
        apply_judged_table_lease_event(
            &mut tracker,
            &acquire(Some("cart-9"), "2026-12-30T03:00:00.000Z"),
            NOW_MS
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_judged_table_lease_event(
            &mut tracker,
            &acquire(Some(" cart-10"), "2026-12-30T03:01:00.000Z"),
            NOW_MS + 1_000
        ),
        None,
        "a garbled-cart renewal must announce nothing"
    );
    let leases = tracker.active_leases(NOW_MS + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].held_cart_id.as_deref(), Some("cart-9"));
}

/// A stale-stamped renewal announces nothing and extends nothing.
/// The garbled-stamp gate above refuses stamps that cannot parse;
/// a parseable stamp from a prior epoch is the queued-uplink
/// replay shape (the client queue survives reconnects, so an old
/// claim can land after the holder re-claimed the table). The
/// tracker refuses it, and this arm must announce only what
/// landed: forwarding the replay would re-announce the settled
/// cart as held and restart the UI conflict countdown from the
/// replay's ttl while the replica lease still expires on the
/// original grant. The offset spelling sorts after the live
/// stamp as text but names the earlier instant, so ordering
/// must be by instant, not lexically. An equal-stamp resend is
/// the heartbeat shape and still renews and announces.
#[test]
fn a_stale_stamped_renewal_announces_nothing_and_extends_nothing() {
    const NOW_MS: u64 = 1_800_000_000_000;
    let acquire = |cart: &str, lease_ttl_ms: u64, acquired_at: &str| {
        kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
            table_id: "tbl-7".to_string(),
            terminal_id: "term-b".to_string(),
            terminal_label: None,
            held_cart_id: Some(cart.to_string()),
            lease_ttl_ms,
            acquired_at: acquired_at.to_string(),
        })
    };
    let mut tracker = kasirmu_lan::TableLeaseTracker::new();
    assert!(matches!(
        apply_judged_table_lease_event(
            &mut tracker,
            &acquire("cart-9", 300_000, "2026-12-30T03:01:00.000Z"),
            NOW_MS
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    // 10:00+07:00 is 03:00Z, a minute before the live claim,
    // carrying the settled cart and a longer ttl.
    assert_eq!(
        apply_judged_table_lease_event(
            &mut tracker,
            &acquire("cart-8", 600_000, "2026-12-30T10:00:00.000+07:00"),
            NOW_MS + 60_000
        ),
        None,
        "a stale-stamped renewal must announce nothing"
    );
    let leases = tracker.active_leases(NOW_MS + 60_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].held_cart_id.as_deref(), Some("cart-9"));
    assert_eq!(leases[0].acquired_at, "2026-12-30T03:01:00.000Z");
    assert_eq!(
        leases[0].expires_at_epoch_ms,
        NOW_MS + 300_000,
        "a stale renewal must not extend the live grant"
    );
    // Equal-stamp heartbeat resend still renews and announces,
    // extending expiry from the resend instant.
    assert!(matches!(
        apply_judged_table_lease_event(
            &mut tracker,
            &acquire("cart-9", 300_000, "2026-12-30T03:01:00.000Z"),
            NOW_MS + 120_000
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        tracker.active_leases(NOW_MS + 120_000)[0].expires_at_epoch_ms,
        NOW_MS + 120_000 + 300_000
    );
}

/// A stale- or garbled-stamped CART-keyed release announces
/// nothing and frees nothing; a current-stamp one frees the
/// lease and announces the resolved table. The tablet release
/// door carries only the cart id, so the frame resolves through
/// `held_cart_id` before the tracker judges it -- that
/// resolution must not launder the stamp: a queued release from
/// a prior epoch (the uplink queue survives reconnects, so it
/// can land after the holder re-claimed the same cart) would
/// otherwise evict the live lease mid-edit and clear the
/// conflict warning, and a garbled stamp fails open in the
/// tracker ordering guard. The offset spelling sorts after the
/// live stamp as text but names the earlier instant, so
/// ordering must be by instant, not lexically. Mirrors the
/// stale-renewal pin above for the release door.
#[test]
fn a_stale_or_garbled_cart_keyed_release_frees_and_announces_nothing() {
    const NOW_MS: u64 = 1_800_000_000_000;
    let acquire = kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
        table_id: "tbl-7".to_string(),
        terminal_id: "term-b".to_string(),
        terminal_label: None,
        held_cart_id: Some("cart-9".to_string()),
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-30T03:01:00.000Z".to_string(),
    });
    let cart_release = |released_at: &str| {
        kasirmu_lan::TableSyncEvent::LockReleased(kasirmu_lan::TableLockReleased {
            table_id: "cart-9".to_string(),
            terminal_id: "term-b".to_string(),
            released_at: released_at.to_string(),
        })
    };
    let mut tracker = kasirmu_lan::TableLeaseTracker::new();
    assert!(matches!(
        apply_judged_table_lease_event(&mut tracker, &acquire, NOW_MS),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    // 10:00+07:00 is 03:00Z, a minute before the live claim:
    // a prior-epoch release replayed against the re-claimed cart.
    for stamp in ["2026-12-30T10:00:00.000+07:00", "not-a-timestamp"] {
        assert_eq!(
            apply_judged_table_lease_event(&mut tracker, &cart_release(stamp), NOW_MS + 60_000),
            None,
            "a {stamp} cart-keyed release must announce nothing"
        );
        let leases = tracker.active_leases(NOW_MS + 60_000);
        assert_eq!(leases.len(), 1, "a {stamp} release must free nothing");
        assert_eq!(leases[0].table_id, "tbl-7");
        assert_eq!(leases[0].held_cart_id.as_deref(), Some("cart-9"));
    }
    // A current-stamp cart-keyed release still frees the lease
    // and announces the resolved table, not the cart key.
    match apply_judged_table_lease_event(
        &mut tracker,
        &cart_release("2026-12-30T03:02:00.000Z"),
        NOW_MS + 120_000,
    ) {
        Some(TableLeaseAnnouncement::Released(rel)) => {
            assert_eq!(rel.table_id, "tbl-7");
            assert_eq!(rel.terminal_id, "term-b");
        }
        other => panic!("expected the holder release to be announced, got {other:?}"),
    }
    assert!(tracker.active_leases(NOW_MS + 120_000).is_empty());
}
